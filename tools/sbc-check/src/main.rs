//! sbc-check gen <out.wav> <rate> <channels> <seconds>   test signal
//! sbc-check snr <reference.wav> <decoded.wav>           SNR and delay
//! sbc-check mini <in.sbc> <channels> <subbands> <out.wav> decode with mini_sbc
use std::process::exit;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| a.get(i).and_then(|s| s.parse::<f64>().ok()).unwrap_or_else(|| usage());
    match a.first().map(String::as_str) {
        Some("gen") if a.len() == 5 => {
            let (rate, ch) = (num(2) as u32, num(3) as usize);
            let pcm = sbc_check::test_signal(rate, ch, num(4));
            sbc_check::write_wav(&a[1], rate, ch, &pcm).unwrap();
        }
        Some("snr") if a.len() == 3 => {
            let (_, ch, r) = sbc_check::read_wav(&a[1]).unwrap();
            let (_, ch2, d) = sbc_check::read_wav(&a[2]).unwrap();
            if ch != ch2 {
                eprintln!("channel counts differ");
                exit(1);
            }
            let (snr, delay) = sbc_check::snr(&r, &d, ch);
            println!("{snr:.2} dB (delay {delay})");
        }
        Some("mini") if a.len() == 5 => {
            let data = std::fs::read(&a[1]).unwrap();
            let (ch, sb) = (num(2) as usize, num(3) as usize);
            match sbc_check::decode_mini(&data, ch, sb) {
                Ok(pcm) => sbc_check::write_wav(&a[4], 44100, ch, &pcm).unwrap(),
                Err(e) => {
                    eprintln!("mini_sbc: {e}");
                    exit(1);
                }
            }
        }
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!("usage: sbc-check gen <out.wav> <rate> <channels> <seconds> | snr <ref.wav> <dec.wav> | mini <in.sbc> <channels> <subbands> <out.wav>");
    exit(2)
}
