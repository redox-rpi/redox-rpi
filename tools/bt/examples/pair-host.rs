//! The session on the build host against a chip on TCP, for
//! `pair-check.sh`: `pair-host <host:port> <key file> pair [cancel]`,
//! `... reconnect` or `... watch`. Pairing chooses device 1; `watch` prints
//! what happens until it is killed, `list` on its input is a request.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::net::TcpStream;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::exit;
use std::time::{Duration, Instant};

use bt::btaudio::BtAudio;
use bt::host::Bell;
use bt::request::Request;
use bt::session::{self, Owner};
use bt::store::{self, Device};

struct Host {
    path: PathBuf,
    request: RefCell<Option<Request>>,
    /// What to do: `pair`, `reconnect` or `watch`.
    what: String,
    cancel: bool,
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
        // The first line about the device decides; the session also logs
        // other things first, such as the classic setup.
        if self.what == "reconnect" && line.starts_with("device ") {
            println!("{}", if line.ends_with(" connected") { "encrypted".to_string() } else { format!("error {line}") });
            exit(0);
        }
    }
    fn connected(&self, count: usize) {
        println!("connected {count}");
    }
    fn devices(&self, _lines: Vec<String>, _audio: Option<usize>) {}
    fn held(&self) -> BTreeSet<[u8; 6]> {
        BTreeSet::new()
    }
    fn hold(&self, _address: [u8; 6], _held: bool) {}
    fn route(&self, _to: &str) {}
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stream = TcpStream::connect(&args[0]).expect("chip");
    stream.set_nodelay(true).unwrap();
    stream.set_nonblocking(true).unwrap();
    let port = File::from(OwnedFd::from(stream));
    let host = Host {
        path: PathBuf::from(&args[1]),
        request: RefCell::new((args[2] == "pair").then_some(Request::Pair)),
        what: args[2].clone(),
        cancel: args.len() > 3,
        cancel_at: Cell::new(None),
    };
    let bell = Bell::new().unwrap();
    match session::run(port, &bell, host.load().unwrap(), &host, &BtAudio::new()) {
        Ok(()) => println!("nothing to do"),
        Err(err) => println!("error {err}"),
    }
}
