//! The scheme for an exFAT partition, read only (#1422). Paths, inode
//! numbers and errors work as for FAT (see main.rs); everything that would
//! write gets EROFS.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::Ordering;

use redox_scheme::scheme::{register_sync_scheme, SchemeState, SchemeSync};
use redox_scheme::{CallerCtx, OpenResult, RequestKind, Response, SignalBehavior, Socket};
use syscall::data::{Stat, StatVfs, TimeSpec};
use syscall::dirent::{DirEntry, DirentBuf, DirentKind};
use syscall::error::{Error, Result, EBADF, EEXIST, EINTR, EINVAL, EISDIR, ENOTDIR, EROFS};
use syscall::flag::{MODE_DIR, MODE_FILE, O_ACCMODE, O_CREAT, O_DIRECTORY, O_RDONLY, O_STAT, O_TRUNC};
use syscall::schemev2::NewFdFlags;

use crate::exfat::{Cursor, ExFat, Node};
use crate::{inode, io_err, join, Disk, SCHEME_NAME, UNMOUNT};

enum Handle {
    Dir(String),
    File { path: String, node: Node, cursor: Cursor },
}

pub struct ExScheme {
    fs: ExFat<Disk>,
    name: String,
    handles: BTreeMap<usize, Handle>,
    next_id: usize,
}

impl ExScheme {
    fn path(&self, id: usize) -> Result<&str> {
        match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Dir(path) | Handle::File { path, .. } => Ok(path),
        }
    }

    fn insert(&mut self, handle: Handle) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.handles.insert(id, handle);
        id
    }
}

impl SchemeSync for ExScheme {
    fn scheme_root(&mut self) -> Result<usize> {
        Ok(self.insert(Handle::Dir(String::new())))
    }

    fn openat(
        &mut self,
        dirfd: usize,
        path: &str,
        flags: usize,
        _fcntl_flags: u32,
        _ctx: &CallerCtx,
    ) -> Result<OpenResult> {
        let path = join(self.path(dirfd)?, path);
        let node = match self.fs.lookup(&path) {
            Ok(node) => node,
            Err(err) if err.kind() == io::ErrorKind::NotFound && flags & O_CREAT != 0 => {
                return Err(Error::new(EROFS))
            }
            Err(err) => return Err(io_err(err)),
        };
        if flags & O_CREAT != 0 && flags & syscall::flag::O_EXCL != 0 {
            return Err(Error::new(EEXIST));
        }
        let handle = if node.is_dir {
            if flags & O_ACCMODE != O_RDONLY && flags & O_STAT == 0 {
                return Err(Error::new(EISDIR));
            }
            Handle::Dir(path)
        } else {
            if flags & O_DIRECTORY != 0 && flags & O_STAT == 0 {
                return Err(Error::new(ENOTDIR));
            }
            if (flags & O_ACCMODE != O_RDONLY || flags & O_TRUNC != 0) && flags & O_STAT == 0 {
                return Err(Error::new(EROFS));
            }
            Handle::File { path, node, cursor: Cursor::default() }
        };
        Ok(OpenResult::ThisScheme { number: self.insert(handle), flags: NewFdFlags::POSITIONED })
    }

    fn unlinkat(&mut self, _dirfd: usize, _path: &str, _flags: usize, _ctx: &CallerCtx) -> Result<()> {
        Err(Error::new(EROFS))
    }

    fn read(
        &mut self,
        id: usize,
        buf: &mut [u8],
        offset: u64,
        _fcntl_flags: u32,
        _ctx: &CallerCtx,
    ) -> Result<usize> {
        match self.handles.get_mut(&id).ok_or(Error::new(EBADF))? {
            Handle::Dir(_) => Err(Error::new(EISDIR)),
            Handle::File { node, cursor, .. } => self.fs.read(node, offset, buf, cursor).map_err(io_err),
        }
    }

    fn write(&mut self, id: usize, _buf: &[u8], _offset: u64, _fcntl_flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        self.path(id)?;
        Err(Error::new(EROFS))
    }

    fn fsize(&mut self, id: usize, _ctx: &CallerCtx) -> Result<u64> {
        match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Dir(_) => Ok(0),
            Handle::File { node, .. } => Ok(node.size),
        }
    }

    fn ftruncate(&mut self, id: usize, _len: u64, _ctx: &CallerCtx) -> Result<()> {
        self.path(id)?;
        Err(Error::new(EROFS))
    }

    fn fstat(&mut self, id: usize, stat: &mut Stat, _ctx: &CallerCtx) -> Result<()> {
        let path = self.path(id)?.to_string();
        let (is_dir, size, mtime) = match self.handles.get(&id) {
            Some(Handle::File { node, .. }) => (false, node.size, node.mtime),
            _ => {
                let node = self.fs.lookup(&path).map_err(io_err)?;
                (true, 0, node.mtime)
            }
        };
        *stat = Stat {
            st_ino: inode(&path),
            // Read only: no write bit, and no execute bit, as on FAT.
            st_mode: if is_dir { MODE_DIR | 0o555 } else { MODE_FILE | 0o444 },
            st_nlink: 1,
            st_size: size,
            st_blksize: 512,
            st_blocks: size.div_ceil(512),
            st_mtime: mtime as u64,
            ..Default::default()
        };
        Ok(())
    }

    fn fchmod(&mut self, id: usize, _mode: u16, _ctx: &CallerCtx) -> Result<()> {
        self.path(id)?;
        Err(Error::new(EROFS))
    }

    fn futimens(&mut self, id: usize, _times: &[TimeSpec], _ctx: &CallerCtx) -> Result<()> {
        self.path(id)?;
        Err(Error::new(EROFS))
    }

    fn fpath(&mut self, id: usize, buf: &mut [u8], _ctx: &CallerCtx) -> Result<usize> {
        let full = format!("/scheme/{}/{}", self.name, self.path(id)?);
        let n = full.len().min(buf.len());
        buf[..n].copy_from_slice(&full.as_bytes()[..n]);
        Ok(n)
    }

    fn fsync(&mut self, id: usize, _ctx: &CallerCtx) -> Result<()> {
        self.path(id).map(|_| ())
    }

    /// Sizes in clusters, so `df` lists the stick and `sync()` (which looks
    /// for schemes that answer `fstatvfs`) finds it (#1453).
    fn fstatvfs(&mut self, id: usize, stat: &mut StatVfs, _ctx: &CallerCtx) -> Result<()> {
        self.path(id)?;
        let (cluster, total, free) = self.fs.stats().map_err(io_err)?;
        stat.f_bsize = cluster as u32;
        stat.f_blocks = total;
        stat.f_bfree = free;
        stat.f_bavail = free;
        Ok(())
    }

    fn getdents<'buf>(
        &mut self,
        id: usize,
        mut buf: DirentBuf<&'buf mut [u8]>,
        opaque_offset: u64,
    ) -> Result<DirentBuf<&'buf mut [u8]>> {
        let path = match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Dir(path) => path.clone(),
            Handle::File { .. } => return Err(Error::new(ENOTDIR)),
        };
        let nodes = self.fs.list(&path).map_err(io_err)?;
        for (idx, node) in nodes.iter().enumerate().skip(opaque_offset as usize) {
            let result = buf.entry(DirEntry {
                inode: inode(&join(&path, &node.name)),
                next_opaque_id: idx as u64 + 1,
                name: &node.name,
                kind: if node.is_dir { DirentKind::Directory } else { DirentKind::Regular },
            });
            if let Err(err) = result {
                // A full buffer ends the call; the caller asks again.
                if err.errno == EINVAL && idx > opaque_offset as usize {
                    break;
                }
                return Err(err);
            }
        }
        Ok(buf)
    }

    fn on_close(&mut self, id: usize) {
        self.handles.remove(&id);
    }
}

/// Serves the exFAT partition on `disk` as `name` until SIGTERM, the end
/// of the socket or a disk that goes away.
pub fn run(disk: Disk, disk_path: &str, name: &str, start: std::time::Instant) -> io::Result<()> {
    let block = disk.size;
    let fs = ExFat::open(disk)?;
    eprintln!("fatfsd: {disk_path} exFAT (read only), label {:?}, {block} byte blocks", fs.label);
    let mut scheme = ExScheme { fs, name: name.to_string(), handles: BTreeMap::new(), next_id: 1 };

    let socket = Socket::create()?;
    let mut state = SchemeState::new();
    register_sync_scheme(&socket, name, &mut scheme).map_err(io::Error::from)?;
    let _ = SCHEME_NAME.set(name.to_string());
    eprintln!("fatfsd: serving /scheme/{name} after {} ms", start.elapsed().as_millis());
    crate::catch_sigterm();

    loop {
        if UNMOUNT.load(Ordering::SeqCst) {
            // Nothing to write: the disk can go at once.
            eprintln!("fatfsd: unmounted /scheme/{name}, the disk can be removed");
            return Ok(());
        }
        let next = match socket.next_request(SignalBehavior::Interrupt) {
            Err(err) if err.errno == EINTR => continue,
            next => next?,
        };
        let req = match next {
            None => return Ok(()),
            Some(req) => match req.kind() {
                RequestKind::Call(req) => req,
                RequestKind::OnClose { id } => {
                    scheme.on_close(id);
                    state.on_close(id);
                    continue;
                }
                _ => continue,
            },
        };
        let response: Response = req.handle_sync(&mut scheme, &mut state);
        if !socket.write_response(response, SignalBehavior::Restart)? {
            return Ok(());
        }
    }
}
