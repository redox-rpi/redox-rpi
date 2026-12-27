//! tools/sbc decoded by the independent mini_sbc decoder, which checks each
//! frame's CRC and computes the bit allocation itself from the scale
//! factors: a wrong allocation or frame layout gives a CRC error or noise,
//! so a good SNR checks the whole bitstream.
//!
//! Mono and dual channel only: mini_sbc 0.1.7 also rejects the stereo and
//! joint stereo frames of Google's libsbc encoder (CRC error, wrong frame
//! length), so it cannot judge those modes. libsbc-check.sh covers every
//! mode with libsbc's decoder.
use sbc::{Allocation, ChannelMode, Config, SampleRate};
use sbc_check::{decode_mini, encode, snr, test_signal};

fn check(cfg: Config, min_snr: f64) -> f64 {
    let nch = cfg.channels();
    let pcm = test_signal(cfg.rate.hz(), nch, 1.0);
    let stream = encode(cfg, &pcm);
    assert_eq!(stream.len() % cfg.frame_len(), 0);
    let dec = decode_mini(&stream, nch, cfg.subbands).unwrap_or_else(|e| panic!("{cfg:?}: {e}"));
    let (db, delay) = snr(&pcm, &dec, nch);
    println!("{cfg:?}: {db:.1} dB, delay {delay}");
    assert!(db >= min_snr, "{cfg:?}: SNR {db:.1} dB < {min_snr} dB");
    db
}

#[test]
fn a2dp_rates_dual_channel() {
    for rate in [SampleRate::Hz44100, SampleRate::Hz48000] {
        check(Config { mode: ChannelMode::DualChannel, ..Config::a2dp(rate) }, 40.0);
    }
}

#[test]
fn every_mode_allocation_and_size() {
    for rate in [SampleRate::Hz16000, SampleRate::Hz32000, SampleRate::Hz44100, SampleRate::Hz48000] {
        for mode in [ChannelMode::Mono, ChannelMode::DualChannel] {
            for allocation in [Allocation::Loudness, Allocation::Snr] {
                for subbands in [4, 8] {
                    for blocks in [4, 8, 12, 16] {
                        let bitpool = (subbands * 5 / 2) as u8;
                        let cfg = Config { rate, mode, blocks, subbands, allocation, bitpool };
                        check(cfg, 12.0);
                    }
                }
            }
        }
    }
}

#[test]
fn bitpool_range() {
    let mut last = f64::MIN;
    // mini_sbc 0.1.7 decodes libsbc's own frames wrongly above about
    // bitpool 64 (mono, 8 subbands), so the range ends there here;
    // libsbc-check.sh and the unit tests cover the rest.
    for bitpool in [2u8, 10, 19, 35, 53, 64] {
        let cfg = Config { mode: ChannelMode::Mono, bitpool, ..Config::a2dp(SampleRate::Hz44100) };
        let db = check(cfg, f64::MIN);
        assert!(db > last, "bitpool {bitpool}: {db:.1} dB, not above {last:.1} dB");
        last = db;
    }
    assert!(last > 55.0, "bitpool 64: {last:.1} dB");
}
