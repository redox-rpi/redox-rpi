//! sleeptest: does a service that sleeps while it answers a request wake up?
//! (redox-rpi#1218, kernel patch 0098)
//!
//!     sleeptest [reads]      default 200
//!
//! One thread serves `/scheme/sleeptest` and sleeps 1 ms in each read, as a
//! driver does while it waits for its hardware. The main thread times each
//! read. A scheme call switches directly from the caller to the service; a
//! kernel without patch 0098 then loses the service's wake time, and the
//! read never returns.
//!
//! Prints `sleeptest: 200 reads, mean 1.2 ms, worst 4.0 ms` and exits 0, or
//! `sleeptest: read N got no answer in 5 s` and exits 1.

use std::fs::File;
use std::io::Read;
use std::process;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use redox_scheme::scheme::{register_sync_scheme, SchemeState, SchemeSync};
use redox_scheme::{CallerCtx, OpenResult, RequestKind, SignalBehavior, Socket};
use syscall::error::Result;
use syscall::schemev2::NewFdFlags;

const NAME: &str = "sleeptest";
const SLEEP: Duration = Duration::from_millis(1);
const LIMIT: Duration = Duration::from_secs(5);

struct Sleeper;

impl SchemeSync for Sleeper {
    fn scheme_root(&mut self) -> Result<usize> {
        Ok(0)
    }

    fn openat(&mut self, _dirfd: usize, _path: &str, _flags: usize, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<OpenResult> {
        Ok(OpenResult::ThisScheme { number: 1, flags: NewFdFlags::empty() })
    }

    fn read(&mut self, _id: usize, buf: &mut [u8], _offset: u64, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        thread::sleep(SLEEP);
        buf.fill(b'x');
        Ok(buf.len())
    }
}

fn serve(ready: mpsc::Sender<()>) -> std::io::Result<()> {
    let socket = Socket::create()?;
    let mut scheme = Sleeper;
    let mut state = SchemeState::new();
    register_sync_scheme(&socket, NAME, &mut scheme).map_err(std::io::Error::from)?;
    let _ = ready.send(());
    while let Some(req) = socket.next_request(SignalBehavior::Restart)? {
        let RequestKind::Call(req) = req.kind() else { continue };
        let response = req.handle_sync(&mut scheme, &mut state);
        if !socket.write_response(response, SignalBehavior::Restart)? {
            break;
        }
    }
    Ok(())
}

fn fail(text: String) -> ! {
    println!("sleeptest: {text}");
    process::exit(1);
}

fn main() {
    let reads: u32 = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(200).max(1);

    let (ready, started) = mpsc::channel();
    thread::spawn(move || {
        if let Err(err) = serve(ready) {
            fail(format!("service: {err}"));
        }
    });
    if started.recv().is_err() {
        fail("the service did not start".into());
    }

    let (done, times) = mpsc::channel();
    thread::spawn(move || {
        let mut file = match File::open(format!("/scheme/{NAME}/x")) {
            Ok(file) => file,
            Err(err) => fail(format!("open: {err}")),
        };
        let mut buf = [0u8; 16];
        for _ in 0..reads {
            let start = Instant::now();
            if let Err(err) = file.read_exact(&mut buf) {
                fail(format!("read: {err}"));
            }
            let _ = done.send(start.elapsed());
        }
    });

    let (mut sum, mut worst) = (Duration::ZERO, Duration::ZERO);
    for n in 1..=reads {
        match times.recv_timeout(LIMIT) {
            Ok(time) => {
                sum += time;
                worst = worst.max(time);
            }
            Err(_) => fail(format!("read {n} got no answer in {} s", LIMIT.as_secs())),
        }
    }
    println!(
        "sleeptest: {reads} reads, mean {:.1} ms, worst {:.1} ms",
        sum.as_secs_f64() * 1000.0 / f64::from(reads),
        worst.as_secs_f64() * 1000.0
    );
}
