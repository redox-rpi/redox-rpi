// Plain loop only, no clock reads inside it: N float adds (default 6e8),
// timed with one clock read before and one after (#1332).
use std::time::Instant;
fn main() {
    let n: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(6e8);
    let mut b: f64 = 0.0;
    let t = Instant::now();
    loop {
        b = b + 1.0;
        if b > n {
            break;
        }
    }
    let ms = t.elapsed().as_millis();
    println!("{:.3e} after elapsed time {} millisecs", b, ms);
    println!("{} per millisecond", b / ms as f64);
}
