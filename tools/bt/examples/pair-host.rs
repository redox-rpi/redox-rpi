//! Pairing on the build host against a chip on TCP, for `pair-check.sh`:
//! `pair-host <host:port> <key file> pair [cancel]`, `... reconnect`.
//! Chooses device 1.

use std::cell::Cell;
use std::fs::File;
use std::net::TcpStream;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::{Duration, Instant};

use bt::{pair, store};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stream = TcpStream::connect(&args[0]).expect("chip");
    stream.set_nodelay(true).unwrap();
    stream.set_nonblocking(true).unwrap();
    let port = File::from(OwnedFd::from(stream));
    let path = Path::new(&args[1]);
    let cancel_at = Cell::new(None::<Instant>);
    let result = if args[2] == "pair" {
        let say = |line: String| {
            println!("{line}");
            if args.len() > 3 && line.starts_with("passkey") {
                cancel_at.set(Some(Instant::now() + Duration::from_secs(1)));
            }
        };
        let talk = pair::Talk { say: &say, choice: &|| Some(1), cancelled: &|| cancel_at.get().is_some_and(|at| Instant::now() > at) };
        pair::pair(port, &talk).and_then(|device| {
            let Some(device) = device else { return Ok("cancelled") };
            let mut devices = store::load(path)?;
            store::add(&mut devices, device);
            store::save(path, &devices).map(|()| "paired")
        })
    } else {
        let device = store::load(path).unwrap().remove(0);
        pair::reconnect(port, &device, &|| false).map(|()| "encrypted")
    };
    match result {
        Ok(text) => println!("{text}"),
        Err(err) => println!("error {err}"),
    }
}
