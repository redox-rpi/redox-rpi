//! AVDTP, the audio stream to headphones (redox-rpi #1497 step 7), as the
//! A2DP source.
//!
//! btd opens AVDTP's signalling channel (L2CAP PSM 0x0019), finds the
//! headphones' SBC sink endpoint (DISCOVER, GET_CAPABILITIES), chooses the
//! SBC settings ([`choose`]), and sets the stream up: SET_CONFIGURATION,
//! OPEN, a second channel on the same PSM for the media, START. Then
//! [`btaudio`](crate::btaudio) encodes what `audiod` plays and hands media
//! packets to a [`Sink`], which queues them for [`Classic::pump`] to send.
//!
//! The headphones may send SUSPEND, START, CLOSE or ABORT themselves;
//! [`commands`] answers them and says what changed. Everything else they ask
//! is answered too (DISCOVER, GET_CAPABILITIES with our source endpoint) or
//! refused.
//!
//! Only the pure parts and [`Sink`] are tested on the build host; the QEMU
//! check plays a tone to Bumble's A2DP sink.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::task::Poll;
use std::time::Duration;

use embassy_time::with_timeout;
use sbc::{Allocation, ChannelMode, Config, SampleRate};

use crate::classic::Classic;
use crate::l2cap;

pub const PSM_AVDTP: u16 = 0x0019;

pub const DISCOVER: u8 = 0x01;
pub const GET_CAPABILITIES: u8 = 0x02;
pub const SET_CONFIGURATION: u8 = 0x03;
pub const GET_CONFIGURATION: u8 = 0x04;
pub const OPEN: u8 = 0x06;
pub const START: u8 = 0x07;
pub const CLOSE: u8 = 0x08;
pub const SUSPEND: u8 = 0x09;
pub const ABORT: u8 = 0x0a;
pub const GET_ALL_CAPABILITIES: u8 = 0x0c;
pub const DELAY_REPORT: u8 = 0x0d;

/// Message types, the low two bits of the first byte.
pub const COMMAND: u8 = 0;
pub const GENERAL_REJECT: u8 = 1;
pub const ACCEPT: u8 = 2;
pub const REJECT: u8 = 3;

/// Service categories.
const MEDIA_TRANSPORT: u8 = 0x01;
const MEDIA_CODEC: u8 = 0x07;

const AUDIO: u8 = 0x00;
const SBC: u8 = 0x00;
/// Our one endpoint: an SBC source.
pub const OUR_SEID: u8 = 1;

/// Error codes.
const BAD_ACP_SEID: u8 = 0x12;
const BAD_STATE: u8 = 0x31;

/// The bitpool btaudio wants: the highest the A2DP spec recommends for
/// 44.1 kHz joint stereo ("high quality"), 328 kbit/s.
pub const BITPOOL: u8 = 53;
/// How long the headphones may take for an answer. The spec's timer is
/// shorter; some headphones are slow while they switch modes.
const ANSWER: Duration = Duration::from_secs(5);
/// RTP header and the SBC header in front of the frames.
pub const HEADERS: usize = 12 + 1;
/// Media packets that wait for the link; the seam with btaudio (#1497).
pub const QUEUE: usize = 4;
/// How long [`Sink::send`] waits for room before it gives up.
pub const SEND_WAIT: Duration = Duration::from_secs(1);
/// ACL packets queued for the chip before the next media packet is taken:
/// a full packet of the Pi's buffer size, so signalling never waits long.
const ACL_BACKLOG: usize = 64;

/// One signalling message.
pub fn message(label: u8, kind: u8, signal: u8, params: &[u8]) -> Vec<u8> {
    let mut m = vec![(label & 0x0f) << 4 | kind, signal & 0x3f];
    m.extend_from_slice(params);
    m
}

/// A single-packet message: label, type, signal, parameters. Fragmented
/// signalling (packet types 1..=3) is not taken.
pub fn parse(frame: &[u8]) -> Option<(u8, u8, u8, &[u8])> {
    let [first, signal, params @ ..] = frame else { return None };
    (first >> 2 & 3 == 0).then_some((first >> 4, first & 3, signal & 0x3f, params))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub seid: u8,
    pub in_use: bool,
    pub media: u8,
    pub sink: bool,
}

/// The endpoints in a DISCOVER answer.
pub fn endpoints(params: &[u8]) -> Vec<Endpoint> {
    params
        .chunks_exact(2)
        .map(|e| Endpoint { seid: e[0] >> 2, in_use: e[0] & 2 != 0, media: e[1] >> 4, sink: e[1] & 8 != 0 })
        .collect()
}

/// The service capabilities in a GET_CAPABILITIES answer or a
/// SET_CONFIGURATION: category and value.
pub fn capabilities(mut params: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut all = Vec::new();
    while let [category, len, rest @ ..] = params {
        let value = rest.get(..*len as usize)?;
        all.push((*category, value));
        params = &rest[*len as usize..];
    }
    params.is_empty().then_some(all)
}

/// The SBC codec information (four bytes) in capabilities, if there is one.
pub fn sbc_of(capabilities: &[(u8, &[u8])]) -> Option<[u8; 4]> {
    capabilities.iter().find_map(|(category, value)| match value {
        [media, SBC, a, b, c, d] if *category == MEDIA_CODEC && media >> 4 == AUDIO => Some([*a, *b, *c, *d]),
        _ => None,
    })
}

/// The best settings the headphones take: 44.1 kHz (what `audiod` mixes
/// at), and of the rest the best sound: joint stereo, 16 blocks, 8
/// subbands, loudness, and the highest bitpool up to [`BITPOOL`].
pub fn choose(info: [u8; 4]) -> Option<Config> {
    let [a, b, min, max] = info;
    if a & 0x20 == 0 {
        return None;
    }
    let pick = |bits: u8, choices: &[(u8, usize)]| choices.iter().find(|(bit, _)| bits & bit != 0).map(|(_, v)| *v);
    let mode = [ChannelMode::JointStereo, ChannelMode::Stereo, ChannelMode::DualChannel, ChannelMode::Mono][pick(a, &[(0x01, 0), (0x02, 1), (0x04, 2), (0x08, 3)])?];
    let blocks = pick(b, &[(0x10, 16), (0x20, 12), (0x40, 8), (0x80, 4)])?;
    let subbands = pick(b, &[(0x04, 8), (0x08, 4)])?;
    let allocation = [Allocation::Loudness, Allocation::Snr][pick(b, &[(0x01, 0), (0x02, 1)])?];
    let mut config = Config { rate: SampleRate::Hz44100, mode, blocks, subbands, allocation, bitpool: 2 };
    let bitpool = max.min(BITPOOL).min(config.max_bitpool().min(250) as u8);
    if bitpool < min.max(2) {
        return None;
    }
    config.bitpool = bitpool;
    config.validate().ok()?;
    Some(config)
}

/// The SBC codec information for SET_CONFIGURATION: one bit each.
pub fn sbc_bytes(config: &Config, min: u8) -> [u8; 4] {
    let rate = match config.rate {
        SampleRate::Hz16000 => 0x80,
        SampleRate::Hz32000 => 0x40,
        SampleRate::Hz44100 => 0x20,
        SampleRate::Hz48000 => 0x10,
    };
    let mode = match config.mode {
        ChannelMode::Mono => 0x08,
        ChannelMode::DualChannel => 0x04,
        ChannelMode::Stereo => 0x02,
        ChannelMode::JointStereo => 0x01,
    };
    let blocks = match config.blocks {
        4 => 0x80,
        8 => 0x40,
        12 => 0x20,
        _ => 0x10,
    };
    let subbands = if config.subbands == 4 { 0x08 } else { 0x04 };
    let allocation = if config.allocation == Allocation::Snr { 0x02 } else { 0x01 };
    [rate | mode, blocks | subbands | allocation, min.max(2).min(config.bitpool), config.bitpool]
}

/// What our source endpoint can do, for GET_CAPABILITIES: 44.1 kHz only.
fn our_capabilities() -> Vec<u8> {
    vec![MEDIA_TRANSPORT, 0, MEDIA_CODEC, 6, AUDIO << 4, SBC, 0x20 | 0x0f, 0xff, 2, BITPOOL]
}

/// The settings for btaudio, for the user.
pub fn describe(config: &Config) -> String {
    format!(
        "sbc {} Hz {:?} {} blocks {} subbands {:?} bitpool {}, {} kbit/s",
        config.rate.hz(),
        config.mode,
        config.blocks,
        config.subbands,
        config.allocation,
        config.bitpool,
        config.bitrate() / 1000
    )
}

/// One RTP media packet: version 2, payload type 96, then the SBC header
/// with the frame count.
pub fn rtp_packet(sequence: u16, timestamp: u32, ssrc: u32, count: u8, frames: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(HEADERS + frames.len());
    p.extend_from_slice(&[0x80, 96]);
    p.extend_from_slice(&sequence.to_be_bytes());
    p.extend_from_slice(&timestamp.to_be_bytes());
    p.extend_from_slice(&ssrc.to_be_bytes());
    p.push(count & 0x0f);
    p.extend_from_slice(frames);
    p
}

/// The media packets between btaudio's thread and the session.
#[derive(Default)]
pub struct Media {
    queue: Mutex<(VecDeque<Vec<u8>>, bool)>,
    room: Condvar,
}

impl Media {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The next packet, if one waits; makes room for [`Sink::send`].
    pub fn take(&self) -> Option<Vec<u8>> {
        let packet = self.queue.lock().unwrap_or_else(|e| e.into_inner()).0.pop_front();
        if packet.is_some() {
            self.room.notify_all();
        }
        packet
    }

    /// The stream is gone: [`Sink::send`] fails from now on.
    pub fn close(&self) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.1 = true;
        q.0.clear();
        self.room.notify_all();
    }
}

/// btaudio's [`MediaSink`](crate::btaudio::MediaSink) for a stream to
/// headphones.
pub struct Sink {
    media: Arc<Media>,
    /// Wakes the session, so that it sends.
    wake: Arc<dyn Fn() + Send + Sync>,
    sequence: u16,
    ssrc: u32,
}

impl Sink {
    pub fn new(media: Arc<Media>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self { media, wake, sequence: 1, ssrc: 1 }
    }
}

impl crate::btaudio::MediaSink for Sink {
    fn send(&mut self, frames: &[u8], count: u8, timestamp: u32) -> io::Result<()> {
        let packet = rtp_packet(self.sequence, timestamp, self.ssrc, count, frames);
        self.sequence = self.sequence.wrapping_add(1);
        let q = self.media.queue.lock().unwrap_or_else(|e| e.into_inner());
        let (mut q, _) = self.media.room.wait_timeout_while(q, SEND_WAIT, |q| q.0.len() >= QUEUE && !q.1).unwrap_or_else(|e| e.into_inner());
        if q.1 {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the headphones are gone"));
        }
        if q.0.len() >= QUEUE {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the link takes no media packets"));
        }
        q.0.push_back(packet);
        drop(q);
        (self.wake)();
        Ok(())
    }
}

/// Moves media packets to L2CAP while the chip keeps up; called by
/// [`Classic::pump`].
pub fn pump(c: &mut Classic) {
    let Some((local, media)) = c.media.clone() else { return };
    while c.l2cap.out.len() < ACL_BACKLOG {
        let Some(packet) = media.take() else { break };
        if l2cap::send_on(c, local, &packet).is_err() {
            media.close();
            c.media = None;
            break;
        }
    }
}

/// A stream that is set up.
pub struct Stream {
    pub signal: u16,
    pub media: u16,
    /// The headphones' endpoint.
    pub seid: u8,
    pub config: Config,
    /// Bytes of SBC frames per media packet.
    pub payload_max: usize,
    pub started: bool,
    label: u8,
}

/// What [`commands`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Started,
    Suspended,
    Ended(&'static str),
}

/// The next answer to our command with `label` on the channel.
async fn answer(classic: &RefCell<Classic>, local: u16, label: u8, time: Duration) -> Result<Vec<u8>, String> {
    let wait = poll_fn(|_| {
        let mut c = classic.borrow_mut();
        let Some(channel) = c.l2cap.channels.get_mut(&local) else { return Poll::Ready(Err("the channel is closed".to_string())) };
        let at = channel.received.iter().position(|f| matches!(parse(f), Some((l, kind, _, _)) if l == label && kind != COMMAND));
        match at.and_then(|at| channel.received.remove(at)) {
            Some(frame) => Poll::Ready(Ok(frame)),
            None => Poll::Pending,
        }
    });
    with_timeout(embassy_time::Duration::from_millis(time.as_millis() as u64), wait).await.unwrap_or_else(|_| Err("no answer".into()))
}

/// Sends a command and waits for it to be accepted.
async fn ask(classic: &RefCell<Classic>, local: u16, label: &mut u8, signal: u8, params: &[u8]) -> Result<Vec<u8>, String> {
    let this = *label;
    *label = (*label + 1) & 0x0f;
    l2cap::send(classic, local, &message(this, COMMAND, signal, params))?;
    let frame = answer(classic, local, this, ANSWER).await.map_err(|e| format!("{}: {e}", name(signal)))?;
    match parse(&frame) {
        Some((_, ACCEPT, s, params)) if s == signal => Ok(params.to_vec()),
        Some((_, REJECT, _, params)) => Err(format!("the headphones refused {} ({:#04x})", name(signal), params.last().copied().unwrap_or(0))),
        _ => Err(format!("the headphones do not know {}", name(signal))),
    }
}

fn name(signal: u8) -> &'static str {
    match signal {
        DISCOVER => "DISCOVER",
        GET_CAPABILITIES => "GET_CAPABILITIES",
        SET_CONFIGURATION => "SET_CONFIGURATION",
        OPEN => "OPEN",
        START => "START",
        CLOSE => "CLOSE",
        SUSPEND => "SUSPEND",
        ABORT => "ABORT",
        _ => "a command",
    }
}

/// Sets a stream up and starts it.
pub async fn start(classic: &RefCell<Classic>, address: [u8; 6]) -> Result<Stream, String> {
    let signal = l2cap::open(classic, address, PSM_AVDTP).await?;
    let mut label = 0;
    let mut configured = None;
    let result = async {
        let found = endpoints(&ask(classic, signal, &mut label, DISCOVER, &[]).await?);
        let mut chosen = None;
        for e in found.iter().filter(|e| e.sink && e.media == AUDIO && !e.in_use) {
            let caps = ask(classic, signal, &mut label, GET_CAPABILITIES, &[e.seid << 2]).await?;
            let info = capabilities(&caps).as_deref().and_then(sbc_of);
            if let Some(config) = info.and_then(choose) {
                chosen = Some((e.seid, config, info.map_or(2, |i| i[2])));
                break;
            }
        }
        let (seid, config, min) = chosen.ok_or("the headphones have no free SBC sink at 44.1 kHz")?;
        let codec = sbc_bytes(&config, min);
        let params = [&[seid << 2, OUR_SEID << 2, MEDIA_TRANSPORT, 0, MEDIA_CODEC, 6, AUDIO << 4, SBC][..], &codec].concat();
        ask(classic, signal, &mut label, SET_CONFIGURATION, &params).await?;
        configured = Some(seid);
        ask(classic, signal, &mut label, OPEN, &[seid << 2]).await?;
        let media = l2cap::open(classic, address, PSM_AVDTP).await?;
        let payload_max = (l2cap::their_mtu(classic, media) as usize).saturating_sub(HEADERS);
        let mut stream = Stream { signal, media, seid, config, payload_max, started: false, label };
        if let Err(err) = ask(classic, signal, &mut stream.label, START, &[seid << 2]).await {
            let _ = l2cap::close(classic, media).await;
            return Err(err);
        }
        stream.started = true;
        Ok(stream)
    }
    .await;
    if result.is_err() {
        if let Some(seid) = configured {
            let _ = ask(classic, signal, &mut label, ABORT, &[seid << 2]).await;
        }
        let _ = l2cap::close(classic, signal).await;
    }
    result
}

/// Ends a stream: CLOSE, then both channels.
pub async fn stop(classic: &RefCell<Classic>, mut stream: Stream) -> Result<(), String> {
    let closed = ask(classic, stream.signal, &mut stream.label, CLOSE, &[stream.seid << 2]).await;
    let _ = l2cap::close(classic, stream.media).await;
    let _ = l2cap::close(classic, stream.signal).await;
    closed.map(|_| ())
}

/// Answers what the headphones asked on the signalling channel.
pub fn commands(c: &mut Classic, stream: &mut Stream) -> Option<Change> {
    if !c.l2cap.channels.contains_key(&stream.media) {
        return Some(Change::Ended("the media channel was closed"));
    }
    let Some(channel) = c.l2cap.channels.get_mut(&stream.signal) else {
        return Some(Change::Ended("the signalling channel was closed"));
    };
    let at = channel.received.iter().position(|f| matches!(parse(f), Some((_, COMMAND, _, _))));
    let Some(frame) = at.and_then(|at| channel.received.remove(at)) else {
        return None;
    };
    let (label, _, signal, params) = parse(&frame)?;
    let ours = params.first().map(|b| b >> 2) == Some(stream.seid);
    let (reply, change) = match signal {
        DISCOVER => (message(label, ACCEPT, signal, &[OUR_SEID << 2 | 2, AUDIO << 4]), None),
        GET_CAPABILITIES | GET_ALL_CAPABILITIES if params.first().map(|b| b >> 2) == Some(OUR_SEID) => {
            (message(label, ACCEPT, signal, &our_capabilities()), None)
        }
        GET_CONFIGURATION if params.first().map(|b| b >> 2) == Some(OUR_SEID) => {
            let codec = sbc_bytes(&stream.config, 2);
            (message(label, ACCEPT, signal, &[&[MEDIA_TRANSPORT, 0, MEDIA_CODEC, 6, AUDIO << 4, SBC][..], &codec].concat()), None)
        }
        START if ours && !stream.started => (message(label, ACCEPT, signal, &[]), Some(Change::Started)),
        SUSPEND if ours && stream.started => (message(label, ACCEPT, signal, &[]), Some(Change::Suspended)),
        CLOSE if ours => (message(label, ACCEPT, signal, &[]), Some(Change::Ended("the headphones closed the stream"))),
        ABORT if ours => (message(label, ACCEPT, signal, &[]), Some(Change::Ended("the headphones aborted the stream"))),
        DELAY_REPORT => (message(label, ACCEPT, signal, &[]), None),
        START | SUSPEND => (message(label, REJECT, signal, &[params.first().copied().unwrap_or(0), BAD_STATE]), None),
        GET_CAPABILITIES | GET_ALL_CAPABILITIES | GET_CONFIGURATION | CLOSE | ABORT => {
            (message(label, REJECT, signal, &[BAD_ACP_SEID]), None)
        }
        _ => (message(label, GENERAL_REJECT, signal, &[]), None),
    };
    let _ = l2cap::send_on(c, stream.signal, &reply);
    match change {
        Some(Change::Started) => stream.started = true,
        Some(Change::Suspended) => stream.started = false,
        _ => {}
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::btaudio::MediaSink;

    #[test]
    fn messages_and_endpoints() {
        let m = message(5, COMMAND, GET_CAPABILITIES, &[1 << 2]);
        assert_eq!(m, [0x50, 0x02, 0x04]);
        assert_eq!(parse(&m), Some((5, COMMAND, GET_CAPABILITIES, &[4u8][..])));
        // A fragmented message (packet type 1) is not taken.
        assert_eq!(parse(&[0x54, 0x02]), None);
        let e = endpoints(&[1 << 2, 0x08, 2 << 2 | 2, 0x08, 3 << 2, 0x00]);
        assert_eq!(e[0], Endpoint { seid: 1, in_use: false, media: AUDIO, sink: true });
        assert!(e[1].in_use && e[1].sink);
        assert!(!e[2].sink);
    }

    #[test]
    fn the_best_settings_the_headphones_take() {
        // Everything offered, bitpool 2..=53: btaudio's default.
        let caps = [MEDIA_TRANSPORT, 0, MEDIA_CODEC, 6, 0x00, SBC, 0xff, 0xff, 2, 53];
        let caps = capabilities(&caps).unwrap();
        let info = sbc_of(&caps).unwrap();
        let config = choose(info).unwrap();
        assert_eq!(config, Config::a2dp(SampleRate::Hz44100));
        assert_eq!(sbc_bytes(&config, info[2]), [0x21, 0x15, 2, 53]);
        // Less offered: stereo, 8 blocks, 4 subbands, SNR, bitpool up to 35.
        let config = choose([0x20 | 0x02 | 0x08, 0x40 | 0x08 | 0x02, 2, 35]).unwrap();
        assert_eq!((config.mode, config.blocks, config.subbands, config.allocation, config.bitpool), (ChannelMode::Stereo, 8, 4, Allocation::Snr, 35));
        // No 44.1 kHz, or a bitpool range that does not fit.
        assert_eq!(choose([0x10 | 0x01, 0xff, 2, 53]), None);
        assert_eq!(choose([0x20 | 0x01, 0xff, 60, 80]), None);
        // A broken capability list.
        assert_eq!(capabilities(&[MEDIA_CODEC, 6, 0, 0]), None);
    }

    #[test]
    fn media_packets_wait_for_room() {
        let media = Media::new();
        let rung = Arc::new(Mutex::new(0));
        let r = rung.clone();
        let mut sink = Sink::new(media.clone(), Arc::new(move || *r.lock().unwrap() += 1));
        for i in 0..QUEUE {
            sink.send(&[0xaa; 3], 1, i as u32 * 128).unwrap();
        }
        assert_eq!(*rung.lock().unwrap(), QUEUE);
        let first = media.take().unwrap();
        assert_eq!(first, [0x80, 96, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0xaa, 0xaa, 0xaa]);
        sink.send(&[0xbb; 3], 1, 512).unwrap();
        // Full: the sink gives up after SEND_WAIT.
        let err = sink.send(&[0xcc; 3], 1, 640).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        media.close();
        assert_eq!(sink.send(&[0xcc; 3], 1, 640).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(media.take(), None);
    }
}
