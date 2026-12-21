//! btd: the Bluetooth daemon. It owns the chip and serves `/scheme/bt` for
//! root (redox-rpi #54).
//!
//! | File | Use |
//! |---|---|
//! | `status` | chip state, firmware build, connected devices, chip starts |
//! | `control` | one session at a time: write a request, read the answer lines; closing it cancels the request |
//!
//! | Request | Answer lines |
//! |---|---|
//! | `scan <seconds>` | what `bt scan` prints |
//! | `pair` | `device <number> <kind> <name>` per device, `choose`; after `choose <number>`: `passkey <six digits>` if it asks for one |
//! | `list` | `<number> <kind> <name> (passkey)` or `(no passkey)` per paired device |
//! | `forget <number>` | none |
//!
//! Then `done`, or `error <text>`. A device is paired only while a `pair`
//! session is open: btd never advertises and holds no connection otherwise.
//!
//! The chip is off until a request needs it and goes off again after
//! [`KEEP_ON`], because the ARM clock stays at its maximum while it is on.
//! Between requests btd does not hold the UART, so `bt`'s debug commands
//! work then. When the chip does not answer or has lost its firmware
//! (switching Wi-Fi off or on resets it), btd starts it again.
//!
//! It logs no names, addresses, keys or passkeys.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use bt::chip;
use bt::hci::{error, Hci, RESET};
use bt::pair::{self, Talk};
use bt::request::{parse_request, Request};
use bt::scan::le_scan;
use bt::store;
use redox_scheme::scheme::{register_sync_scheme, SchemeState, SchemeSync};
use redox_scheme::{CallerCtx, OpenResult, RequestKind, Response, SignalBehavior, Socket};
use syscall::dirent::{DirEntry, DirentBuf, DirentKind};
use syscall::error::*;
use syscall::flag::{MODE_DIR, MODE_FILE, O_ACCMODE, O_RDONLY, O_STAT};
use syscall::schemev2::NewFdFlags;
use syscall::{EventFlags, Stat};

/// How long the chip stays on after the last request.
const KEEP_ON: Duration = Duration::from_secs(60);
const FILES: &[&str] = &["control", "status"];

/// What both threads share.
struct Shared {
    chip: &'static str,
    build: u16,
    starts: u32,
    /// A request is being worked on, also after its session was closed.
    busy: bool,
    /// The open `control`, and whether it wants read events.
    session: Option<usize>,
    listening: bool,
    answer: VecDeque<u8>,
    /// A pairing waits for `choose`, and what came.
    choosing: bool,
    choice: Option<usize>,
}

impl Shared {
    fn status(&self) -> String {
        format!("chip {}\nfirmware {}\nconnected 0\nstarts {}\n", self.chip, self.build, self.starts)
    }
}

/// The thread that talks to the chip.
struct Chip {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
    socket: Arc<Socket>,
    /// btd switched the chip on, so it also switches it off.
    on: bool,
}

impl Chip {
    fn run(mut self, requests: Receiver<Request>) {
        loop {
            let request = if self.on { requests.recv_timeout(KEEP_ON) } else { requests.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match request {
                Ok(request) => {
                    let lines = match self.work(&request) {
                        Ok(mut lines) => {
                            lines.push("done".into());
                            lines
                        }
                        Err(err) => vec![format!("error {}", err.to_string().replace('\n', " "))],
                    };
                    self.reply(lines);
                }
                Err(RecvTimeoutError::Timeout) => {
                    chip::power_off();
                    self.on = false;
                    self.state("off", 0);
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn state(&self, chip: &'static str, build: u16) {
        let mut shared = self.shared.lock().unwrap();
        (shared.chip, shared.build) = (chip, build);
    }

    /// Queues the answer for the session, unless it was closed meanwhile.
    fn reply(&self, lines: Vec<String>) {
        self.say(lines, true);
    }

    /// Queues lines of the answer; after the last ones btd takes the next
    /// request.
    fn say(&self, lines: Vec<String>, last: bool) {
        let mut shared = self.shared.lock().unwrap();
        if last {
            (shared.busy, shared.choosing) = (false, false);
        }
        if self.cancel.load(Ordering::Relaxed) {
            return;
        }
        for line in lines {
            shared.answer.extend(line.as_bytes());
            shared.answer.push_back(b'\n');
        }
        if let Some(id) = shared.session.filter(|_| shared.listening) {
            let event = Response::post_fevent(id, EventFlags::EVENT_READ.bits());
            if let Err(err) = self.socket.write_response(event, SignalBehavior::Restart) {
                eprintln!("btd: cannot post a read event: {err}");
            }
        }
    }

    /// The chip with its firmware running, started if it is off or was reset.
    fn ready(&mut self) -> io::Result<Hci> {
        // A chip that is off cannot answer, and a command sent to it would
        // wait in the UART: ask only a chip btd has started.
        if self.on {
            let mut hci = Hci::open(|_| {})?;
            if let Ok((build, _)) = chip::version(&mut hci) {
                if build != 0 {
                    return Ok(hci);
                }
            }
            println!("btd: the chip was reset, starting it again");
        }
        self.state("starting", 0);
        self.shared.lock().unwrap().starts += 1;
        match chip::up(|_| {}) {
            Ok((hci, build)) => {
                self.on = true;
                self.state("on", build);
                Ok(hci)
            }
            Err(err) => {
                self.state("failed", 0);
                // Off and on again at the next request, not at KEEP_ON.
                self.on = false;
                if err.raw_os_error() != Some(EBUSY) && err.kind() != io::ErrorKind::ResourceBusy {
                    chip::power_off();
                }
                Err(err)
            }
        }
    }

    fn work(&mut self, request: &Request) -> io::Result<Vec<String>> {
        match *request {
            Request::Scan(seconds) => self.scan(seconds),
            Request::Pair => self.pair(),
            Request::List => Ok(store::lines(&store::load(&store::default_path())?)),
            Request::Forget(number) => {
                let path = store::default_path();
                let mut devices = store::load(&path)?;
                if !(1..=devices.len()).contains(&number) {
                    return Err(error("there is no paired device with this number".into()));
                }
                devices.remove(number - 1);
                store::save(&path, &devices)?;
                Ok(Vec::new())
            }
            Request::Choose(_) => Err(error("nothing to choose".into())),
        }
    }

    fn pair(&mut self) -> io::Result<Vec<String>> {
        let path = store::default_path();
        // Before the user does anything: can the key be stored at all?
        if store::load(&path)?.len() >= store::MAX_DEVICES {
            return Err(error(format!("{} devices are paired already; forget one first", store::MAX_DEVICES)));
        }
        let port = self.ready()?.into_port();
        let talk = Talk {
            say: &|line| {
                if line == "choose" {
                    self.shared.lock().unwrap().choosing = true;
                }
                self.say(vec![line], false);
            },
            choice: &|| self.shared.lock().unwrap().choice.take(),
            cancelled: &|| self.cancel.load(Ordering::Relaxed),
        };
        let result = pair::pair(port, &talk);
        // Ends a connection or a scan that a pairing left behind.
        if let Ok(mut hci) = Hci::open(|_| {}) {
            hci.command(RESET, &[]).ok();
        }
        let Some(device) = result? else {
            println!("btd: pairing cancelled");
            return Ok(Vec::new());
        };
        let mut devices = store::load(&path)?;
        store::add(&mut devices, device);
        store::save(&path, &devices)?;
        println!("btd: device {} paired", devices.len());
        Ok(Vec::new())
    }

    fn scan(&mut self, seconds: u64) -> io::Result<Vec<String>> {
        // Twice at most: if the chip is reset during the scan, it starts over.
        for _ in 0..2 {
            let mut hci = self.ready()?;
            let cancel = &self.cancel;
            let found = le_scan(&mut hci, seconds, || cancel.load(Ordering::Relaxed));
            if self.cancel.load(Ordering::Relaxed) {
                // Leaves no scan running if the stop command got lost.
                hci.command(RESET, &[]).ok();
                return Ok(Vec::new());
            }
            if let Ok(found) = found {
                if matches!(chip::version(&mut hci), Ok((build, _)) if build != 0) {
                    return Ok(found.lines());
                }
            }
        }
        Err(error("the chip was reset twice during the scan".into()))
    }
}

enum Handle {
    Dir,
    Status(Vec<u8>),
    Control,
}

struct BtScheme {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
    requests: Sender<Request>,
    handles: BTreeMap<usize, Handle>,
    next_id: usize,
}

impl BtScheme {
    fn insert(&mut self, handle: Handle) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.handles.insert(id, handle);
        id
    }

    fn handle(&self, id: usize) -> Result<&Handle> {
        self.handles.get(&id).ok_or(Error::new(EBADF))
    }
}

impl SchemeSync for BtScheme {
    fn scheme_root(&mut self) -> Result<usize> {
        Ok(self.insert(Handle::Dir))
    }

    fn openat(&mut self, dirfd: usize, path: &str, flags: usize, _fcntl_flags: u32, ctx: &CallerCtx) -> Result<OpenResult> {
        if ctx.uid != 0 {
            return Err(Error::new(EACCES));
        }
        if !matches!(self.handle(dirfd)?, Handle::Dir) {
            return Err(Error::new(ENOTDIR));
        }
        let stat_only = flags & O_STAT != 0;
        let id = match path.trim_matches('/') {
            "" => self.insert(Handle::Dir),
            "status" if stat_only || flags & O_ACCMODE == O_RDONLY => {
                let text = self.shared.lock().unwrap().status();
                self.insert(Handle::Status(text.into_bytes()))
            }
            "status" => return Err(Error::new(EACCES)),
            // A look at the file must not take the session.
            "control" if stat_only => self.insert(Handle::Status(Vec::new())),
            "control" => {
                let shared = self.shared.clone();
                let mut shared = shared.lock().unwrap();
                if shared.session.is_some() || shared.busy {
                    return Err(Error::new(EBUSY));
                }
                let id = self.insert(Handle::Control);
                shared.session = Some(id);
                shared.listening = false;
                shared.answer.clear();
                (shared.choosing, shared.choice) = (false, None);
                self.cancel.store(false, Ordering::Relaxed);
                id
            }
            _ => return Err(Error::new(ENOENT)),
        };
        Ok(OpenResult::ThisScheme { number: id, flags: NewFdFlags::POSITIONED })
    }

    fn read(&mut self, id: usize, buf: &mut [u8], offset: u64, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        match self.handle(id)? {
            Handle::Dir => Err(Error::new(EISDIR)),
            Handle::Status(text) => {
                let start = usize::try_from(offset).unwrap_or(usize::MAX).min(text.len());
                let len = buf.len().min(text.len() - start);
                buf[..len].copy_from_slice(&text[start..start + len]);
                Ok(len)
            }
            // Never waits: that would stop the scheme for everyone.
            Handle::Control => {
                let mut shared = self.shared.lock().unwrap();
                if shared.answer.is_empty() && !buf.is_empty() {
                    return Err(Error::new(EAGAIN));
                }
                let len = buf.len().min(shared.answer.len());
                for (to, byte) in buf.iter_mut().zip(shared.answer.drain(..len)) {
                    *to = byte;
                }
                Ok(len)
            }
        }
    }

    fn write(&mut self, id: usize, buf: &[u8], _offset: u64, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        if !matches!(self.handle(id)?, Handle::Control) {
            return Err(Error::new(EBADF));
        }
        let request = std::str::from_utf8(buf).ok().and_then(parse_request).ok_or(Error::new(EINVAL))?;
        let mut shared = self.shared.lock().unwrap();
        if let Request::Choose(number) = request {
            if !shared.choosing {
                return Err(Error::new(EINVAL));
            }
            (shared.choosing, shared.choice) = (false, Some(number));
            return Ok(buf.len());
        }
        if shared.busy {
            return Err(Error::new(EBUSY));
        }
        self.requests.send(request).map_err(|_| Error::new(EIO))?;
        shared.busy = true;
        Ok(buf.len())
    }

    fn fevent(&mut self, id: usize, flags: EventFlags, _ctx: &CallerCtx) -> Result<EventFlags> {
        if !matches!(self.handle(id)?, Handle::Control) {
            return Ok(EventFlags::empty());
        }
        let mut shared = self.shared.lock().unwrap();
        shared.listening = flags.contains(EventFlags::EVENT_READ);
        Ok(if shared.listening && !shared.answer.is_empty() { EventFlags::EVENT_READ } else { EventFlags::empty() })
    }

    // Shells truncate a file before writing to it.
    fn ftruncate(&mut self, id: usize, _len: u64, _ctx: &CallerCtx) -> Result<()> {
        match self.handle(id)? {
            Handle::Control => Ok(()),
            _ => Err(Error::new(EROFS)),
        }
    }

    fn fstat(&mut self, id: usize, stat: &mut Stat, _ctx: &CallerCtx) -> Result<()> {
        (stat.st_mode, stat.st_size) = match self.handle(id)? {
            Handle::Dir => (MODE_DIR | 0o700, 0),
            Handle::Status(text) => (MODE_FILE | 0o400, text.len() as u64),
            Handle::Control => (MODE_FILE | 0o600, 0),
        };
        Ok(())
    }

    fn fsize(&mut self, id: usize, _ctx: &CallerCtx) -> Result<u64> {
        Ok(if let Handle::Status(text) = self.handle(id)? { text.len() as u64 } else { 0 })
    }

    fn fpath(&mut self, id: usize, buf: &mut [u8], _ctx: &CallerCtx) -> Result<usize> {
        let path: &[u8] = match self.handle(id)? {
            Handle::Dir => b"/scheme/bt",
            Handle::Status(_) => b"/scheme/bt/status",
            Handle::Control => b"/scheme/bt/control",
        };
        let len = buf.len().min(path.len());
        buf[..len].copy_from_slice(&path[..len]);
        Ok(len)
    }

    fn getdents<'buf>(&mut self, id: usize, mut buf: DirentBuf<&'buf mut [u8]>, opaque_offset: u64) -> Result<DirentBuf<&'buf mut [u8]>> {
        if !matches!(self.handle(id)?, Handle::Dir) {
            return Err(Error::new(ENOTDIR));
        }
        let skip = usize::try_from(opaque_offset).unwrap_or(usize::MAX);
        for (i, name) in FILES.iter().enumerate().skip(skip) {
            buf.entry(DirEntry { inode: i as u64, name, kind: DirentKind::Regular, next_opaque_id: i as u64 + 1 })?;
        }
        Ok(buf)
    }

    fn on_close(&mut self, id: usize) {
        self.handles.remove(&id);
        let mut shared = self.shared.lock().unwrap();
        if shared.session == Some(id) {
            shared.session = None;
            shared.listening = false;
            shared.answer.clear();
            self.cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn serve() -> io::Result<()> {
    let socket = Arc::new(Socket::create()?);
    let shared = Arc::new(Mutex::new(Shared {
        chip: "off",
        build: 0,
        starts: 0,
        busy: false,
        session: None,
        listening: false,
        answer: VecDeque::new(),
        choosing: false,
        choice: None,
    }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (requests, queue) = mpsc::channel();
    let chip = Chip { shared: shared.clone(), cancel: cancel.clone(), socket: socket.clone(), on: false };
    thread::spawn(move || chip.run(queue));
    let mut scheme = BtScheme { shared, cancel, requests, handles: BTreeMap::new(), next_id: 1 };
    let mut state = SchemeState::new();
    register_sync_scheme(&socket, "bt", &mut scheme).map_err(io::Error::from)?;
    loop {
        let Some(request) = socket.next_request(SignalBehavior::Restart)? else {
            return Ok(());
        };
        let response = match request.kind() {
            RequestKind::Call(call) => call.handle_sync(&mut scheme, &mut state),
            RequestKind::OnClose { id } => {
                scheme.on_close(id);
                state.on_close(id);
                continue;
            }
            _ => continue,
        };
        if !socket.write_response(response, SignalBehavior::Restart)? {
            return Ok(());
        }
    }
}

fn main() {
    if let Err(err) = serve() {
        eprintln!("btd: {err}");
        process::exit(1);
    }
}
