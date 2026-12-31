// A busy loop for a number of seconds (default 30), to load one core (#1332).
use std::time::{Duration, Instant};
fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let end = Instant::now() + Duration::from_secs(secs);
    let mut x: f64 = 0.0;
    while Instant::now() < end {
        for _ in 0..1_000_000 {
            x = std::hint::black_box(x + 1.0);
        }
    }
}
