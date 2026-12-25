
#[test]
fn tone_report_finds_the_tone() {
    let rate = 44_100;
    let mut pcm = vec![0i16; rate as usize * 2 * 2];
    for i in rate as usize / 2..rate as usize * 3 / 2 {
        let s = ((i as f64 * std::f64::consts::TAU * 1000.0 / f64::from(rate)).sin() * 4000.0) as i16;
        pcm[2 * i] = s;
        pcm[2 * i + 1] = s;
    }
    let r = sbc_check::tone_report(&pcm, 2, rate, 1000.0);
    assert_eq!(r.runs, 1);
    assert!((r.seconds - 1.0).abs() <= 0.02, "{r:?}");
    assert!((r.hz - 1000.0).abs() < 2.0, "{r:?}");
    assert!(r.snr > 60.0, "{r:?}");
    // A 20 ms gap makes two stretches.
    for v in &mut pcm[2 * 44_100..2 * 44_982] {
        *v = 0;
    }
    assert_eq!(sbc_check::tone_report(&pcm, 2, rate, 1000.0).runs, 2);
}
