# sbc: SBC encoder for Bluetooth A2DP

Step 6 of [#1497](https://github.com/redox-rpi/redox-rpi/issues/1497). A small
Rust crate, no dependencies, written from the SBC description in the A2DP
specification (appendix B): analysis filter bank, scale factors, joint
stereo, loudness and SNR bit allocation, quantization, frame header and CRC.
All modes (mono, dual channel, stereo, joint stereo), 4 or 8 subbands,
4/8/12/16 blocks, 16/32/44.1/48 kHz, bitpool 2 up to `Config::max_bitpool`.
mSBC is not included.

```rust
let config = sbc::Config::a2dp(sbc::SampleRate::Hz44100); // joint stereo, bitpool 53
let mut encoder = sbc::Encoder::new(config)?;
let n = encoder.encode_frame(&pcm, &mut frame)?; // pcm: config.pcm_len() samples, L/R interleaved
```

`sbc-encode` (this crate's binary) encodes a WAV file and has a benchmark,
`sbc-encode --bench [seconds]` (experiment
[`sbc-bench`](../../patches/experiments/sbc-bench/)).

## Checks

- `cargo test` here: frame sizes and bitrates, settings checks, the CRC of a
  known frame, bit allocation, quantizer.
- [`tools/sbc-check`](../sbc-check/) `cargo test`: our streams decoded by the
  independent `mini_sbc` decoder (mono and dual channel; it mis-decodes
  stereo and joint stereo also from libsbc's own encoder).
- `tools/sbc-check/libsbc-check.sh`: every rate, mode, allocation, subband
  and block count (256 settings) against Google's libsbc, used as a test
  oracle only: libsbc's decoder takes every frame (header and CRC), headers
  and frame sizes equal libsbc's encoder, and the SNR is at most 1 dB below
  libsbc's own encoder. Both run in CI (`code-quality.yml`).

Not bit for bit equal to libsbc: libsbc filters in 16-bit fixed point, this
crate in `f32`, so subband samples, and with them some scale factors and
sample codes, differ. Decoders do not depend on that; the SNR is the same
or better (on the test signal on average 0.24 dB better, worst −0.01 dB).
