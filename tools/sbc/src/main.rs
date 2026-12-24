//! sbc-encode: WAV (16-bit PCM) to an SBC stream, and a speed benchmark.
//!
//!     sbc-encode [options] <in.wav> <out.sbc>
//!     sbc-encode --bench [seconds] [options]
//!
//! Options: -m mono|dual|stereo|joint, -b <bitpool>, -s <subbands>,
//! -B <blocks>, -S (SNR allocation; loudness is the default),
//! -r <Hz> (--bench only; a WAV file sets its own rate).
//! The defaults are A2DP's: joint stereo (mono for a mono file), 16 blocks,
//! 8 subbands, loudness, bitpool 53.
use sbc::{Allocation, ChannelMode, Config, Encoder, SampleRate};
use std::process::exit;
use std::time::Instant;

fn usage() -> ! {
    eprintln!(
        "usage: sbc-encode [-m mono|dual|stereo|joint] [-b bitpool] [-s subbands] [-B blocks] [-S] <in.wav> <out.sbc>\n       sbc-encode --bench [seconds] [-r Hz] [options]"
    );
    exit(2)
}

fn die(msg: impl std::fmt::Display) -> ! {
    eprintln!("sbc-encode: {msg}");
    exit(1)
}

struct Args {
    mode: Option<ChannelMode>,
    bitpool: u8,
    subbands: usize,
    blocks: usize,
    allocation: Allocation,
    rate: u32,
    bench: Option<f64>,
    files: Vec<String>,
}

fn parse_args() -> Args {
    let mut a = Args {
        mode: None,
        bitpool: 53,
        subbands: 8,
        blocks: 16,
        allocation: Allocation::Loudness,
        rate: 44100,
        bench: None,
        files: Vec::new(),
    };
    let mut it = std::env::args().skip(1).peekable();
    while let Some(arg) = it.next() {
        let val = |it: &mut std::iter::Peekable<std::iter::Skip<std::env::Args>>| {
            it.next().unwrap_or_else(|| usage())
        };
        match arg.as_str() {
            "-m" => {
                a.mode = Some(match val(&mut it).as_str() {
                    "mono" => ChannelMode::Mono,
                    "dual" => ChannelMode::DualChannel,
                    "stereo" => ChannelMode::Stereo,
                    "joint" => ChannelMode::JointStereo,
                    _ => usage(),
                })
            }
            "-b" => a.bitpool = val(&mut it).parse().unwrap_or_else(|_| usage()),
            "-s" => a.subbands = val(&mut it).parse().unwrap_or_else(|_| usage()),
            "-B" => a.blocks = val(&mut it).parse().unwrap_or_else(|_| usage()),
            "-r" => a.rate = val(&mut it).parse().unwrap_or_else(|_| usage()),
            "-S" => a.allocation = Allocation::Snr,
            "--bench" => {
                a.bench = Some(match it.peek().and_then(|s| s.parse::<f64>().ok()) {
                    Some(s) => {
                        it.next();
                        s
                    }
                    None => 60.0,
                })
            }
            "-h" | "--help" => usage(),
            s if s.starts_with('-') => usage(),
            _ => a.files.push(arg),
        }
    }
    a
}

fn config(a: &Args, rate: u32, channels: usize) -> Config {
    let rate = SampleRate::from_hz(rate).unwrap_or_else(|| die(format!("unsupported rate {rate} Hz")));
    let mode = a.mode.unwrap_or(if channels == 1 { ChannelMode::Mono } else { ChannelMode::JointStereo });
    if mode.channels() != channels {
        die(format!("{channels} channel(s) in, but mode {mode:?}"));
    }
    let cfg = Config {
        rate,
        mode,
        blocks: a.blocks,
        subbands: a.subbands,
        allocation: a.allocation,
        bitpool: a.bitpool,
    };
    cfg.validate().unwrap_or_else(|e| die(e));
    cfg
}

/// The PCM of a 16-bit WAV file: (rate, channels, samples).
fn read_wav(data: &[u8]) -> (u32, usize, Vec<i16>) {
    let u16le = |p: usize| u16::from_le_bytes([data[p], data[p + 1]]);
    let u32le = |p: usize| u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        die("not a WAV file");
    }
    let (mut fmt, mut pcm) = (None, None);
    let mut p = 12;
    while p + 8 <= data.len() {
        let size = u32le(p + 4) as usize;
        let body = p + 8;
        let end = (body + size).min(data.len());
        match &data[p..p + 4] {
            b"fmt " if size >= 16 => fmt = Some((u16le(body), u16le(body + 2), u32le(body + 4), u16le(body + 14))),
            b"data" => pcm = Some(&data[body..end]),
            _ => {}
        }
        p = body + size + (size & 1);
    }
    let (format, channels, rate, bits) = fmt.unwrap_or_else(|| die("WAV without fmt chunk"));
    if !(format == 1 || format == 0xFFFE) || bits != 16 || !(channels == 1 || channels == 2) {
        die("only 16-bit PCM WAV, mono or stereo");
    }
    let pcm = pcm.unwrap_or_else(|| die("WAV without data chunk"));
    let samples = pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    (rate, channels as usize, samples)
}

fn bench(a: &Args, seconds: f64) {
    let cfg = config(a, a.rate, a.mode.map_or(2, |m| m.channels()));
    let nch = cfg.channels();
    let frames = (seconds * f64::from(cfg.rate.hz()) / cfg.samples_per_frame() as f64).ceil() as usize;
    // Test signal: two tones and a little noise, about -6 dBFS.
    let mut seed = 0x1234_5678u32;
    let pcm: Vec<i16> = (0..cfg.pcm_len() * 64)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let t = (i / nch) as f32 / cfg.rate.hz() as f32;
            let tone = (t * 440.0 * std::f32::consts::TAU).sin() * 9000.0
                + (t * 3150.0 * std::f32::consts::TAU).sin() * 5000.0;
            (tone + ((seed >> 16) as f32 - 32768.0) * 0.05) as i16
        })
        .collect();
    let mut enc = Encoder::new(cfg).unwrap();
    let mut out = vec![0u8; cfg.frame_len()];
    let mut bytes = 0usize;
    let start = Instant::now();
    for f in 0..frames {
        let chunk = &pcm[(f % 64) * cfg.pcm_len()..][..cfg.pcm_len()];
        bytes += enc.encode_frame(chunk, &mut out).unwrap();
    }
    let took = start.elapsed().as_secs_f64();
    let audio = (frames * cfg.samples_per_frame()) as f64 / f64::from(cfg.rate.hz());
    println!(
        "{:.1} s of audio ({} frames, {:?}, {} Hz, {} blocks, {} subbands, {:?}, bitpool {}, {} kbit/s) in {:.3} s: {:.2} % of one core, {:.0}x real time, {} bytes",
        audio, frames, cfg.mode, cfg.rate.hz(), cfg.blocks, cfg.subbands, cfg.allocation, cfg.bitpool,
        cfg.bitrate() / 1000, took, took / audio * 100.0, audio / took, bytes
    );
}

fn main() {
    let a = parse_args();
    if let Some(seconds) = a.bench {
        if !a.files.is_empty() {
            usage();
        }
        return bench(&a, seconds);
    }
    if a.files.len() != 2 {
        usage();
    }
    let data = std::fs::read(&a.files[0]).unwrap_or_else(|e| die(format!("{}: {e}", a.files[0])));
    let (rate, channels, mut pcm) = read_wav(&data);
    let cfg = config(&a, rate, channels);
    // Pad the last frame with silence.
    let n = cfg.pcm_len();
    pcm.resize(pcm.len().div_ceil(n) * n, 0);
    let mut enc = Encoder::new(cfg).unwrap();
    let mut out = Vec::with_capacity(pcm.len() / n * cfg.frame_len());
    enc.encode(&pcm, &mut out);
    std::fs::write(&a.files[1], &out).unwrap_or_else(|e| die(format!("{}: {e}", a.files[1])));
}
