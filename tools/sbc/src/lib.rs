//! SBC encoder: the low-complexity subband codec of Bluetooth A2DP.
//!
//! Written from the codec description in the A2DP specification (appendix B,
//! "Technical Specification of SBC"): the analysis filter bank, scale factors,
//! joint stereo, both bit allocation methods (loudness and SNR), quantization
//! and the frame format with its CRC. Every mode is supported: mono, dual
//! channel, stereo and joint stereo, 4 or 8 subbands, 4, 8, 12 or 16 blocks,
//! 16, 32, 44.1 and 48 kHz. mSBC (the wide-band speech variant) is not.
//!
//! The filter bank runs in `f32`. No dependencies, no unsafe code.
//!
//! ```
//! use sbc::{Config, Encoder, SampleRate};
//!
//! let config = Config::a2dp(SampleRate::Hz44100); // joint stereo, bitpool 53
//! let mut encoder = Encoder::new(config).unwrap();
//! let pcm = vec![0i16; config.pcm_len()]; // interleaved left/right
//! let mut frame = vec![0u8; config.frame_len()];
//! let n = encoder.encode_frame(&pcm, &mut frame).unwrap();
//! assert_eq!(n, 119);
//! assert_eq!(frame[0], 0x9C);
//! ```
#![forbid(unsafe_code)]

mod tables;

use std::fmt;

/// Sampling frequency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleRate {
    Hz16000,
    Hz32000,
    Hz44100,
    Hz48000,
}

impl SampleRate {
    pub fn hz(self) -> u32 {
        match self {
            SampleRate::Hz16000 => 16000,
            SampleRate::Hz32000 => 32000,
            SampleRate::Hz44100 => 44100,
            SampleRate::Hz48000 => 48000,
        }
    }

    pub fn from_hz(hz: u32) -> Option<Self> {
        match hz {
            16000 => Some(SampleRate::Hz16000),
            32000 => Some(SampleRate::Hz32000),
            44100 => Some(SampleRate::Hz44100),
            48000 => Some(SampleRate::Hz48000),
            _ => None,
        }
    }

    fn code(self) -> usize {
        match self {
            SampleRate::Hz16000 => 0,
            SampleRate::Hz32000 => 1,
            SampleRate::Hz44100 => 2,
            SampleRate::Hz48000 => 3,
        }
    }
}

/// Channel mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelMode {
    Mono,
    /// Two channels coded apart, each with the whole bitpool.
    DualChannel,
    /// Two channels sharing one bitpool.
    Stereo,
    /// Stereo, and per subband either left/right or mid/side, whichever
    /// needs smaller scale factors.
    JointStereo,
}

impl ChannelMode {
    pub fn channels(self) -> usize {
        match self {
            ChannelMode::Mono => 1,
            _ => 2,
        }
    }

    fn code(self) -> u8 {
        match self {
            ChannelMode::Mono => 0,
            ChannelMode::DualChannel => 1,
            ChannelMode::Stereo => 2,
            ChannelMode::JointStereo => 3,
        }
    }

    fn shared_bitpool(self) -> bool {
        matches!(self, ChannelMode::Stereo | ChannelMode::JointStereo)
    }
}

/// Bit allocation method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allocation {
    Loudness,
    Snr,
}

/// Encoder settings: one frame header's worth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub rate: SampleRate,
    pub mode: ChannelMode,
    /// 4, 8, 12 or 16.
    pub blocks: usize,
    /// 4 or 8.
    pub subbands: usize,
    pub allocation: Allocation,
    /// 2 to `Config::max_bitpool`. A2DP sinks take at least 2 to 53.
    pub bitpool: u8,
}

impl Config {
    /// The A2DP "high quality" setting every sink supports: joint stereo,
    /// 16 blocks, 8 subbands, loudness allocation, bitpool 53
    /// (328 kbit/s at 44.1 kHz, 345 kbit/s at 48 kHz).
    pub fn a2dp(rate: SampleRate) -> Config {
        Config {
            rate,
            mode: ChannelMode::JointStereo,
            blocks: 16,
            subbands: 8,
            allocation: Allocation::Loudness,
            bitpool: 53,
        }
    }

    pub fn validate(&self) -> Result<(), Error> {
        if !matches!(self.blocks, 4 | 8 | 12 | 16) {
            return Err(Error::Blocks(self.blocks));
        }
        if !matches!(self.subbands, 4 | 8) {
            return Err(Error::Subbands(self.subbands));
        }
        if self.bitpool < 2 || usize::from(self.bitpool) > self.max_bitpool() {
            return Err(Error::Bitpool(self.bitpool));
        }
        Ok(())
    }

    /// The largest bitpool for these settings: 16 × subbands (mono, dual
    /// channel) or 32 × subbands (stereo), and no more than keeps a frame
    /// smaller than the 16-bit PCM it codes, the limit libsbc's decoder
    /// checks (mono, 8 subbands, 16 blocks: 124).
    pub fn max_bitpool(&self) -> usize {
        let (m, nblk) = (self.subbands, self.blocks);
        let two = usize::from(self.channels() == 2);
        let dual = usize::from(self.mode == ChannelMode::DualChannel);
        let joint = if self.mode == ChannelMode::JointStereo { m } else { 0 };
        let max_bits = ((16 * m * nblk) << two) - 32 - ((4 * m) << two) - joint;
        let spec = if self.mode.shared_bitpool() { 32 } else { 16 } * m;
        (max_bits / (nblk << dual)).min(spec)
    }

    pub fn channels(&self) -> usize {
        self.mode.channels()
    }

    /// Samples per channel in one frame.
    pub fn samples_per_frame(&self) -> usize {
        self.blocks * self.subbands
    }

    /// Interleaved PCM samples (all channels) one frame takes.
    pub fn pcm_len(&self) -> usize {
        self.samples_per_frame() * self.channels()
    }

    /// Bytes of one frame.
    pub fn frame_len(&self) -> usize {
        let nch = self.channels();
        let bitpool = usize::from(self.bitpool);
        let data_bits = match self.mode {
            ChannelMode::Mono | ChannelMode::DualChannel => self.blocks * nch * bitpool,
            ChannelMode::Stereo => self.blocks * bitpool,
            ChannelMode::JointStereo => self.subbands + self.blocks * bitpool,
        };
        4 + (4 * self.subbands * nch) / 8 + data_bits.div_ceil(8)
    }

    /// Bits per second of the encoded stream.
    pub fn bitrate(&self) -> u32 {
        (self.frame_len() as u64 * 8 * u64::from(self.rate.hz()) / self.samples_per_frame() as u64)
            as u32
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Blocks(usize),
    Subbands(usize),
    Bitpool(u8),
    /// The PCM slice does not hold `Config::pcm_len` samples.
    PcmLen { expected: usize, got: usize },
    /// The output slice is shorter than `Config::frame_len`.
    OutputLen { expected: usize, got: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Blocks(n) => write!(f, "blocks must be 4, 8, 12 or 16, not {n}"),
            Error::Subbands(n) => write!(f, "subbands must be 4 or 8, not {n}"),
            Error::Bitpool(n) => write!(f, "bitpool {n} out of range for this mode"),
            Error::PcmLen { expected, got } => {
                write!(f, "a frame takes {expected} PCM samples, got {got}")
            }
            Error::OutputLen { expected, got } => {
                write!(f, "a frame needs {expected} bytes, got {got}")
            }
        }
    }
}

impl std::error::Error for Error {}

const MAX_SB: usize = 8;
const MAX_BLK: usize = 16;

/// The SBC encoder: keeps the analysis filter state of each channel between
/// frames, so frames must be encoded in order.
pub struct Encoder {
    config: Config,
    /// Analysis input X[0..10*M] per channel, X[0] the newest sample.
    x: [[f32; 10 * MAX_SB]; 2],
    /// Matrixing coefficients cos((k + 0.5)(i - M/2)π/M), [k][i].
    cos: [[f32; 2 * MAX_SB]; MAX_SB],
}

impl Encoder {
    pub fn new(config: Config) -> Result<Encoder, Error> {
        config.validate()?;
        let m = config.subbands;
        let mut cos = [[0f32; 2 * MAX_SB]; MAX_SB];
        for (k, row) in cos.iter_mut().enumerate().take(m) {
            for (i, c) in row.iter_mut().enumerate().take(2 * m) {
                let a = (k as f64 + 0.5) * (i as f64 - m as f64 / 2.0) * std::f64::consts::PI
                    / m as f64;
                *c = a.cos() as f32;
            }
        }
        Ok(Encoder { config, x: [[0.0; 10 * MAX_SB]; 2], cos })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Clears the filter state, as at the start of a new stream.
    pub fn reset(&mut self) {
        self.x = [[0.0; 10 * MAX_SB]; 2];
    }

    /// Encodes one frame: `pcm` holds `Config::pcm_len` samples, channels
    /// interleaved (left first). Writes `Config::frame_len` bytes to `out`
    /// and returns that length.
    pub fn encode_frame(&mut self, pcm: &[i16], out: &mut [u8]) -> Result<usize, Error> {
        let cfg = self.config;
        if pcm.len() != cfg.pcm_len() {
            return Err(Error::PcmLen { expected: cfg.pcm_len(), got: pcm.len() });
        }
        let len = cfg.frame_len();
        if out.len() < len {
            return Err(Error::OutputLen { expected: len, got: out.len() });
        }
        let (m, nch, nblk) = (cfg.subbands, cfg.channels(), cfg.blocks);

        let mut sb = [[[0f32; MAX_SB]; 2]; MAX_BLK];
        for (blk, block) in sb.iter_mut().enumerate().take(nblk) {
            for (ch, out) in block.iter_mut().enumerate().take(nch) {
                let first = blk * m * nch + ch;
                self.analyze(ch, |i| pcm[first + i * nch], out);
            }
        }

        let mut scf = [[0u8; MAX_SB]; 2];
        for (ch, row) in scf.iter_mut().enumerate().take(nch) {
            for (s, f) in row.iter_mut().enumerate().take(m) {
                *f = scale_factor(sb.iter().take(nblk).map(|b| b[ch][s]));
            }
        }

        let mut join = [false; MAX_SB];
        if cfg.mode == ChannelMode::JointStereo {
            // The last subband is never joined.
            for s in 0..m - 1 {
                let mid = |b: &[[f32; MAX_SB]; 2]| (b[0][s] + b[1][s]) * 0.5;
                let side = |b: &[[f32; MAX_SB]; 2]| (b[0][s] - b[1][s]) * 0.5;
                let scf_m = scale_factor(sb.iter().take(nblk).map(mid));
                let scf_s = scale_factor(sb.iter().take(nblk).map(side));
                if u16::from(scf_m) + u16::from(scf_s) < u16::from(scf[0][s]) + u16::from(scf[1][s]) {
                    join[s] = true;
                    scf[0][s] = scf_m;
                    scf[1][s] = scf_s;
                    for b in sb.iter_mut().take(nblk) {
                        let (l, r) = (b[0][s], b[1][s]);
                        b[0][s] = (l + r) * 0.5;
                        b[1][s] = (l - r) * 0.5;
                    }
                }
            }
        }

        let bits = allocate_bits(&cfg, &scf);

        let out = &mut out[..len];
        out.fill(0);
        let mut w = BitWriter::new(out);
        w.put(0x9C, 8);
        w.put(cfg.rate.code() as u32, 2);
        w.put((cfg.blocks / 4 - 1) as u32, 2);
        w.put(u32::from(cfg.mode.code()), 2);
        w.put(u32::from(cfg.allocation == Allocation::Snr), 1);
        w.put(u32::from(m == 8), 1);
        w.put(u32::from(cfg.bitpool), 8);
        w.put(0, 8); // CRC, filled in below
        if cfg.mode == ChannelMode::JointStereo {
            for &j in join.iter().take(m) {
                w.put(u32::from(j), 1);
            }
        }
        for row in scf.iter().take(nch) {
            for &f in row.iter().take(m) {
                w.put(u32::from(f), 4);
            }
        }
        let crc_end = w.pos;
        for block in sb.iter().take(nblk) {
            for ch in 0..nch {
                for s in 0..m {
                    let nb = bits[ch][s];
                    if nb > 0 {
                        w.put(quantize(block[ch][s], scf[ch][s], nb), nb);
                    }
                }
            }
        }
        debug_assert!(w.pos <= len * 8);
        out[3] = crc8(out, crc_end);
        Ok(len)
    }

    /// Encodes as many whole frames as `pcm` holds, appending them to `out`.
    /// Returns the number of PCM samples used; the rest (less than one
    /// frame) is for the next call.
    pub fn encode(&mut self, pcm: &[i16], out: &mut Vec<u8>) -> usize {
        let (n, flen) = (self.config.pcm_len(), self.config.frame_len());
        let mut used = 0;
        while pcm.len() - used >= n {
            let start = out.len();
            out.resize(start + flen, 0);
            self.encode_frame(&pcm[used..used + n], &mut out[start..])
                .expect("lengths checked");
            used += n;
        }
        used
    }

    /// One block of the analysis filter bank for one channel: M new input
    /// samples (`input(0)` the oldest) give M subband samples.
    fn analyze(&mut self, ch: usize, input: impl Fn(usize) -> i16, out: &mut [f32; MAX_SB]) {
        let m = self.config.subbands;
        let x = &mut self.x[ch][..10 * m];
        x.copy_within(0..9 * m, m);
        for i in 0..m {
            x[m - 1 - i] = f32::from(input(i));
        }
        let c: &[f32] = if m == 8 { &tables::PROTO_8 } else { &tables::PROTO_4 };
        let mut y = [0f32; 2 * MAX_SB];
        for (i, yi) in y.iter_mut().enumerate().take(2 * m) {
            let mut acc = 0f32;
            for j in 0..5 {
                let n = i + j * 2 * m;
                acc += c[n] * x[n];
            }
            *yi = acc;
        }
        for (k, o) in out.iter_mut().enumerate().take(m) {
            let row = &self.cos[k];
            let mut acc = 0f32;
            for i in 0..2 * m {
                acc += row[i] * y[i];
            }
            *o = acc;
        }
    }
}

/// The smallest scale factor s with |sample| < 2^(s+1) for every sample
/// (at most 15).
fn scale_factor(samples: impl Iterator<Item = f32>) -> u8 {
    let max = samples.fold(0f32, |m, v| m.max(v.abs()));
    let mut s = 0u8;
    while s < 15 && max >= (2u32 << s) as f32 {
        s += 1;
    }
    s
}

/// Quantizes a subband sample to `bits` bits with the scale factor
/// 2^(scf+1), as the specification does:
/// ((sample / 2^(scf+1) + 1) × (2^bits − 1)) / 2, rounded down.
fn quantize(sample: f32, scf: u8, bits: u32) -> u32 {
    let levels = ((1u32 << bits) - 1) as f32;
    let v = ((sample / (2u32 << scf) as f32 + 1.0) * levels * 0.5).floor();
    v.clamp(0.0, levels) as u32
}

/// The bit allocation of the specification (both methods, all modes).
/// Decoders compute the same from the scale factors in the frame.
pub fn allocate_bits(cfg: &Config, scf: &[[u8; MAX_SB]; 2]) -> [[u32; MAX_SB]; 2] {
    let m = cfg.subbands;
    let nch = cfg.channels();
    let mut need = [[0i32; MAX_SB]; 2];
    for ch in 0..nch {
        for s in 0..m {
            let f = i32::from(scf[ch][s]);
            need[ch][s] = match cfg.allocation {
                Allocation::Snr => f,
                Allocation::Loudness => {
                    if f == 0 {
                        -5
                    } else {
                        let off = if m == 4 {
                            tables::LOUDNESS_4[cfg.rate.code()][s]
                        } else {
                            tables::LOUDNESS_8[cfg.rate.code()][s]
                        };
                        let loudness = f - off;
                        if loudness > 0 {
                            loudness / 2
                        } else {
                            loudness
                        }
                    }
                }
            };
        }
    }
    let mut bits = [[0u32; MAX_SB]; 2];
    let pool = i32::from(cfg.bitpool);
    if cfg.mode.shared_bitpool() {
        // Both channels share the pool; the order is ch0 sb0, ch1 sb0, ch0 sb1, ...
        let order: Vec<(usize, usize)> = (0..m).flat_map(|s| [(0, s), (1, s)]).collect();
        distribute(&need, &mut bits, &order, pool);
    } else {
        for ch in 0..nch {
            let order: Vec<(usize, usize)> = (0..m).map(|s| (ch, s)).collect();
            distribute(&need, &mut bits, &order, pool);
        }
    }
    bits
}

fn distribute(
    need: &[[i32; MAX_SB]; 2],
    bits: &mut [[u32; MAX_SB]; 2],
    order: &[(usize, usize)],
    pool: i32,
) {
    let max_need = order.iter().map(|&(c, s)| need[c][s]).max().unwrap_or(0);
    let mut bitcount = 0;
    let mut slicecount = 0;
    let mut bitslice = max_need + 1;
    loop {
        bitslice -= 1;
        bitcount += slicecount;
        slicecount = 0;
        for &(c, s) in order {
            let n = need[c][s];
            if n > bitslice + 1 && n < bitslice + 16 {
                slicecount += 1;
            } else if n == bitslice + 1 {
                slicecount += 2;
            }
        }
        if bitcount + slicecount >= pool {
            break;
        }
    }
    if bitcount + slicecount == pool {
        bitcount += slicecount;
        bitslice -= 1;
    }
    for &(c, s) in order {
        let n = need[c][s];
        bits[c][s] = if n < bitslice + 2 { 0 } else { (n - bitslice).min(16) as u32 };
    }
    for &(c, s) in order {
        if bitcount >= pool {
            break;
        }
        let b = bits[c][s];
        if (2..16).contains(&b) {
            bits[c][s] += 1;
            bitcount += 1;
        } else if need[c][s] == bitslice + 1 && pool > bitcount + 1 {
            bits[c][s] = 2;
            bitcount += 2;
        }
    }
    for &(c, s) in order {
        if bitcount >= pool {
            break;
        }
        if bits[c][s] < 16 {
            bits[c][s] += 1;
            bitcount += 1;
        }
    }
}

/// CRC-8 of the frame (polynomial x^8 + x^4 + x^3 + x^2 + 1, start 0x0F)
/// over bytes 1 and 2 and the bits from byte 4 up to `end_bit` (joint flags
/// and scale factors).
fn crc8(frame: &[u8], end_bit: usize) -> u8 {
    let mut crc: u8 = 0x0F;
    let mut feed = |bit: u8| {
        let top = (crc >> 7) ^ bit;
        crc <<= 1;
        if top != 0 {
            crc ^= 0x1D;
        }
    };
    for byte in &frame[1..3] {
        for i in (0..8).rev() {
            feed((byte >> i) & 1);
        }
    }
    for pos in 32..end_bit {
        feed((frame[pos / 8] >> (7 - pos % 8)) & 1);
    }
    crc
}

struct BitWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> BitWriter<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        BitWriter { buf, pos: 0 }
    }

    fn put(&mut self, value: u32, bits: u32) {
        for i in (0..bits).rev() {
            if (value >> i) & 1 != 0 {
                self.buf[self.pos / 8] |= 0x80 >> (self.pos % 8);
            }
            self.pos += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a2dp_high_quality_sizes() {
        let c = Config::a2dp(SampleRate::Hz44100);
        assert_eq!(c.frame_len(), 119);
        assert_eq!(c.bitrate(), 327_993);
        let c = Config::a2dp(SampleRate::Hz48000);
        assert_eq!(c.bitrate(), 357_000);
    }

    #[test]
    fn frame_lengths_of_every_mode() {
        let mut c = Config::a2dp(SampleRate::Hz44100);
        c.mode = ChannelMode::Mono;
        c.bitpool = 31;
        assert_eq!(c.frame_len(), 4 + 4 + (16 * 31usize).div_ceil(8));
        c.mode = ChannelMode::DualChannel;
        assert_eq!(c.frame_len(), 4 + 8 + (16 * 2 * 31usize).div_ceil(8));
        c.mode = ChannelMode::Stereo;
        assert_eq!(c.frame_len(), 4 + 8 + (16 * 31usize).div_ceil(8));
        c.subbands = 4;
        c.blocks = 4;
        c.mode = ChannelMode::JointStereo;
        assert_eq!(c.frame_len(), 4 + 4 + (4 + 4 * 31usize).div_ceil(8));
    }

    #[test]
    fn rejects_bad_settings() {
        let mut c = Config::a2dp(SampleRate::Hz44100);
        c.bitpool = 1;
        assert_eq!(c.validate(), Err(Error::Bitpool(1)));
        c.subbands = 4;
        c.bitpool = 129; // over 32 × 4
        assert_eq!(c.validate(), Err(Error::Bitpool(129)));
        c.subbands = 8;
        assert_eq!(c.max_bitpool(), 249); // a frame stays below the PCM size
        c.bitpool = 250;
        assert!(c.validate().is_err());
        c.bitpool = 249;
        assert!(c.validate().is_ok());
        c.mode = ChannelMode::Mono;
        assert_eq!(c.max_bitpool(), 124);
        c.bitpool = 125;
        assert!(c.validate().is_err());
        c.bitpool = 124;
        assert!(c.validate().is_ok());
        c.blocks = 5;
        assert_eq!(c.validate(), Err(Error::Blocks(5)));
    }

    /// A real frame (mono, 16 kHz, 4 blocks, 4 subbands, bitpool 24) from
    /// the test data of the mini_sbc decoder: header 9C 00 18, CRC C1, scale
    /// factors A9 76.
    #[test]
    fn crc_of_a_known_frame() {
        let frame = [0x9C, 0x00, 0x18, 0xC1, 0xA9, 0x76];
        assert_eq!(crc8(&frame, 32 + 16), 0xC1);
    }

    #[test]
    fn allocation_uses_the_whole_bitpool() {
        for cfg in [
            Config::a2dp(SampleRate::Hz44100),
            Config { allocation: Allocation::Snr, ..Config::a2dp(SampleRate::Hz48000) },
            Config { mode: ChannelMode::Mono, bitpool: 31, ..Config::a2dp(SampleRate::Hz32000) },
        ] {
            let scf = [[9, 8, 7, 6, 5, 4, 3, 2], [8, 8, 6, 6, 4, 4, 2, 1]];
            let bits = allocate_bits(&cfg, &scf);
            let total: u32 = bits.iter().take(cfg.channels()).flatten().sum();
            assert_eq!(total, u32::from(cfg.bitpool), "{cfg:?}: {bits:?}");
        }
    }

    #[test]
    fn silence_has_zero_scale_factors() {
        let cfg = Config::a2dp(SampleRate::Hz44100);
        let mut enc = Encoder::new(cfg).unwrap();
        let mut out = vec![0u8; cfg.frame_len()];
        enc.encode_frame(&vec![0; cfg.pcm_len()], &mut out).unwrap();
        assert_eq!(&out[..3], &[0x9C, 0xBD, 53]);
        // no joined subband, all scale factors 0
        assert!(out[4..13].iter().all(|&b| b == 0));
    }

    #[test]
    fn quantizer_ends() {
        assert_eq!(quantize(0.0, 0, 4), 7);
        assert_eq!(quantize(-2.0, 0, 4), 0);
        assert_eq!(quantize(1.999, 0, 4), 14);
        assert_eq!(quantize(5.0, 0, 4), 15); // clamped
    }

    #[test]
    fn scale_factor_bounds() {
        assert_eq!(scale_factor([0.0f32].into_iter()), 0);
        assert_eq!(scale_factor([1.9f32].into_iter()), 0);
        assert_eq!(scale_factor([2.0f32].into_iter()), 1);
        assert_eq!(scale_factor([-40000.0f32].into_iter()), 15);
    }
}
