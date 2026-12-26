//! The train requests on the build host against a chip on TCP, for
//! `train-check.sh` (redox-rpi #1331): `train-host <host:port> hubs`, or
//! `train-host <host:port> drive [lost]`. `drive` connects the hub, then
//! sends speed 50, battery, speed -30, a wrong one and stop, and lets go of
//! it as legotrain does when it ends. With `lost` it waits for the hub to
//! go away instead. It prints what btd would answer.

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::fs::File;
use std::net::TcpStream;
use std::os::fd::OwnedFd;
use std::process::exit;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use std::{io, mem};

use bt::btaudio::BtAudio;
use bt::host::Bell;
use bt::request::Request;
use bt::session::{self, Owner};
use bt::store::Device;

struct Host {
    request: RefCell<Option<Request>>,
    /// When `ready` came, and what is sent after how long.
    ready: RefCell<Option<Instant>>,
    script: RefCell<VecDeque<(u64, Request)>>,
    /// Let go after this many milliseconds; never with `lost`.
    end: Option<u64>,
}

impl Owner for Host {
    fn request(&self) -> Option<Request> {
        self.request.take()
    }
    fn say(&self, line: String) {
        println!("{line}");
        if line == "ready" {
            *self.ready.borrow_mut() = Some(Instant::now());
        }
    }
    fn choice(&self) -> Option<usize> {
        None
    }
    fn cancelled(&self) -> bool {
        let since = self.ready.borrow().map(|at| at.elapsed().as_millis() as u64);
        self.end.zip(since).is_some_and(|(end, since)| since >= end)
    }
    fn done(&self, result: Result<(), String>) {
        match result {
            Ok(()) => println!("done"),
            Err(err) => println!("error {err}"),
        }
        exit(0);
    }
    fn load(&self) -> io::Result<Vec<Device>> {
        Ok(Vec::new())
    }
    fn save(&self, _devices: &[Device]) -> io::Result<()> {
        Ok(())
    }
    fn log(&self, line: String) {
        println!("{line}");
    }
    fn connected(&self, _count: usize) {}
    fn devices(&self, _lines: Vec<String>, _audio: Option<usize>) {}
    fn held(&self) -> BTreeSet<[u8; 6]> {
        BTreeSet::new()
    }
    fn hold(&self, _address: [u8; 6], _held: bool) {}
    fn command(&self) -> Option<Request> {
        let since = self.ready.borrow().map(|at| at.elapsed().as_millis() as u64)?;
        let mut script = self.script.borrow_mut();
        if script.front().is_some_and(|(at, _)| *at <= since) {
            return script.pop_front().map(|(_, request)| request);
        }
        None
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stream = TcpStream::connect(&args[0]).expect("chip");
    stream.set_nodelay(true).unwrap();
    stream.set_nonblocking(true).unwrap();
    let port = File::from(OwnedFd::from(stream));
    let lost = args.get(2).is_some_and(|arg| arg == "lost");
    let host = Host {
        request: RefCell::new(Some(if args[1] == "hubs" { Request::Hubs(3) } else { Request::Train })),
        ready: RefCell::new(None),
        // Stop also comes for a wrong command: btd lets only these through.
        script: RefCell::new(if lost { VecDeque::new() } else { [(300, Request::Speed(50)), (800, Request::Battery), (1300, Request::Speed(-30)), (1800, Request::Stop)].into() }),
        end: (!lost).then_some(2500),
    };
    let bell: Arc<Bell> = Bell::new().unwrap();
    // btd rings when a command comes; here the clock does.
    let ringer = bell.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(50));
        ringer.ring();
    });
    let result = session::run(port, &bell, Vec::new(), &host, &BtAudio::new());
    mem::drop(host);
    match result {
        Ok(()) => println!("nothing to do"),
        Err(err) => println!("error {err}"),
    }
}
