//! `/scheme/btaudio`, served by btd from its own thread (redox-rpi #1497
//! step 8). [`bt::btaudio`] does the work; this file only maps it to the
//! scheme.
//!
//! | Path | Use |
//! |---|---|
//! | `/scheme/btaudio` | PCM as for `/scheme/audiohw`: 16-bit little endian, stereo, 44.1 kHz; writes wait for room, with O_NONBLOCK they answer EWOULDBLOCK. Opening fails with ENODEV while no stream runs; a write after the stream ended fails with EPIPE. Root only. |
//! | `/scheme/btaudio/status` | the stream and its counters, as text |

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use bt::btaudio::BtAudio;
use bt::btaudio::WriteError;
use redox_scheme::scheme::{register_sync_scheme, SchemeState, SchemeSync};
use redox_scheme::{CallerCtx, OpenResult, RequestKind, SignalBehavior, Socket};
use syscall::error::*;
use syscall::flag::{MODE_DIR, MODE_FILE, O_ACCMODE, O_NONBLOCK, O_RDONLY, O_STAT};
use syscall::schemev2::NewFdFlags;
use syscall::{EventFlags, Stat};

enum Handle {
    Root,
    Pcm,
    Status(Vec<u8>),
}

struct BtAudioScheme {
    audio: Arc<BtAudio>,
    handles: BTreeMap<usize, Handle>,
    next_id: usize,
}

impl BtAudioScheme {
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

impl SchemeSync for BtAudioScheme {
    fn scheme_root(&mut self) -> Result<usize> {
        Ok(self.insert(Handle::Root))
    }

    fn openat(&mut self, dirfd: usize, path: &str, flags: usize, _fcntl_flags: u32, ctx: &CallerCtx) -> Result<OpenResult> {
        if !matches!(self.handle(dirfd)?, Handle::Root) {
            return Err(Error::new(ENOTDIR));
        }
        let stat_only = flags & O_STAT != 0;
        let id = match path.trim_matches('/') {
            "" if stat_only => self.insert(Handle::Root),
            "" if ctx.uid != 0 => return Err(Error::new(EACCES)),
            "" if !self.audio.streaming() => return Err(Error::new(ENODEV)),
            "" => self.insert(Handle::Pcm),
            "status" if stat_only || flags & O_ACCMODE == O_RDONLY => {
                let text = self.audio.status();
                self.insert(Handle::Status(text.into_bytes()))
            }
            "status" => return Err(Error::new(EACCES)),
            _ => return Err(Error::new(ENOENT)),
        };
        Ok(OpenResult::ThisScheme { number: id, flags: NewFdFlags::POSITIONED })
    }

    fn read(&mut self, id: usize, buf: &mut [u8], offset: u64, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        match self.handle(id)? {
            Handle::Status(text) => {
                let start = usize::try_from(offset).unwrap_or(usize::MAX).min(text.len());
                let len = buf.len().min(text.len() - start);
                buf[..len].copy_from_slice(&text[start..start + len]);
                Ok(len)
            }
            Handle::Root => Err(Error::new(EISDIR)),
            Handle::Pcm => Err(Error::new(EBADF)),
        }
    }

    // Waits for room in the ring (at most about one chunk, 12 ms) as a
    // sound card would; only audiod writes here.
    fn write(&mut self, id: usize, buf: &[u8], _offset: u64, fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        if !matches!(self.handle(id)?, Handle::Pcm) {
            return Err(Error::new(EBADF));
        }
        let wait = fcntl_flags as usize & O_NONBLOCK == 0;
        self.audio.write(buf, wait).map_err(|err| {
            Error::new(match err {
                WriteError::NoStream => EPIPE,
                WriteError::Invalid => EINVAL,
                WriteError::WouldBlock => EWOULDBLOCK,
            })
        })
    }

    fn fevent(&mut self, id: usize, flags: EventFlags, _ctx: &CallerCtx) -> Result<EventFlags> {
        if !matches!(self.handle(id)?, Handle::Pcm) {
            return Ok(EventFlags::empty());
        }
        Ok(if flags.contains(EventFlags::EVENT_WRITE) && self.audio.writable() {
            EventFlags::EVENT_WRITE
        } else {
            EventFlags::empty()
        })
    }

    fn fstat(&mut self, id: usize, stat: &mut Stat, _ctx: &CallerCtx) -> Result<()> {
        (stat.st_mode, stat.st_size) = match self.handle(id)? {
            Handle::Root => (MODE_DIR | 0o755, 0),
            Handle::Pcm => (MODE_FILE | 0o200, 0),
            Handle::Status(text) => (MODE_FILE | 0o444, text.len() as u64),
        };
        Ok(())
    }

    fn fsize(&mut self, id: usize, _ctx: &CallerCtx) -> Result<u64> {
        Ok(if let Handle::Status(text) = self.handle(id)? { text.len() as u64 } else { 0 })
    }

    fn fpath(&mut self, id: usize, buf: &mut [u8], _ctx: &CallerCtx) -> Result<usize> {
        let path: &[u8] = match self.handle(id)? {
            Handle::Root | Handle::Pcm => b"/scheme/btaudio",
            Handle::Status(_) => b"/scheme/btaudio/status",
        };
        let len = buf.len().min(path.len());
        buf[..len].copy_from_slice(&path[..len]);
        Ok(len)
    }

    fn on_close(&mut self, id: usize) {
        self.handles.remove(&id);
    }
}

/// Serves `/scheme/btaudio` until the socket closes; the pacing thread runs
/// beside it.
pub fn serve(audio: Arc<BtAudio>) -> io::Result<()> {
    let socket = Socket::create()?;
    {
        let audio = audio.clone();
        std::thread::spawn(move || audio.run());
    }
    let mut scheme = BtAudioScheme { audio, handles: BTreeMap::new(), next_id: 1 };
    let mut state = SchemeState::new();
    register_sync_scheme(&socket, "btaudio", &mut scheme).map_err(io::Error::from)?;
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
