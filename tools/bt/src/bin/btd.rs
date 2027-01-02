//! btd: the Bluetooth daemon. It serves `/scheme/bt` (redox-rpi #54; the
//! API of #1497 decision 4, written down in `tools/bt/API.md`) and talks standard HCI to an adapter, `/scheme/hci<n>` (#1497
//! decision 5): the first one that is ready, else the first one, which it
//! switches on. It knows no chip and no board; `bcm-hcid` is the Pi's
//! adapter.
//!
//! | File | Use |
//! |---|---|
//! | `status` | any user: chip state, firmware build, the adapter and its speed, connected devices, adapter starts, the device the sound plays to, the change counter |
//! | `devices` | any user: one line per paired device ([`store::api_line`]) |
//! | `events` | any user: the change counter, once per change; wait with the event queue |
//! | `control` | root and the group `bluetooth`; one session at a time: write a request, read the answer lines; closing it cancels the request |
//!
//! | Request | Answer lines |
//! |---|---|
//! | `scan <seconds>` | what `bt scan` prints |
//! | `pair` | `device <number> <kind> <name>` per device, `choose`; after `choose <number>`: `passkey <six digits>` if it asks for one |
//! | `list` | `<number> <kind> <name> (passkey)` or `(no passkey)` per paired device, with `, connected` in the brackets if it is |
//! | `forget <number>` | none |
//! | `hubs <seconds>` | `hub <number> <kind> rssi <dBm>` per LEGO train hub, `hubs: <count>` |
//! | `train` | `hub <kind>`, what is plugged in, `battery <percent> %`, `ready`; then `speed <-100..100>` (`speed <n>`), `stop` (`stopped`) and `battery` until `control` is closed: the motors brake and the hub is let go |
//!
//! Then `done`, or `error <text>`. A device is paired only while a `pair`
//! session is open: btd never advertises, so nothing can connect to it.
//!
//! While devices are paired, the chip is on and btd connects them whenever
//! they show up ([`session`]): after a reboot, after they slept, and after
//! the chip was reset (switching Wi-Fi off or on does that).
//!
//! Without a paired device the chip is off until a request needs it and goes
//! off again after [`KEEP_ON`], because the ARM clock stays at its maximum
//! while it is on. Between requests btd does not hold the adapter's `data`
//! then, so `bt`'s debug commands work.
//!
//! It logs no names, addresses, keys or passkeys.
//!
//! btd also serves `/scheme/btaudio`, the Bluetooth sound output for
//! `audiod` (#1497 step 8, [`bt::btaudio`]). `btd --audio-only --fake-sink
//! <file>` serves only that, with no chip: a stream that writes the SBC
//! frames to the file, for tests.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bt::btaudio::{BtAudio, FileSink, Stream, FAKE_PAYLOAD_MAX};
use bt::chip;
use bt::hci::{error, Hci, RESET};
use bt::transport;
use bt::host::Bell;
use bt::request::{parse_request, Request};
use bt::scan::le_scan;
use bt::session::{self, Owner};
use bt::store::{self, Device};
use redox_scheme::scheme::{register_sync_scheme, SchemeState, SchemeSync};
use redox_scheme::{CallerCtx, OpenResult, RequestKind, Response, SignalBehavior, Socket};
use syscall::dirent::{DirEntry, DirentBuf, DirentKind};
use syscall::error::*;
use syscall::flag::{MODE_DIR, MODE_FILE, O_ACCMODE, O_RDONLY, O_STAT};
use syscall::schemev2::NewFdFlags;
use syscall::{EventFlags, Stat};

#[path = "../btaudio_scheme.rs"]
mod btaudio_scheme;

/// How long the chip stays on after the last request.
const KEEP_ON: Duration = Duration::from_secs(60);
/// The data partition is mounted after btd has started: so long btd looks for
/// the list of paired devices again, so often.
const BOOT: Duration = Duration::from_secs(120);
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// The longest pause after the chip failed.
const MAX_PAUSE: u64 = 60;
const FILES: &[&str] = &["control", "devices", "events", "status"];

/// What both threads share.
struct Shared {
    chip: &'static str,
    build: u16,
    /// The adapter in use, its speed and how often it was started.
    adapter: String,
    speed: String,
    starts: u32,
    connected: usize,
    /// A request is being worked on, also after its session was closed.
    busy: bool,
    /// The open `control`, and whether it wants read events.
    session: Option<usize>,
    listening: bool,
    answer: VecDeque<u8>,
    /// A pairing waits for `choose`, and what came.
    choosing: bool,
    choice: Option<usize>,
    /// `/scheme/bt/devices`, and the device the sound plays to.
    devices: String,
    audio: Option<usize>,
    /// Counts the changes of status and devices; the open `events` files,
    /// with the count each has seen and whether it wants read events.
    changes: u64,
    watchers: BTreeMap<usize, (u64, bool)>,
    /// A train is driven, and what was asked for it.
    driving: bool,
    commands: VecDeque<Request>,
}

impl Shared {
    /// Fields are only ever added, never renamed (#1497 decision 4).
    fn status(&self) -> String {
        let audio = self.audio.map_or("none".to_string(), |n| n.to_string());
        format!(
            "chip {}\nfirmware {}\nadapter {}\nbaud {}\nconnected {}\nstarts {}\naudio {audio}\nchanges {}\n",
            self.chip, self.build, self.adapter, self.speed, self.connected, self.starts, self.changes
        )
    }

    /// Something changed: every `events` reader that waits is told.
    fn changed(&mut self, socket: &Socket) {
        self.changes += 1;
        for (&id, _) in self.watchers.iter().filter(|(_, (_, listening))| *listening) {
            let event = Response::post_fevent(id, EventFlags::EVENT_READ.bits());
            if let Err(err) = socket.write_response(event, SignalBehavior::Restart) {
                eprintln!("btd: cannot post an event: {err}");
            }
        }
    }
}

/// Root, and the members of the group `bluetooth` (by primary group or by
/// /etc/group), may use `control`.
fn allowed(ctx: &CallerCtx) -> bool {
    if ctx.uid == 0 {
        return true;
    }
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    let (group, passwd) = (read("/etc/group"), read("/etc/passwd"));
    // /etc/passwd: name;uid;gid;full name;home;shell
    let name = passwd.lines().map(|l| l.split(';').collect::<Vec<_>>()).find(|f| f.len() >= 3 && f[1].parse() == Ok(ctx.uid)).map(|f| f[0].to_string());
    // /etc/group: name;x;gid;member,member
    group.lines().map(|l| l.split(';').collect::<Vec<_>>()).filter(|f| f.len() >= 3 && f[0] == "bluetooth").any(|f| {
        f[2].parse() == Ok(ctx.gid) || name.as_deref().is_some_and(|name| f.get(3).is_some_and(|m| m.split(',').any(|m| m.trim() == name)))
    })
}

/// The thread that talks to the chip.
struct Chip {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
    socket: Arc<Socket>,
    bell: Arc<Bell>,
    queue: Receiver<Request>,
    /// A request that came and was not worked on yet.
    next: RefCell<Option<Request>>,
    /// The request the session works on, and whether that is its second try.
    working: RefCell<Option<Request>>,
    again: Cell<bool>,
    /// btd switched the chip on, so it also switches it off.
    on: bool,
    /// The adapter btd uses.
    adapter: Option<String>,
    /// `/scheme/btaudio`: a stream to headphones plays through it.
    audio: Arc<BtAudio>,
    /// Devices disconnected on request, by address (session::Owner::held).
    held: RefCell<BTreeSet<[u8; 6]>>,
}

impl Chip {
    fn run(mut self) {
        let started = Instant::now();
        // Failures in a row, and whether the key file was complained about.
        let (mut failures, mut bad_file) = (0u32, false);
        loop {
            let devices = store::load(&store::default_path()).unwrap_or_else(|err| {
                if !bad_file {
                    eprintln!("btd: no paired device is connected: {err}");
                }
                bad_file = true;
                Vec::new()
            });
            let held = self.held.borrow().clone();
            let offline = devices.iter().enumerate();
            let offline = offline.map(|(i, d)| store::api_line(i + 1, d, if held.contains(&d.address) { "held" } else { "disconnected" }, false));
            self.devices(offline.collect(), None);
            if self.next.borrow().is_none() && (devices.is_empty() || failures > 0) {
                let wait = if !devices.is_empty() {
                    Some(Duration::from_secs((5 << failures.min(5)).min(MAX_PAUSE)))
                } else if self.on {
                    Some(KEEP_ON)
                } else {
                    (started.elapsed() < BOOT).then_some(LOOK_AGAIN)
                };
                let request = match wait {
                    Some(wait) => self.queue.recv_timeout(wait),
                    None => self.queue.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match request {
                    Ok(request) => *self.next.borrow_mut() = Some(request),
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) if devices.is_empty() => {
                        if self.on {
                            self.power_off();
                            self.on = false;
                            self.state("off", 0);
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            // Some requests need no session with the chip.
            let request = self.next.borrow().clone();
            match request {
                Some(Request::List) => self.finish(store::load(&store::default_path()).map(|devices| store::lines(&devices, |_| false))),
                Some(Request::Forget(number)) => self.finish(forget(number)),
                Some(Request::Choose(_)) => self.finish(Err(error("nothing to choose".into()))),
                Some(Request::Scan(seconds)) if devices.is_empty() => {
                    let result = self.scan(seconds);
                    self.finish(result);
                }
                Some(Request::Inquiry(seconds)) if devices.is_empty() => {
                    let result = self.ready().and_then(|mut hci| bt::classic::inquiry_direct(&mut hci, seconds));
                    let result = result.map(|found| {
                        let mut lines: Vec<String> = found.values().map(bt::classic::line).collect();
                        lines.push(format!("inquiry: {} devices", found.len()));
                        lines
                    });
                    self.finish(result);
                }
                _ => match self.session(devices) {
                    Ok(()) => failures = 0,
                    Err(err) => {
                        if failures == 0 {
                            eprintln!("btd: {err}");
                        }
                        failures += 1;
                    }
                },
            }
        }
    }

    /// Answers the request that was taken from `next`.
    fn finish(&self, result: io::Result<Vec<String>>) {
        self.next.borrow_mut().take();
        match result {
            Ok(mut lines) => {
                lines.push("done".into());
                self.reply(lines);
            }
            Err(err) => self.refuse(&err.to_string()),
        }
    }

    fn refuse(&self, err: &str) {
        self.reply(vec![format!("error {}", err.replace('\n', " "))]);
    }

    /// Starts the chip if necessary, and holds the paired devices until none
    /// is left or the chip fails.
    fn session(&mut self, devices: Vec<Device>) -> io::Result<()> {
        let port = match self.ready() {
            Ok(hci) => hci.into_port(),
            Err(err) => {
                if self.next.borrow_mut().take().is_some() {
                    self.refuse(&err.to_string());
                }
                return Err(err);
            }
        };
        let bell = self.bell.clone();
        let started = Instant::now();
        let audio = self.audio.clone();
        let result = session::run(port, &bell, devices, self, &audio);
        // Ends what the session left behind.
        if let Some(mut hci) = self.adapter.as_deref().and_then(|name| Hci::adapter(name, |_| {}).ok()) {
            hci.command(RESET, &[]).ok();
        }
        if let Some(request) = self.working.take() {
            // The chip was reset meanwhile: a scan starts over, once.
            if matches!(request, Request::Scan(_)) && !self.again.replace(true) {
                *self.next.borrow_mut() = Some(request);
            } else {
                self.refuse(&result.as_ref().err().map_or("the session ended".into(), |err| err.to_string()));
            }
        }
        match result {
            // After a while it is no failure in a row.
            Err(err) if started.elapsed() > Duration::from_secs(MAX_PAUSE) => {
                println!("btd: {err}");
                Ok(())
            }
            result => result,
        }
    }

    /// Switches the adapter off, if btd has one.
    fn power_off(&self) {
        if let Some(name) = &self.adapter {
            if let Err(err) = transport::command(name, "power off") {
                println!("btd: {err}");
            }
        }
    }

    /// Takes the adapter's speed and starts into the status.
    fn note(&self, name: &str) {
        let ctl = transport::read_ctl(name).unwrap_or_default();
        let mut shared = self.shared.lock().unwrap();
        shared.adapter = name.to_string();
        shared.speed = ctl.get("speed").cloned().unwrap_or_default();
        shared.starts = ctl.get("starts").and_then(|s| s.parse().ok()).unwrap_or(shared.starts);
    }

    fn state(&self, chip: &'static str, build: u16) {
        let mut shared = self.shared.lock().unwrap();
        if (shared.chip, shared.build) != (chip, build) {
            (shared.chip, shared.build) = (chip, build);
            shared.changed(&self.socket);
        }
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
            (shared.busy, shared.choosing, shared.driving) = (false, false, false);
            shared.commands.clear();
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

    /// The adapter, started if it is off. Opening its `data` checks it: a
    /// chip that was reset is started again by its transport then.
    fn ready(&mut self) -> io::Result<Hci> {
        if let Some(name) = self.adapter.clone().filter(|_| self.on) {
            match Hci::adapter(&name, |_| {}) {
                Ok(mut hci) => {
                    if chip::version(&mut hci).is_ok() {
                        self.note(&name);
                        return Ok(hci);
                    }
                    println!("btd: {name} does not answer, starting it again");
                }
                Err(err) if err.raw_os_error() == Some(EBUSY) => return Err(err),
                Err(_) => println!("btd: {name} is off, switching it on"),
            }
        }
        self.state("starting", 0);
        let result = (|| -> io::Result<(String, Hci, u16)> {
            let name = transport::choose().ok_or_else(|| error("no Bluetooth adapter (is bcm-hcid running?)".into()))?;
            self.adapter = Some(name.clone());
            transport::command(&name, "power on")?;
            let mut hci = Hci::adapter(&name, |_| {})?;
            let (build, _) = chip::version(&mut hci)?;
            Ok((name, hci, build))
        })();
        match result {
            Ok((name, hci, build)) => {
                self.on = true;
                self.state("on", build);
                self.note(&name);
                Ok(hci)
            }
            Err(err) => {
                self.state("failed", 0);
                // Off and on again at the next request, not at KEEP_ON.
                self.on = false;
                if err.raw_os_error() != Some(EBUSY) && err.kind() != io::ErrorKind::ResourceBusy {
                    self.power_off();
                }
                Err(err)
            }
        }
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

impl Owner for Chip {
    fn request(&self) -> Option<Request> {
        let request = self.next.take().or_else(|| self.queue.try_recv().ok())?;
        *self.working.borrow_mut() = Some(request.clone());
        Some(request)
    }
    fn say(&self, line: String) {
        if line == "choose" {
            self.shared.lock().unwrap().choosing = true;
        }
        if line == "ready" {
            self.shared.lock().unwrap().driving = true;
        }
        self.say(vec![line], false);
    }
    fn choice(&self) -> Option<usize> {
        self.shared.lock().unwrap().choice.take()
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn done(&self, result: std::result::Result<(), String>) {
        self.working.take();
        self.again.set(false);
        match result {
            Ok(()) => self.reply(vec!["done".into()]),
            Err(err) => self.refuse(&err),
        }
    }
    fn load(&self) -> io::Result<Vec<Device>> {
        store::load(&store::default_path())
    }
    fn save(&self, devices: &[Device]) -> io::Result<()> {
        store::save(&store::default_path(), devices)
    }
    fn log(&self, line: String) {
        println!("btd: {line}");
    }
    fn connected(&self, count: usize) {
        let mut shared = self.shared.lock().unwrap();
        if shared.connected != count {
            shared.connected = count;
            shared.changed(&self.socket);
        }
    }
    fn devices(&self, lines: Vec<String>, audio: Option<usize>) {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let mut shared = self.shared.lock().unwrap();
        if shared.devices != text || shared.audio != audio {
            (shared.devices, shared.audio) = (text, audio);
            shared.changed(&self.socket);
        }
    }
    fn held(&self) -> BTreeSet<[u8; 6]> {
        self.held.borrow().clone()
    }
    fn hold(&self, address: [u8; 6], held: bool) {
        let mut set = self.held.borrow_mut();
        if held { set.insert(address) } else { set.remove(&address) };
    }
    fn command(&self) -> Option<Request> {
        self.shared.lock().unwrap().commands.pop_front()
    }
}

fn forget(number: usize) -> io::Result<Vec<String>> {
    let path = store::default_path();
    store::save(&path, &store::without(&store::load(&path)?, number).map_err(error)?)?;
    Ok(Vec::new())
}

enum Handle {
    Dir,
    /// A snapshot of `status` or `devices`, taken at open.
    Text(&'static str, Vec<u8>),
    Events,
    Control,
}

struct BtScheme {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
    requests: Sender<Request>,
    bell: Arc<Bell>,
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
        if !matches!(self.handle(dirfd)?, Handle::Dir) {
            return Err(Error::new(ENOTDIR));
        }
        let stat_only = flags & O_STAT != 0;
        let id = match path.trim_matches('/') {
            "" => self.insert(Handle::Dir),
            "status" | "devices" | "events" if !stat_only && flags & O_ACCMODE != O_RDONLY => return Err(Error::new(EACCES)),
            "status" => {
                let text = self.shared.lock().unwrap().status();
                self.insert(Handle::Text("/scheme/bt/status", text.into_bytes()))
            }
            "devices" => {
                let text = self.shared.lock().unwrap().devices.clone();
                self.insert(Handle::Text("/scheme/bt/devices", text.into_bytes()))
            }
            "events" => {
                let id = self.insert(Handle::Events);
                // The first read gives the count at once.
                self.shared.lock().unwrap().watchers.insert(id, (u64::MAX, false));
                id
            }
            // A look at the file must not take the session.
            "control" if stat_only => self.insert(Handle::Text("/scheme/bt/control", Vec::new())),
            "control" if !allowed(ctx) => return Err(Error::new(EACCES)),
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
                (shared.driving, shared.commands) = (false, VecDeque::new());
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
            Handle::Text(_, text) => {
                let start = usize::try_from(offset).unwrap_or(usize::MAX).min(text.len());
                let len = buf.len().min(text.len() - start);
                buf[..len].copy_from_slice(&text[start..start + len]);
                Ok(len)
            }
            // Never waits either: a read gives the count once per change.
            Handle::Events => {
                let mut shared = self.shared.lock().unwrap();
                let changes = shared.changes;
                let watcher = shared.watchers.get_mut(&id).ok_or(Error::new(EBADF))?;
                if watcher.0 == changes {
                    return Err(Error::new(EAGAIN));
                }
                let text = format!("{changes}\n");
                if buf.len() < text.len() {
                    return Err(Error::new(EINVAL));
                }
                watcher.0 = changes;
                buf[..text.len()].copy_from_slice(text.as_bytes());
                Ok(text.len())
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
            self.bell.ring();
            return Ok(buf.len());
        }
        if request.for_train() {
            // A few are enough: the hub takes them faster than one types.
            if !shared.driving || shared.commands.len() >= 8 {
                return Err(Error::new(if shared.driving { EBUSY } else { EINVAL }));
            }
            shared.commands.push_back(request);
            self.bell.ring();
            return Ok(buf.len());
        }
        if shared.busy {
            return Err(Error::new(EBUSY));
        }
        self.requests.send(request).map_err(|_| Error::new(EIO))?;
        shared.busy = true;
        self.bell.ring();
        Ok(buf.len())
    }

    fn fevent(&mut self, id: usize, flags: EventFlags, _ctx: &CallerCtx) -> Result<EventFlags> {
        if matches!(self.handle(id)?, Handle::Events) {
            let mut shared = self.shared.lock().unwrap();
            let changes = shared.changes;
            let watcher = shared.watchers.get_mut(&id).ok_or(Error::new(EBADF))?;
            watcher.1 = flags.contains(EventFlags::EVENT_READ);
            return Ok(if watcher.1 && watcher.0 != changes { EventFlags::EVENT_READ } else { EventFlags::empty() });
        }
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
            Handle::Dir => (MODE_DIR | 0o755, 0),
            Handle::Text(path, _) if path.ends_with("control") => (MODE_FILE | 0o660, 0),
            Handle::Text(_, text) => (MODE_FILE | 0o444, text.len() as u64),
            Handle::Events => (MODE_FILE | 0o444, 0),
            Handle::Control => (MODE_FILE | 0o660, 0),
        };
        Ok(())
    }

    fn fsize(&mut self, id: usize, _ctx: &CallerCtx) -> Result<u64> {
        Ok(if let Handle::Text(_, text) = self.handle(id)? { text.len() as u64 } else { 0 })
    }

    fn fpath(&mut self, id: usize, buf: &mut [u8], _ctx: &CallerCtx) -> Result<usize> {
        let path: &[u8] = match self.handle(id)? {
            Handle::Dir => b"/scheme/bt",
            Handle::Text(path, _) => path.as_bytes(),
            Handle::Events => b"/scheme/bt/events",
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
        shared.watchers.remove(&id);
        if shared.session == Some(id) {
            shared.session = None;
            shared.listening = false;
            shared.answer.clear();
            self.cancel.store(true, Ordering::Relaxed);
            self.bell.ring();
        }
    }
}

fn serve(audio: Arc<BtAudio>) -> io::Result<()> {
    let socket = Arc::new(Socket::create()?);
    let shared = Arc::new(Mutex::new(Shared {
        chip: "off",
        build: 0,
        adapter: String::new(),
        speed: String::new(),
        starts: 0,
        connected: 0,
        busy: false,
        session: None,
        listening: false,
        answer: VecDeque::new(),
        choosing: false,
        choice: None,
        devices: String::new(),
        audio: None,
        changes: 0,
        watchers: BTreeMap::new(),
        driving: false,
        commands: VecDeque::new(),
    }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (requests, queue) = mpsc::channel();
    let bell = Bell::new()?;
    let chip = Chip {
        shared: shared.clone(),
        cancel: cancel.clone(),
        socket: socket.clone(),
        bell: bell.clone(),
        queue,
        next: RefCell::default(),
        working: RefCell::default(),
        again: Cell::new(false),
        on: false,
        adapter: None,
        audio,
        held: RefCell::default(),
    };
    thread::spawn(move || chip.run());
    let mut scheme = BtScheme { shared, cancel, requests, bell, handles: BTreeMap::new(), next_id: 1 };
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let audio_only = args.iter().any(|a| a == "--audio-only");
    let fake = args.iter().position(|a| a == "--fake-sink").map(|i| args.get(i + 1).cloned());
    let audio = BtAudio::new();
    if let Some(path) = fake {
        let Some(path) = path else {
            eprintln!("usage: btd [--audio-only] [--fake-sink file]");
            process::exit(2);
        };
        let started = FileSink::create(std::path::Path::new(&path)).map_err(|err| err.to_string()).and_then(|sink| {
            let config = sbc::Config::a2dp(sbc::SampleRate::Hz44100);
            let stream = Stream { config, payload_max: FAKE_PAYLOAD_MAX, sink: Box::new(sink) };
            audio.start(stream).map_err(|err| format!("{err:?}"))
        });
        match started {
            Ok(()) => println!("btd: btaudio: fake sink {path}"),
            Err(err) => {
                eprintln!("btd: btaudio: fake sink {path}: {err}");
                process::exit(1);
            }
        }
    }
    if audio_only {
        if let Err(err) = btaudio_scheme::serve(audio) {
            eprintln!("btd: btaudio: {err}");
            process::exit(1);
        }
        return;
    }
    let scheme_audio = audio.clone();
    thread::spawn(move || {
        if let Err(err) = btaudio_scheme::serve(scheme_audio) {
            eprintln!("btd: btaudio: {err}");
        }
    });
    if let Err(err) = serve(audio) {
        eprintln!("btd: {err}");
        process::exit(1);
    }
}
