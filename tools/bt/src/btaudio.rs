//! The Bluetooth sound output (redox-rpi #1497 step 8): what `btd` serves as
//! `/scheme/btaudio`.
//!
//! `audiod` writes PCM here as it does to `/scheme/audiohw`: signed 16-bit
//! little endian, stereo, 44.1 kHz. [`BtAudio`] keeps a short ring of it,
//! encodes it to SBC (`tools/sbc`) and hands media packets to a
//! [`MediaSink`], paced to the sample clock, so writers wait as they would
//! for a sound card.
//!
//! The seam to AVDTP (step 7): once a stream is started, AVDTP calls
//! [`BtAudio::start`] with the agreed SBC settings and a sink that adds the
//! RTP and SBC headers and sends on the media channel; on SUSPEND, CLOSE,
//! ABORT or when the link goes, it calls [`BtAudio::stop`]. A sink error stops
//! the stream too. [`FileSink`] is the test sink: it writes the SBC frames to
//! a file (`btd --audio-only --fake-sink <file>`).
//!
//! No Redox calls here, so it is tested on the build host.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The sample rate `audiod` mixes at.
pub const RATE: u32 = 44_100;
/// Bytes per PCM frame: two 16-bit channels.
pub const FRAME_BYTES: usize = 4;
/// PCM frames btaudio holds: two of audiod's 512-frame chunks, 23 ms. Less
/// would make audiod wait for every chunk; more only adds latency. A stream
/// whose packets hold more gets a ring of one packet and one chunk.
pub const RING_FRAMES: usize = 1024;
/// The chunk `audiod` writes.
pub const CHUNK_FRAMES: usize = 512;
/// How long the pacing thread waits for PCM that is late before it fills
/// the packet up with silence. A late packet is better than a gap: the
/// headphones buffer far more than this.
pub const LATE_PCM_WAIT: Duration = Duration::from_millis(50);
/// When the pacing thread is so far behind the sample clock (a busy or slow
/// CPU), it restarts the clock rather than sending a burst to catch up.
pub const RESYNC_AFTER: Duration = Duration::from_millis(100);
/// At most so many SBC frames per media packet (4 bits in the SBC header).
pub const MAX_PACKET_FRAMES: usize = 15;

/// Where the media packets go: AVDTP's media channel, or a file for tests.
pub trait MediaSink {
    /// One media packet: `count` (1..=15) whole SBC frames in `frames`, and
    /// `timestamp` in samples (the RTP clock runs at the sample rate). The
    /// sink adds the RTP header (version 2, payload type 96, its own sequence
    /// number and SSRC) and the one-byte SBC header with `count`. It may
    /// block, for example for ACL credits. An error means the stream is gone.
    fn send(&mut self, frames: &[u8], count: u8, timestamp: u32) -> io::Result<()>;
}

/// What AVDTP hands over when a stream starts.
pub struct Stream {
    /// The SBC settings from SET_CONFIGURATION. The rate must be 44.1 kHz
    /// (`audiod` mixes at it; every A2DP sink supports it).
    pub config: sbc::Config,
    /// Bytes of SBC frames per media packet: the media channel's L2CAP MTU
    /// minus 12 (RTP header) minus 1 (SBC header).
    pub payload_max: usize,
    pub sink: Box<dyn MediaSink + Send>,
}

/// Why a stream cannot start.
#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    /// Not 44.1 kHz.
    Rate,
    /// Not even one SBC frame fits a packet.
    PayloadTooSmall,
    Config(sbc::Error),
}

/// Why a write was refused; the scheme turns it into an error number.
#[derive(Debug, PartialEq, Eq)]
pub enum WriteError {
    /// No stream (EPIPE): the headphones went, `audiod` goes back to the
    /// wired output.
    NoStream,
    /// Not whole PCM frames, or more than the ring holds (EINVAL).
    Invalid,
    /// The ring is full and the writer does not wait (EWOULDBLOCK).
    WouldBlock,
}

/// Counters for `/scheme/btaudio/status`, since btd started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub streams: u64,
    pub packets: u64,
    pub frames: u64,
    /// Packets that had to be filled up with silence: no PCM came within
    /// [`LATE_PCM_WAIT`].
    pub underruns: u64,
    /// Packets sent more than one packet time after they were due.
    pub late: u64,
    /// Times the clock was restarted: more than [`RESYNC_AFTER`] behind.
    pub resyncs: u64,
    /// Streams that ended with a sink error.
    pub sink_errors: u64,
}

struct Inner {
    ring: VecDeque<(i16, i16)>,
    /// How many PCM frames the ring takes for the stream that runs.
    capacity: usize,
    /// A stream for the pacing thread to take up.
    pending: Option<Stream>,
    /// The settings of the stream that runs, for `status`.
    running: Option<(sbc::Config, usize)>,
    /// Raised by `stop` and by every `start`: the pacing thread drops a
    /// stream of an older generation.
    generation: u64,
    stats: Stats,
    quit: bool,
}

/// The output: shared by the scheme (writers) and the pacing thread.
pub struct BtAudio {
    inner: Mutex<Inner>,
    /// Signalled when room comes free in the ring or the stream ends.
    room: Condvar,
    /// Signalled when PCM, a stream or a stop arrives.
    work: Condvar,
}

impl BtAudio {
    pub fn new() -> Arc<BtAudio> {
        Arc::new(BtAudio {
            inner: Mutex::new(Inner {
                ring: VecDeque::with_capacity(RING_FRAMES),
                capacity: RING_FRAMES,
                pending: None,
                running: None,
                generation: 0,
                stats: Stats::default(),
                quit: false,
            }),
            room: Condvar::new(),
            work: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts a stream; one that runs is replaced.
    pub fn start(&self, stream: Stream) -> Result<(), StartError> {
        let config = stream.config;
        if config.rate != sbc::SampleRate::Hz44100 {
            return Err(StartError::Rate);
        }
        config.validate().map_err(StartError::Config)?;
        let count = packet_frames(&config, stream.payload_max).ok_or(StartError::PayloadTooSmall)?;
        let mut inner = self.lock();
        inner.generation += 1;
        inner.ring.clear();
        inner.capacity = RING_FRAMES.max(count * config.samples_per_frame() + CHUNK_FRAMES);
        inner.running = Some((config, count));
        inner.pending = Some(stream);
        inner.stats.streams += 1;
        self.work.notify_all();
        self.room.notify_all();
        Ok(())
    }

    /// Ends the stream: writers get [`WriteError::NoStream`].
    pub fn stop(&self) {
        let mut inner = self.lock();
        end(&mut inner);
        self.work.notify_all();
        self.room.notify_all();
    }

    /// Whether a stream runs: opening `/scheme/btaudio` needs one.
    pub fn streaming(&self) -> bool {
        self.lock().running.is_some()
    }

    pub fn stats(&self) -> Stats {
        self.lock().stats.clone()
    }

    /// Takes PCM (whole frames, at most the ring's size) once there is room
    /// for all of it; with `wait` false, a full ring answers WouldBlock.
    pub fn write(&self, pcm: &[u8], wait: bool) -> Result<usize, WriteError> {
        if pcm.is_empty() || pcm.len() % FRAME_BYTES != 0 {
            return Err(WriteError::Invalid);
        }
        let frames = pcm.len() / FRAME_BYTES;
        let mut inner = self.lock();
        loop {
            if inner.running.is_none() || inner.quit {
                return Err(WriteError::NoStream);
            }
            if frames > inner.capacity {
                return Err(WriteError::Invalid);
            }
            if inner.ring.len() + frames <= inner.capacity {
                break;
            }
            if !wait {
                return Err(WriteError::WouldBlock);
            }
            inner = self.room.wait(inner).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        for f in pcm.chunks_exact(FRAME_BYTES) {
            inner.ring.push_back((i16::from_le_bytes([f[0], f[1]]), i16::from_le_bytes([f[2], f[3]])));
        }
        self.work.notify_all();
        Ok(pcm.len())
    }

    /// Whether a write of one of audiod's chunks would not wait now (for
    /// `fevent`).
    pub fn writable(&self) -> bool {
        let inner = self.lock();
        inner.running.is_none() || inner.ring.len() + CHUNK_FRAMES <= inner.capacity
    }

    /// The text of `/scheme/btaudio/status`.
    pub fn status(&self) -> String {
        let inner = self.lock();
        let s = &inner.stats;
        let stream = match &inner.running {
            Some((c, count)) => format!(
                "stream sbc {} Hz {:?} {} blocks {} subbands {:?} bitpool {}, {} kbit/s, {} frames per packet\n",
                c.rate.hz(),
                c.mode,
                c.blocks,
                c.subbands,
                c.allocation,
                c.bitpool,
                c.bitrate() / 1000,
                count
            ),
            None => "stream none\n".to_string(),
        };
        format!(
            "{stream}ring {} of {} frames\nstreams {}\npackets {}\nframes {}\nunderruns {}\nlate {}\nresyncs {}\nsink_errors {}\n",
            inner.ring.len(),
            inner.capacity,
            s.streams,
            s.packets,
            s.frames,
            s.underruns,
            s.late,
            s.resyncs,
            s.sink_errors
        )
    }

    /// Ends [`BtAudio::run`] (tests).
    pub fn quit(&self) {
        let mut inner = self.lock();
        inner.quit = true;
        end(&mut inner);
        self.work.notify_all();
        self.room.notify_all();
    }

    /// The pacing thread: encodes and sends the packets of each stream at
    /// the sample rate. Returns after [`BtAudio::quit`].
    pub fn run(&self) {
        loop {
            let (stream, generation) = {
                let mut inner = self.lock();
                loop {
                    if inner.quit {
                        return;
                    }
                    if let Some(stream) = inner.pending.take() {
                        break (stream, inner.generation);
                    }
                    inner = self.work.wait(inner).unwrap_or_else(|poisoned| poisoned.into_inner());
                }
            };
            self.play(stream, generation);
        }
    }

    fn play(&self, mut stream: Stream, generation: u64) {
        let config = stream.config;
        let Ok(mut encoder) = sbc::Encoder::new(config) else {
            return;
        };
        let Some(count) = packet_frames(&config, stream.payload_max) else {
            return;
        };
        let per_frame = config.samples_per_frame();
        let samples = count * per_frame;
        let packet_time = Duration::from_secs_f64(samples as f64 / f64::from(RATE));
        let channels = config.channels();
        let mut pcm = vec![0i16; samples * channels];
        let mut out = vec![0u8; count * config.frame_len()];
        let mut epoch: Option<Instant> = None;
        let mut sent: u64 = 0;
        let mut timestamp: u32 = 0;
        loop {
            {
                let mut inner = self.lock();
                // Start the clock once the first packet's worth is there, so
                // the stream does not begin with an underrun.
                while epoch.is_none() && inner.ring.len() < samples {
                    if inner.generation != generation {
                        return;
                    }
                    inner = self.work.wait(inner).unwrap_or_else(|poisoned| poisoned.into_inner());
                }
                // Late PCM: wait for it a little rather than send silence.
                let waited = Instant::now();
                while inner.ring.len() < samples && inner.generation == generation {
                    let Some(left) = LATE_PCM_WAIT.checked_sub(waited.elapsed()) else {
                        break;
                    };
                    inner = self.work.wait_timeout(inner, left).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
                }
                if inner.generation != generation {
                    return;
                }
                let have = inner.ring.len().min(samples);
                for i in 0..samples {
                    let (l, r) = if i < have { inner.ring.pop_front().unwrap_or((0, 0)) } else { (0, 0) };
                    if channels == 1 {
                        pcm[i] = ((i32::from(l) + i32::from(r)) / 2) as i16;
                    } else {
                        pcm[2 * i] = l;
                        pcm[2 * i + 1] = r;
                    }
                }
                if have < samples {
                    inner.stats.underruns += 1;
                }
                self.room.notify_all();
            }
            let mut len = 0;
            for frame in pcm.chunks_exact(per_frame * channels) {
                match encoder.encode_frame(frame, &mut out[len..]) {
                    Ok(n) => len += n,
                    Err(_) => return,
                }
            }
            let offset = Duration::from_secs_f64(sent as f64 / f64::from(RATE));
            let now = Instant::now();
            let mut start = *epoch.get_or_insert(now);
            let mut resync = false;
            if now > start + offset + RESYNC_AFTER {
                start = now - offset;
                epoch = Some(start);
                resync = true;
            }
            let due = start + offset;
            let late = if due > now {
                std::thread::sleep(due - now);
                false
            } else {
                now - due > packet_time
            };
            let result = stream.sink.send(&out[..len], count as u8, timestamp);
            let mut inner = self.lock();
            if inner.generation != generation {
                return;
            }
            if result.is_err() {
                inner.stats.sink_errors += 1;
                end(&mut inner);
                self.room.notify_all();
                return;
            }
            inner.stats.packets += 1;
            inner.stats.frames += count as u64;
            if late {
                inner.stats.late += 1;
            }
            if resync {
                inner.stats.resyncs += 1;
            }
            sent += samples as u64;
            timestamp = timestamp.wrapping_add(samples as u32);
        }
    }
}

fn end(inner: &mut Inner) {
    inner.generation += 1;
    inner.pending = None;
    inner.running = None;
    inner.ring.clear();
    inner.capacity = RING_FRAMES;
}

/// SBC frames per media packet: as many as fit `payload_max`, at most 15.
pub fn packet_frames(config: &sbc::Config, payload_max: usize) -> Option<usize> {
    let count = (payload_max / config.frame_len()).min(MAX_PACKET_FRAMES);
    (count > 0).then_some(count)
}

/// The test sink: the SBC frames, one after the other, in a file that any
/// SBC decoder reads.
pub struct FileSink {
    file: File,
}

impl FileSink {
    pub fn create(path: &Path) -> io::Result<FileSink> {
        Ok(FileSink { file: File::create(path)? })
    }
}

impl MediaSink for FileSink {
    fn send(&mut self, frames: &[u8], _count: u8, _timestamp: u32) -> io::Result<()> {
        self.file.write_all(frames)
    }
}

/// The media payload size of the test sink: L2CAP's default MTU of 672
/// bytes, as most headphones use, minus the RTP and SBC headers.
pub const FAKE_PAYLOAD_MAX: usize = 672 - 12 - 1;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    struct ChannelSink(mpsc::Sender<(Vec<u8>, u8, u32)>);

    impl MediaSink for ChannelSink {
        fn send(&mut self, frames: &[u8], count: u8, timestamp: u32) -> io::Result<()> {
            self.0.send((frames.to_vec(), count, timestamp)).map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
        }
    }

    struct FailSink;

    impl MediaSink for FailSink {
        fn send(&mut self, _: &[u8], _: u8, _: u32) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }
    }

    fn a2dp() -> sbc::Config {
        sbc::Config::a2dp(sbc::SampleRate::Hz44100)
    }

    fn chunk(frames: usize, value: i16) -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..frames {
            out.extend_from_slice(&value.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }

    #[test]
    fn frames_per_packet() {
        // A2DP default: 119-byte frames; 659 bytes take 5.
        assert_eq!(packet_frames(&a2dp(), FAKE_PAYLOAD_MAX), Some(5));
        assert_eq!(packet_frames(&a2dp(), 118), None);
        assert_eq!(packet_frames(&a2dp(), 119), Some(1));
        assert_eq!(packet_frames(&a2dp(), 100_000), Some(MAX_PACKET_FRAMES));
    }

    #[test]
    fn start_checks_the_settings() {
        let audio = BtAudio::new();
        let mut config = a2dp();
        config.rate = sbc::SampleRate::Hz48000;
        let sink = || Box::new(FailSink) as Box<dyn MediaSink + Send>;
        assert_eq!(audio.start(Stream { config, payload_max: 659, sink: sink() }), Err(StartError::Rate));
        assert_eq!(audio.start(Stream { config: a2dp(), payload_max: 50, sink: sink() }), Err(StartError::PayloadTooSmall));
        let mut bad = a2dp();
        bad.bitpool = 1;
        assert!(matches!(audio.start(Stream { config: bad, payload_max: 659, sink: sink() }), Err(StartError::Config(_))));
        assert!(!audio.streaming());
    }

    #[test]
    fn writes_without_a_stream_fail() {
        let audio = BtAudio::new();
        assert_eq!(audio.write(&chunk(512, 0), true), Err(WriteError::NoStream));
        assert!(audio.status().starts_with("stream none\n"));
    }

    #[test]
    fn bad_writes() {
        let audio = BtAudio::new();
        let (tx, _rx) = mpsc::channel();
        audio.start(Stream { config: a2dp(), payload_max: 659, sink: Box::new(ChannelSink(tx)) }).unwrap();
        assert_eq!(audio.write(&[0; 3], true), Err(WriteError::Invalid));
        assert_eq!(audio.write(&[], true), Err(WriteError::Invalid));
        // The A2DP default's packets hold 640 frames: a ring of 1152.
        assert!(audio.status().contains("ring 0 of 1152 frames"));
        assert_eq!(audio.write(&chunk(1153, 0), true), Err(WriteError::Invalid));
        // No pacing thread: the ring fills and stays full.
        assert_eq!(audio.write(&chunk(512, 0), false), Ok(2048));
        assert_eq!(audio.write(&chunk(512, 0), false), Ok(2048));
        assert!(!audio.writable());
        assert_eq!(audio.write(&chunk(512, 0), false), Err(WriteError::WouldBlock));
        audio.stop();
        assert_eq!(audio.write(&chunk(512, 0), false), Err(WriteError::NoStream));
    }

    /// Plays one second of PCM through the pacing thread: whole SBC frames
    /// in packets of 5, timestamps that step by 640 samples, at about the
    /// sample rate.
    #[test]
    fn plays_paced_packets() {
        let audio = BtAudio::new();
        let pacer = {
            let audio = audio.clone();
            thread::spawn(move || audio.run())
        };
        let (tx, rx) = mpsc::channel();
        audio.start(Stream { config: a2dp(), payload_max: FAKE_PAYLOAD_MAX, sink: Box::new(ChannelSink(tx)) }).unwrap();
        assert!(audio.status().contains("JointStereo 16 blocks 8 subbands Loudness bitpool 53"));
        let began = Instant::now();
        let chunks = 44_100 / 512 + 1;
        for i in 0..chunks {
            let pcm: Vec<u8> = (0..512)
                .flat_map(|j| {
                    let t = (i * 512 + j) as f64 / 44_100.0;
                    let s = ((t * 1000.0 * std::f64::consts::TAU).sin() * 8000.0) as i16;
                    [s.to_le_bytes(), s.to_le_bytes()].concat()
                })
                .collect();
            assert_eq!(audio.write(&pcm, true), Ok(2048));
        }
        let took = began.elapsed();
        // The writer kept up: no packet was filled with silence.
        assert_eq!(audio.stats().underruns, 0);
        // The ring holds 23 ms and the first packet waits for 640 frames, so
        // the writer is held back to the sample rate.
        assert!(took > Duration::from_millis(900), "{took:?}");
        // 68 packets of 640 frames are the 44 544 written ones less the last
        // part packet; after that the stream goes on with silence.
        let packets: Vec<_> = (0..68).map(|_| rx.recv_timeout(Duration::from_secs(1)).unwrap()).collect();
        // The pacer counts a packet after the sink took it, and a stop in
        // between leaves it uncounted. It sends in order, so once the 69th
        // (silence) has come, the 68th is counted: wait for that, not for
        // a time.
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        audio.stop();
        audio.quit();
        pacer.join().unwrap();
        for (k, (frames, count, timestamp)) in packets.iter().enumerate() {
            assert_eq!(*count, 5);
            assert_eq!(frames.len(), 5 * 119);
            assert_eq!(*timestamp, k as u32 * 640);
            for frame in frames.chunks(119) {
                assert_eq!(frame[0], 0x9C, "SBC sync word");
            }
        }
        let stats = audio.stats();
        assert!(stats.packets >= 68);
        assert_eq!(stats.frames, 5 * stats.packets);
        assert_eq!(stats.streams, 1);
        assert_eq!(stats.sink_errors, 0);
    }

    /// PCM that comes 30 ms late gives a late packet, not silence.
    #[test]
    fn late_pcm_is_waited_for() {
        let audio = BtAudio::new();
        let pacer = {
            let audio = audio.clone();
            thread::spawn(move || audio.run())
        };
        let (tx, rx) = mpsc::channel();
        audio.start(Stream { config: a2dp(), payload_max: FAKE_PAYLOAD_MAX, sink: Box::new(ChannelSink(tx)) }).unwrap();
        audio.write(&chunk(1024, 1000), true).unwrap();
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        // 384 frames left; the next packet needs 640.
        thread::sleep(Duration::from_millis(30));
        audio.write(&chunk(512, 1000), true).unwrap();
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(audio.stats().underruns, 0);
        audio.quit();
        pacer.join().unwrap();
    }

    #[test]
    fn a_sink_error_ends_the_stream() {
        let audio = BtAudio::new();
        let pacer = {
            let audio = audio.clone();
            thread::spawn(move || audio.run())
        };
        audio.start(Stream { config: a2dp(), payload_max: 659, sink: Box::new(FailSink) }).unwrap();
        let mut ended = false;
        for _ in 0..50 {
            if audio.write(&chunk(512, 100), true) == Err(WriteError::NoStream) {
                ended = true;
                break;
            }
        }
        assert!(ended);
        assert!(!audio.streaming());
        assert_eq!(audio.stats().sink_errors, 1);
        audio.quit();
        pacer.join().unwrap();
    }

    #[test]
    fn stop_wakes_a_waiting_writer() {
        let audio = BtAudio::new();
        let (tx, _rx) = mpsc::channel();
        audio.start(Stream { config: a2dp(), payload_max: 659, sink: Box::new(ChannelSink(tx)) }).unwrap();
        audio.write(&chunk(RING_FRAMES, 0), true).unwrap();
        let writer = {
            let audio = audio.clone();
            thread::spawn(move || audio.write(&chunk(512, 0), true))
        };
        thread::sleep(Duration::from_millis(50));
        audio.stop();
        assert_eq!(writer.join().unwrap(), Err(WriteError::NoStream));
    }

    #[test]
    fn mono_streams_mix_both_channels() {
        let audio = BtAudio::new();
        let pacer = {
            let audio = audio.clone();
            thread::spawn(move || audio.run())
        };
        let (tx, rx) = mpsc::channel();
        let mut config = a2dp();
        config.mode = sbc::ChannelMode::Mono;
        config.bitpool = 31;
        audio.start(Stream { config, payload_max: 659, sink: Box::new(ChannelSink(tx)) }).unwrap();
        // 70-byte frames: 9 to a packet, 1152 PCM frames, more than the
        // usual ring; it grows to one packet and one chunk.
        assert!(audio.status().contains("ring 0 of 1664 frames"), "{}", audio.status());
        for _ in 0..3 {
            audio.write(&chunk(512, 1000), true).unwrap();
        }
        let (frames, count, _) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(count, 9);
        assert_eq!(frames.len(), 9 * config.frame_len());
        audio.quit();
        pacer.join().unwrap();
    }
}
