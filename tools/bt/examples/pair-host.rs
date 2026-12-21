//! The session on the build host against a chip on TCP, for
//! `pair-check.sh`: `pair-host <host:port> <key file> pair [cancel]`,
//! `... pair verbose`, `... reconnect` or `... watch`. Pairing chooses device 1; `watch` prints
//! what happens until it is killed, also the keys; `watch slow` takes 30 ms
//! for each key, as if the computer was busy.

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io;
use std::net::TcpStream;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::exit;
use std::time::{Duration, Instant};

use bt::host::Bell;
use bt::keys::{Change, Pointer};
use bt::request::Request;
use bt::session::{self, Owner};
use bt::store::{self, Device};

struct Host {
    path: PathBuf,
    request: RefCell<Option<Request>>,
    /// What to do: `pair`, `reconnect` or `watch`.
    what: String,
    cancel: bool,
    slow: bool,
    cancel_at: Cell<Option<Instant>>,
}

impl Owner for Host {
    fn request(&self) -> Option<Request> {
        self.request.take()
    }
    fn say(&self, line: String) {
        println!("{line}");
        if self.cancel && line.starts_with("passkey") {
            self.cancel_at.set(Some(Instant::now() + Duration::from_secs(1)));
        }
    }
    fn choice(&self) -> Option<usize> {
        Some(1)
    }
    fn cancelled(&self) -> bool {
        self.cancel_at.get().is_some_and(|at| Instant::now() > at)
    }
    fn done(&self, result: Result<(), String>) {
        match result {
            _ if self.cancelled() => println!("cancelled"),
            Ok(()) => println!("paired"),
            Err(err) => println!("error {err}"),
        }
        exit(0);
    }
    fn load(&self) -> io::Result<Vec<Device>> {
        store::load(&self.path)
    }
    fn save(&self, devices: &[Device]) -> io::Result<()> {
        store::save(&self.path, devices)
    }
    fn log(&self, line: String) {
        println!("{line}");
        if self.what == "reconnect" {
            println!("{}", if line.ends_with(" connected") { "encrypted".to_string() } else { format!("error {line}") });
            exit(0);
        }
    }
    fn connected(&self, count: usize) {
        println!("connected {count}");
    }
    fn key(&self, (key, down): Change) {
        if self.slow {
            std::thread::sleep(Duration::from_millis(30));
        }
        println!("key {key:02x} {}", if down { "down" } else { "up" });
    }
    fn pointer(&self, change: Pointer) {
        println!("mouse {change:?}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stream = TcpStream::connect(&args[0]).expect("chip");
    stream.set_nodelay(true).unwrap();
    stream.set_nonblocking(true).unwrap();
    let port = File::from(OwnedFd::from(stream));
    let host = Host {
        path: PathBuf::from(&args[1]),
        request: RefCell::new((args[2] == "pair").then_some(Request::Pair { verbose: args.get(3).is_some_and(|arg| arg == "verbose") })),
        what: args[2].clone(),
        cancel: args.get(3).is_some_and(|arg| arg == "cancel"),
        slow: args.get(3).is_some_and(|arg| arg == "slow"),
        cancel_at: Cell::new(None),
    };
    let bell = Bell::new().unwrap();
    match session::run(port, &bell, host.load().unwrap(), &host) {
        Ok(()) => println!("nothing to do"),
        Err(err) => println!("error {err}"),
    }
}
