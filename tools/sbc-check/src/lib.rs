//! Checks for tools/sbc on the build host: a test signal, decoding with the
//! independent mini_sbc decoder, WAV files for libsbc's tools, and the SNR
//! of a decoded stream against its input.
use mini_sbc::filter_state::FilterState;
use mini_sbc::frame_decoder::FrameDecoder;
use mini_sbc::header::SBCHeader;

/// A music-like test signal: a chord of tones with slow amplitude changes,
/// a sweep and some noise, different per channel, peaks near -3 dBFS. Its
/// length is a multiple of 384 samples, so every frame size fits whole.
pub fn test_signal(rate: u32, channels: usize, seconds: f64) -> Vec<i16> {
    let n = (f64::from(rate) * seconds) as usize / 384 * 384;
    let mut seed = 0x2545_F491u32;
    let mut out = Vec::with_capacity(n * channels);
    for i in 0..n {
        let t = i as f64 / f64::from(rate);
        for ch in 0..channels {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = (seed as f64 / u32::MAX as f64 - 0.5) * 600.0;
            let tau = std::f64::consts::TAU;
            let c = ch as f64;
            let env = 0.6 + 0.4 * (tau * (0.7 + 0.3 * c) * t).sin();
            let sweep = (tau * (200.0 * t + 900.0 * t * t)).sin(); // 200 Hz rising
            let v = env * (5200.0 * (tau * (220.0 + 110.0 * c) * t).sin()
                + 3500.0 * (tau * 554.37 * t).sin()
                + 2400.0 * (tau * (1318.5 + 7.0 * c) * t).sin()
                + 900.0 * (tau * 5274.0 * t).sin())
                + 2500.0 * sweep
                + noise;
            out.push(v.clamp(-32768.0, 32767.0) as i16);
        }
    }
    out
}

/// Encodes interleaved PCM with tools/sbc (padding the last frame).
pub fn encode(cfg: sbc::Config, pcm: &[i16]) -> Vec<u8> {
    let n = cfg.pcm_len();
    let mut pcm = pcm.to_vec();
    pcm.resize(pcm.len().div_ceil(n) * n, 0);
    let mut enc = sbc::Encoder::new(cfg).unwrap();
    let mut out = Vec::new();
    enc.encode(&pcm, &mut out);
    out
}

fn decode_as<const CH: usize, const SB: usize>(mut data: &[u8]) -> Result<Vec<i16>, String>
where
    mini_sbc::sbc::Channels<CH>: mini_sbc::sbc::ValidChannels,
    mini_sbc::sbc::Subbands<SB>: mini_sbc::sbc::ValidSubbands,
{
    let mut state = FilterState::<CH, SB>::new();
    let mut out = Vec::new();
    let mut frame = 0;
    while !data.is_empty() {
        let input = &mut data;
        let h = SBCHeader::decode(input).map_err(|e| format!("frame {frame}: header {e:?}"))?;
        let dec = FrameDecoder::new(&h, &mut state, input)
            .map_err(|e| format!("frame {frame}: {e:?}"))?;
        for block in dec {
            // block: [[i16; SB]; CH]; interleave
            for s in 0..SB {
                for ch in block.iter() {
                    out.push(ch[s]);
                }
            }
        }
        frame += 1;
    }
    Ok(out)
}

/// Decodes a whole stream with mini_sbc, checking every frame's CRC.
/// Returns interleaved PCM.
pub fn decode_mini(data: &[u8], channels: usize, subbands: usize) -> Result<Vec<i16>, String> {
    match (channels, subbands) {
        (1, 4) => decode_as::<1, 4>(data),
        (1, 8) => decode_as::<1, 8>(data),
        (2, 4) => decode_as::<2, 4>(data),
        (2, 8) => decode_as::<2, 8>(data),
        _ => Err("bad channels/subbands".into()),
    }
}

/// SNR in dB of `dec` against `reference` (both interleaved), at the codec
/// delay that fits best (searched up to 1000 samples), over all channels,
/// leaving out the first and last 2000 samples. Returns (snr, delay).
pub fn snr(reference: &[i16], dec: &[i16], channels: usize) -> (f64, usize) {
    let frames = reference.len().min(dec.len()) / channels;
    let range = 2000..frames.saturating_sub(3000);
    let err = |d: usize, chs: std::ops::Range<usize>| {
        let (mut sig, mut noise) = (0f64, 0f64);
        for i in range.clone() {
            for ch in chs.clone() {
                let r = f64::from(reference[i * channels + ch]);
                let x = f64::from(dec[(i + d) * channels + ch]);
                sig += r * r;
                noise += (x - r) * (x - r);
            }
        }
        (sig, noise)
    };
    let best = (0..1000)
        .min_by(|&a, &b| err(a, 0..1).1.total_cmp(&err(b, 0..1).1))
        .unwrap();
    let (sig, noise) = err(best, 0..channels);
    (10.0 * (sig / noise.max(1e-9)).log10(), best)
}

pub fn write_wav(path: &str, rate: u32, channels: usize, pcm: &[i16]) -> std::io::Result<()> {
    let data_len = (pcm.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + pcm.len() * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&(channels as u16).to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(channels as u16 * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, b)
}

/// (rate, channels, samples) of a 16-bit PCM WAV file.
pub fn read_wav(path: &str) -> std::io::Result<(u32, usize, Vec<i16>)> {
    let d = std::fs::read(path)?;
    let u16le = |p: usize| u16::from_le_bytes([d[p], d[p + 1]]);
    let u32le = |p: usize| u32::from_le_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]]);
    let (mut rate, mut channels, mut pcm) = (0, 0, Vec::new());
    let mut p = 12;
    while p + 8 <= d.len() {
        let size = u32le(p + 4) as usize;
        let body = p + 8;
        match &d[p..p + 4] {
            b"fmt " => {
                channels = usize::from(u16le(body + 2));
                rate = u32le(body + 4);
            }
            b"data" => {
                let end = (body + size).min(d.len());
                pcm = d[body..end].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            }
            _ => {}
        }
        p = body + size + (size & 1);
    }
    Ok((rate, channels, pcm))
}

/// What [`tone_report`] finds in a decoded stream that holds one test tone
/// between silence (btaudio's QEMU check, #1497 step 8).
#[derive(Debug)]
pub struct ToneReport {
    /// Stretches of 10 ms windows louder than a tenth of the loudest: one
    /// for a tone without a gap.
    pub runs: usize,
    /// Length of the longest stretch in seconds.
    pub seconds: f64,
    /// Frequency from the zero crossings of its steady part, in Hz.
    pub hz: f64,
    /// Its steady part against the best-fitting sine at `hz` (both
    /// channels), in dB.
    pub snr: f64,
}

pub fn tone_report(pcm: &[i16], channels: usize, rate: u32, hz: f64) -> ToneReport {
    let frames = pcm.len() / channels;
    let win = (rate / 100) as usize;
    let rms: Vec<f64> = (0..frames / win)
        .map(|w| {
            let s: f64 = (w * win..(w + 1) * win).map(|i| f64::from(pcm[i * channels]).powi(2)).sum();
            (s / win as f64).sqrt()
        })
        .collect();
    let loudest = rms.iter().cloned().fold(0.0, f64::max);
    let (mut runs, mut best, mut start) = (0, (0usize, 0usize), None);
    for (w, &r) in rms.iter().chain(std::iter::once(&0.0)).enumerate() {
        match (r > loudest / 10.0 && loudest > 0.0, start) {
            (true, None) => start = Some(w),
            (false, Some(s)) => {
                runs += 1;
                if w - s > best.1 - best.0 {
                    best = (s, w);
                }
                start = None;
            }
            _ => {}
        }
    }
    // The steady part: 50 ms in from either end.
    let (a, b) = (best.0 * win + rate as usize / 20, (best.1 * win).saturating_sub(rate as usize / 20));
    if b <= a + win {
        return ToneReport { runs, seconds: (best.1 - best.0) as f64 / 100.0, hz: 0.0, snr: 0.0 };
    }
    let x = |i: usize, ch: usize| f64::from(pcm[i * channels + ch]);
    let crossings = (a + 1..b).filter(|&i| (x(i - 1, 0) < 0.0) != (x(i, 0) < 0.0)).count();
    let found = crossings as f64 / 2.0 / ((b - a) as f64 / f64::from(rate));
    let (mut sig, mut noise) = (0.0, 0.0);
    for ch in 0..channels {
        // Least squares for c·cos + s·sin + d.
        let w = std::f64::consts::TAU * hz / f64::from(rate);
        let (mut cc, mut ss, mut cs, mut c1, mut s1, mut n, mut yc, mut ys, mut y1) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for i in a..b {
            let (c, s, y) = ((w * i as f64).cos(), (w * i as f64).sin(), x(i, ch));
            cc += c * c; ss += s * s; cs += c * s; c1 += c; s1 += s; n += 1.0;
            yc += y * c; ys += y * s; y1 += y;
        }
        let m = [[cc, cs, c1], [cs, ss, s1], [c1, s1, n]];
        let [p, q, d] = solve3(m, [yc, ys, y1]);
        for i in a..b {
            let fit = p * (w * i as f64).cos() + q * (w * i as f64).sin() + d;
            sig += fit * fit;
            noise += (x(i, ch) - fit).powi(2);
        }
    }
    ToneReport { runs, seconds: (best.1 - best.0) as f64 / 100.0, hz: found, snr: 10.0 * (sig / noise.max(1e-9)).log10() }
}

fn solve3(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    let det = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(m);
    let col = |k: usize| {
        let mut t = m;
        for r in 0..3 {
            t[r][k] = v[r];
        }
        det(t) / d
    };
    [col(0), col(1), col(2)]
}
