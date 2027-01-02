//! The scheme `hci<n>` of a transport driver ([`crate::transport`]): the
//! same for every transport, which only starts, stops and describes its
//! adapter ([`Transport`]). Redox only.
//!
//! - `data`: one program at a time (`EBUSY` for the next). A read gives one
//!   H4 packet (the rest of it on the next read if the buffer is short), or
//!   `EAGAIN`; a read event comes when a packet arrives. A write is sent as
//!   it is. Opening it asks the adapter its version first (Read Local
//!   Version) and starts it again if it does not answer or the transport
//!   finds it reset. After a new start, reads and writes of a `data` opened
//!   before give `EIO`, so the program opens it again.
//! - `ctl`: the `key value` lines; takes the commands.
//! - `log`: the lines of the last start.

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use redox_scheme::scheme::{register_scheme_inner, SchemeState, SchemeSync};
use redox_scheme::{CallerCtx, OpenResult, RequestKind, Response, SignalBehavior, Socket};
use syscall::dirent::{DirEntry, DirentBuf, DirentKind};
use syscall::error::*;
use syscall::flag::{MODE_DIR, MODE_FILE, O_STAT};
use syscall::schemev2::NewFdFlags;
use syscall::{EventFlags, Stat};

use crate::hci::{take_packet, EVENT_COMMAND_COMPLETE, PACKET_COMMAND, PACKET_EVENT, READ_LOCAL_VERSION};
use crate::transport::{adapter_name, format_ctl, parse_command, Command, MAX_ADAPTERS};

const FILES: &[&str] = &["ctl", "data", "log"];
/// How long the version check waits for its answer.
const CHECK: Duration = Duration::from_secs(1);

/// One kind of adapter.
pub trait Transport: Send {
    /// The `transport` line of `ctl`.
    fn kind(&self) -> &'static str;
    /// Starts the adapter, at `speed` if given and the transport has one;
    /// the open port (non-blocking), its H4 stream both ways. `log` gets the
    /// steps.
    fn start(&mut self, speed: Option<u32>, log: &mut Vec<String>) -> io::Result<File>;
    /// Stops it; the port is closed already.
    fn stop(&mut self);
    /// Whether the adapter lost its power since it was started, seen
    /// without talking to it. Such an adapter is started again before a
    /// program gets `data`, and nothing is sent to it first.
    fn lost(&mut self) -> bool {
        false
    }
    /// Whether the adapter that answered Read Local Version with `ret`
    /// (status first) still runs as started.
    fn healthy(&self, _ret: &[u8]) -> bool {
        true
    }
    /// What `ctl` shows after `transport`, `ready` and `starts`: at least
    /// `speed`.
    fn fields(&self) -> Vec<(&'static str, String)>;
}

#[derive(Default)]
struct Shared {
    port: Option<Arc<File>>,
    /// Counts the starts; a `data` handle belongs to one.
    run: u64,
    packets: VecDeque<Vec<u8>>,
    pending: Vec<u8>,
    /// The open `data` and whether it wants read events.
    data: Option<usize>,
    listening: bool,
}

enum Handle {
    Dir,
    Text(Vec<u8>),
    Ctl,
    Data { run: u64 },
}

struct Scheme<T: Transport> {
    name: String,
    /// The handle the scheme was registered with; it stays.
    root: usize,
    transport: T,
    shared: Arc<Mutex<Shared>>,
    handles: BTreeMap<usize, Handle>,
    next_id: usize,
    starts: u32,
    error: String,
    log: Vec<String>,
}

impl<T: Transport> Scheme<T> {
    fn insert(&mut self, handle: Handle) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.handles.insert(id, handle);
        id
    }

    fn ready(&self) -> bool {
        self.shared.lock().unwrap().port.is_some()
    }

    fn ctl_text(&self) -> String {
        let mut fields = vec![
            ("transport", self.transport.kind().to_string()),
            ("ready", if self.ready() { "yes" } else { "no" }.to_string()),
            ("starts", self.starts.to_string()),
        ];
        fields.extend(self.transport.fields());
        if !self.error.is_empty() {
            fields.push(("error", self.error.clone()));
        }
        format_ctl(&fields)
    }

    /// Closes the port and waits until the reader has let go of it.
    fn close_port(&mut self) {
        let port = {
            let mut shared = self.shared.lock().unwrap();
            shared.run += 1;
            shared.packets.clear();
            shared.pending.clear();
            shared.port.take()
        };
        if let Some(port) = port {
            let until = Instant::now() + Duration::from_secs(1);
            while Arc::strong_count(&port) > 1 && Instant::now() < until {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn start(&mut self, speed: Option<u32>) -> io::Result<()> {
        self.close_port();
        self.starts += 1;
        self.log.clear();
        match self.transport.start(speed, &mut self.log) {
            Ok(port) => {
                self.error.clear();
                let mut shared = self.shared.lock().unwrap();
                shared.run += 1;
                shared.port = Some(Arc::new(port));
                Ok(())
            }
            Err(err) => {
                self.error = err.to_string();
                self.log.push(format!("start failed: {err}"));
                println!("{}: {}: start failed: {err}", self.transport.kind(), self.name);
                Err(err)
            }
        }
    }

    fn stop(&mut self) {
        self.close_port();
        self.transport.stop();
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::PowerOn if self.ready() => Ok(()),
            Command::PowerOn => self.start(None),
            Command::PowerOff => {
                self.stop();
                Ok(())
            }
            Command::Reset(speed) => {
                self.stop();
                self.start(speed)
            }
        }
    }

    /// Read Local Version through the port; the return parameters.
    fn version(&mut self) -> Option<Vec<u8>> {
        let port = {
            let mut shared = self.shared.lock().unwrap();
            shared.packets.clear();
            shared.pending.clear();
            shared.port.clone()?
        };
        let op = READ_LOCAL_VERSION.to_le_bytes();
        (&*port).write_all(&[PACKET_COMMAND, op[0], op[1], 0]).ok()?;
        drop(port);
        let until = Instant::now() + CHECK;
        while Instant::now() < until {
            let mut shared = self.shared.lock().unwrap();
            while let Some(p) = shared.packets.pop_front() {
                if p.len() >= 6 && p[0] == PACKET_EVENT && p[1] == EVENT_COMMAND_COMPLETE && p[4..6] == op {
                    return Some(p[6..].to_vec());
                }
            }
            drop(shared);
            thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// The adapter as it should be before a program gets `data`.
    fn check(&mut self) -> Result<()> {
        if !self.ready() {
            return Err(Error::new(ENODEV));
        }
        let why = if self.transport.lost() {
            Some("lost its power".to_string())
        } else {
            match self.version() {
                None => Some("no answer to Read Local Version".to_string()),
                Some(ret) if ret.first() != Some(&0) || !self.transport.healthy(&ret) => {
                    Some(format!("Read Local Version gave {}", ret.iter().map(|b| format!("{b:02x}")).collect::<String>()))
                }
                Some(_) => None,
            }
        };
        if let Some(why) = why {
            // Why, for the log: the start after it may fail too (#1329).
            self.log.push(format!("check: {why}"));
            println!("{}: {}: the adapter was reset or does not answer ({why}), starting it again", self.transport.kind(), self.name);
            self.stop();
            self.start(None).map_err(|_| Error::new(EIO))?;
        }
        Ok(())
    }
}

impl<T: Transport> SchemeSync for Scheme<T> {
    fn scheme_root(&mut self) -> Result<usize> {
        Ok(self.insert(Handle::Dir))
    }

    fn openat(&mut self, dirfd: usize, path: &str, flags: usize, _fcntl_flags: u32, ctx: &CallerCtx) -> Result<OpenResult> {
        if ctx.uid != 0 {
            return Err(Error::new(EACCES));
        }
        if !matches!(self.handles.get(&dirfd), Some(Handle::Dir)) {
            return Err(Error::new(ENOTDIR));
        }
        let stat_only = flags & O_STAT != 0;
        let handle = match path.trim_matches('/') {
            "" => Handle::Dir,
            "ctl" => Handle::Ctl,
            "log" => Handle::Text(self.log.iter().map(|l| format!("{l}\n")).collect::<String>().into_bytes()),
            "data" if stat_only => Handle::Text(Vec::new()),
            "data" => {
                if self.shared.lock().unwrap().data.is_some() {
                    return Err(Error::new(EBUSY));
                }
                self.check()?;
                let run = self.shared.lock().unwrap().run;
                Handle::Data { run }
            }
            _ => return Err(Error::new(ENOENT)),
        };
        let is_data = matches!(handle, Handle::Data { .. });
        let id = self.insert(handle);
        if is_data {
            let mut shared = self.shared.lock().unwrap();
            (shared.data, shared.listening) = (Some(id), false);
        }
        Ok(OpenResult::ThisScheme { number: id, flags: NewFdFlags::POSITIONED })
    }

    fn read(&mut self, id: usize, buf: &mut [u8], offset: u64, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        let text = match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Dir => return Err(Error::new(EISDIR)),
            Handle::Text(text) => text.clone(),
            Handle::Ctl => self.ctl_text().into_bytes(),
            &Handle::Data { run } => {
                let mut shared = self.shared.lock().unwrap();
                if shared.run != run || shared.port.is_none() {
                    return Err(Error::new(EIO));
                }
                let Some(packet) = shared.packets.front_mut() else {
                    return Err(Error::new(EAGAIN));
                };
                let len = buf.len().min(packet.len());
                buf[..len].copy_from_slice(&packet[..len]);
                if len == packet.len() {
                    shared.packets.pop_front();
                } else {
                    packet.drain(..len);
                }
                return Ok(len);
            }
        };
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(text.len());
        let len = buf.len().min(text.len() - start);
        buf[..len].copy_from_slice(&text[start..start + len]);
        Ok(len)
    }

    fn write(&mut self, id: usize, buf: &[u8], _offset: u64, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Ctl => {
                let command = std::str::from_utf8(buf).ok().and_then(parse_command).ok_or(Error::new(EINVAL))?;
                self.command(command).map_err(|_| Error::new(EIO))?;
                Ok(buf.len())
            }
            &Handle::Data { run } => {
                let port = {
                    let shared = self.shared.lock().unwrap();
                    if shared.run != run {
                        return Err(Error::new(EIO));
                    }
                    shared.port.clone().ok_or(Error::new(EIO))?
                };
                (&*port).write_all(buf).map_err(|_| Error::new(EIO))?;
                Ok(buf.len())
            }
            _ => Err(Error::new(EBADF)),
        }
    }

    fn fevent(&mut self, id: usize, flags: EventFlags, _ctx: &CallerCtx) -> Result<EventFlags> {
        if !matches!(self.handles.get(&id), Some(Handle::Data { .. })) {
            return Ok(EventFlags::empty());
        }
        let mut shared = self.shared.lock().unwrap();
        shared.listening = flags.contains(EventFlags::EVENT_READ);
        Ok(if shared.listening && !shared.packets.is_empty() { EventFlags::EVENT_READ } else { EventFlags::empty() })
    }

    // Shells truncate a file before writing to it.
    fn ftruncate(&mut self, id: usize, _len: u64, _ctx: &CallerCtx) -> Result<()> {
        match self.handles.get(&id) {
            Some(Handle::Ctl) => Ok(()),
            _ => Err(Error::new(EROFS)),
        }
    }

    fn fstat(&mut self, id: usize, stat: &mut Stat, _ctx: &CallerCtx) -> Result<()> {
        (stat.st_mode, stat.st_size) = match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Dir => (MODE_DIR | 0o700, 0),
            Handle::Text(text) => (MODE_FILE | 0o400, text.len() as u64),
            Handle::Ctl | Handle::Data { .. } => (MODE_FILE | 0o600, 0),
        };
        Ok(())
    }

    fn fsize(&mut self, id: usize, _ctx: &CallerCtx) -> Result<u64> {
        Ok(if let Some(Handle::Text(text)) = self.handles.get(&id) { text.len() as u64 } else { 0 })
    }

    fn fpath(&mut self, id: usize, buf: &mut [u8], _ctx: &CallerCtx) -> Result<usize> {
        let file = match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Dir => "",
            Handle::Text(_) => "/log",
            Handle::Ctl => "/ctl",
            Handle::Data { .. } => "/data",
        };
        let path = format!("/scheme/{}{file}", self.name);
        let len = buf.len().min(path.len());
        buf[..len].copy_from_slice(&path.as_bytes()[..len]);
        Ok(len)
    }

    fn getdents<'buf>(&mut self, id: usize, mut buf: DirentBuf<&'buf mut [u8]>, opaque_offset: u64) -> Result<DirentBuf<&'buf mut [u8]>> {
        if !matches!(self.handles.get(&id), Some(Handle::Dir)) {
            return Err(Error::new(ENOTDIR));
        }
        let skip = usize::try_from(opaque_offset).unwrap_or(usize::MAX);
        for (i, name) in FILES.iter().enumerate().skip(skip) {
            buf.entry(DirEntry { inode: i as u64, name, kind: DirentKind::Regular, next_opaque_id: i as u64 + 1 })?;
        }
        Ok(buf)
    }

    fn on_close(&mut self, id: usize) {
        // A registration that failed (the name was taken) closes its handle
        // to the root too.
        if id == self.root {
            return;
        }
        if let Some(Handle::Data { .. }) = self.handles.remove(&id) {
            let mut shared = self.shared.lock().unwrap();
            if shared.data == Some(id) {
                (shared.data, shared.listening) = (None, false);
                shared.packets.clear();
            }
        }
    }
}

/// Moves what the port gives into whole packets, and tells the reader of
/// `data` when the first one comes.
fn receive(shared: Arc<Mutex<Shared>>, socket: Arc<Socket>) {
    let mut buf = [0u8; 2048];
    let mut last_run = u64::MAX;
    loop {
        let (port, run) = {
            let shared = shared.lock().unwrap();
            (shared.port.clone(), shared.run)
        };
        let Some(port) = port else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        // A new port is read at once: what came before the first poll
        // brings no event. Later only after an event, so an idle adapter
        // costs no reads (the driver counts them).
        if run != last_run {
            last_run = run;
        } else {
            let mut fd = libc::pollfd { fd: port.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: `fd` is one pollfd that lives through the call.
            if unsafe { libc::poll(&mut fd, 1, 100) } <= 0 {
                continue;
            }
        }
        let len = match (&*port).read(&mut buf) {
            Ok(0) => {
                drop(port);
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            Ok(len) => len,
            Err(err) if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => {
                drop(port);
                thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        drop(port);
        // Read again before waiting: the event came for the first byte only.
        last_run = u64::MAX;
        let mut shared = shared.lock().unwrap();
        if shared.run != run {
            continue;
        }
        shared.pending.extend_from_slice(&buf[..len]);
        let was_empty = shared.packets.is_empty();
        while let Some(packet) = take_packet(&mut shared.pending) {
            shared.packets.push_back(packet);
        }
        if was_empty && !shared.packets.is_empty() && shared.listening {
            if let Some(id) = shared.data {
                let event = Response::post_fevent(id, EventFlags::EVENT_READ.bits());
                if let Err(err) = socket.write_response(event, SignalBehavior::Restart) {
                    eprintln!("hci: cannot post a read event: {err}");
                }
            }
        }
    }
}

/// Registers the first free `hci<n>` and serves it; `start` says whether
/// the adapter is started at once.
pub fn serve(transport: impl Transport, start: bool) -> io::Result<()> {
    let socket = Arc::new(Socket::create()?);
    let shared = Arc::new(Mutex::new(Shared::default()));
    let mut scheme = Scheme { name: String::new(), root: 0, transport, shared, handles: BTreeMap::new(), next_id: 1, starts: 0, error: String::new(), log: Vec::new() };
    let root = scheme.insert(Handle::Dir);
    scheme.root = root;
    scheme.name = (0..MAX_ADAPTERS)
        .map(adapter_name)
        .find(|name| register_scheme_inner(&socket, name, root).is_ok())
        .ok_or_else(|| io::Error::new(ErrorKind::AlreadyExists, "no free hci<n>"))?;
    println!("{}: serving /scheme/{}", scheme.transport.kind(), scheme.name);
    {
        let (shared, socket) = (scheme.shared.clone(), socket.clone());
        thread::spawn(move || receive(shared, socket));
    }
    if start {
        scheme.start(None).ok();
    }
    let mut state = SchemeState::new();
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
