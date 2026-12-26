//! fatfsd (redox-fatfs2): serves a FAT partition as a Redox scheme. It
//! replaces the unmaintained redox-fatfs.
//!
//!     fatfsd <disk> <scheme>
//!     fatfsd /scheme/disk.mmc/0p0 boot     # the Pi boot partition as /scheme/boot
//!
//! The FAT code is the `fatfs` crate; this file only binds it to the scheme
//! interface of `redox-scheme`, the way redoxfs does. Handles keep a path;
//! a file handle also keeps the crate's file open with its position, so
//! sequential reads and writes do not walk the cluster chain again. fatfsd
//! stays in the foreground, start it with `&`.
//!
//! An exFAT partition (sticks over 32 GB) is served read only, by
//! [`exfat`] and [`exfat_scheme`]; the crate has no exFAT.
//!
//! Writes collect in memory and reach the disk in runs of up to 64 KiB:
//! when 1 MiB is waiting, when a file is closed or synced, after a change
//! to a directory, and at the latest 2 s after the first unwritten change
//! (SIGALRM). A USB stick needs about as long for one small write as for
//! 64 KiB, so writing after every request made copies slow (#1426).
//!
//! SIGTERM unmounts: the FAT32 free-space info and the volume's dirty flag
//! are updated, the device writes out its cache, and fatfsd ends (status 0).
//! A disk that goes away ends it too (status 2, [`GONE`]). Either way it
//! removes its scheme name, so a stick plugged in again can use it.

mod dates;
mod exfat;
mod exfat_scheme;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::process;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use fatfs::{DateTime, Dir, FileSystem, FsOptions};
use redox_scheme::scheme::{register_sync_scheme, SchemeState, SchemeSync};
use redox_scheme::{CallerCtx, OpenResult, RequestKind, Response, SignalBehavior, Socket};
use syscall::dirent::{DirEntry, DirentBuf, DirentKind};
use syscall::error::{
    Error, Result, EBADF, EBUSY, EEXIST, EINTR, EINVAL, EIO, EISDIR, ENODEV, ENOENT, ENOTDIR,
    ENOTEMPTY, ENXIO, EXDEV,
};
use syscall::flag::{
    AT_REMOVEDIR, MODE_DIR, MODE_FILE, O_ACCMODE, O_APPEND, O_CREAT, O_DIRECTORY, O_EXCL, O_RDONLY, O_STAT,
    O_TRUNC,
};
use syscall::schemev2::NewFdFlags;
use syscall::data::{Stat, StatVfs, TimeSpec};

/// The disk device with byte access on top of whole-block reads and writes.
/// The block size is the device's `st_blksize` (512 on SD cards and most USB
/// sticks, 4096 on some).
///
/// For each new cluster of a file the crate reads and writes single entries
/// in both copies of the FAT, and a USB stick needs about as long for one
/// block as for many. So writes collect in `dirty` and go out as runs of
/// blocks with `flush`, which fatfsd calls before it answers a request.
/// fatfsd is the only one who writes, so `clean` stays valid.
struct Disk {
    file: File,
    pos: u64,
    size: usize,
    /// Blocks not on the disk yet, by number.
    dirty: BTreeMap<u64, Dirty>,
    /// Blocks read for a part of them (FAT, directories), at most [`CLEAN`].
    clean: BTreeMap<u64, Vec<u8>>,
    /// Bytes on the disk; 0 if it does not say.
    len: u64,
    /// Read ahead: where it starts, and the bytes. The crate reads a file
    /// cluster by cluster, and most clusters follow each other.
    ahead: (u64, Vec<u8>),
    /// Where the last read of whole blocks ended.
    read_end: u64,
    /// Writes to the disk, and reads of whole blocks.
    #[cfg(test)]
    reads: Rc<std::cell::Cell<usize>>,
    #[cfg(test)]
    writes: Rc<std::cell::Cell<usize>>,
}

struct Dirty {
    data: Vec<u8>,
    /// Written in parts, so probably needed again.
    part: bool,
}

const CLEAN: usize = 256;
/// `dirty` goes to the disk when it holds this many bytes.
const DIRTY_BYTES: usize = 1 << 20;
/// Longest single write, and what a file read in order is read ahead: the
/// driver of a USB stick does nothing else meanwhile.
const RUN_BYTES: usize = 64 << 10;

/// Exit status when the disk went away, for usbmountd.
const GONE: i32 = 2;

/// The scheme name, to remove it from the namespace at exit.
static SCHEME_NAME: OnceLock<String> = OnceLock::new();

/// Set by SIGTERM.
static UNMOUNT: AtomicBool = AtomicBool::new(false);

extern "C" fn on_sigterm(_: libc::c_int) {
    UNMOUNT.store(true, Ordering::SeqCst);
}

/// Set by SIGALRM: time to write what is waiting.
static WRITE_DUE: AtomicBool = AtomicBool::new(false);
/// An alarm is set and has not rung yet.
static ALARM_SET: AtomicBool = AtomicBool::new(false);

extern "C" fn on_alarm(_: libc::c_int) {
    WRITE_DUE.store(true, Ordering::SeqCst);
}

/// How long a change may wait in memory before it goes to the disk.
const WRITE_DELAY_S: u32 = 2;

/// Removes the scheme name from the namespace and exits. The name stays
/// there after the scheme's socket is closed until it is unlinked (unlinking
/// the path would ask the scheme itself).
fn leave(code: i32) -> ! {
    // The host tests have no namespace.
    #[cfg(target_os = "redox")]
    if let Some(name) = SCHEME_NAME.get() {
        let unlinked = libredox::call::getns()
            .map_err(|e| e.to_string())
            .and_then(|ns| syscall::unlinkat(ns, format!("/scheme/{name}"), 0).map_err(|e| e.to_string()));
        if let Err(err) = unlinked {
            eprintln!("fatfsd: /scheme/{name} stays: {err}");
        }
    }
    process::exit(code);
}

/// errno of a disk that went away, e.g. an unplugged USB stick.
fn is_gone(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(ENODEV) | Some(ENXIO))
}

impl Disk {
    fn open(path: &str) -> io::Result<Disk> {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let len = file.seek(SeekFrom::End(0)).unwrap_or(0);
        let size = match file.metadata()?.blksize() {
            n @ 512..=65536 if n.is_power_of_two() => n as usize,
            _ => 512,
        };
        Ok(Disk {
            file,
            pos: 0,
            size,
            dirty: BTreeMap::new(),
            clean: BTreeMap::new(),
            len,
            ahead: (0, Vec::new()),
            read_end: 0,
            #[cfg(test)]
            reads: Rc::default(),
            #[cfg(test)]
            writes: Rc::default(),
        })
    }

    /// Block `n` as it is now.
    fn block(&mut self, n: u64) -> io::Result<&[u8]> {
        if self.dirty.contains_key(&n) {
            return Ok(&self.dirty[&n].data);
        }
        if !self.clean.contains_key(&n) {
            // Parts of blocks (FAT entries, directory entries) are mostly
            // read in order, and each read is one request to the driver: a
            // count of the free clusters on a USB stick, block by block,
            // took 10 s (#1449). So the blocks that follow come along, up to
            // RUN_BYTES; dirty ones stay out, `dirty` has them.
            let size = self.size;
            let left = if self.len == 0 { u64::MAX } else { self.len / size as u64 - n.min(self.len / size as u64) };
            let count = ((RUN_BYTES / size).min(CLEAN / 2) as u64).min(left).max(1) as usize;
            let mut data = vec![0; count * size];
            let start = SeekFrom::Start(n * size as u64);
            #[cfg(test)]
            self.reads.set(self.reads.get() + 1);
            let run = self.file.seek(start).and_then(|_| self.file.read_exact(&mut data));
            let count = if run.is_ok() {
                count
            } else {
                // A bad block further on is no error of this read.
                data.truncate(size);
                Disk::check(self.file.seek(start).and_then(|_| self.file.read_exact(&mut data)))?;
                1
            };
            if self.clean.len() + count > CLEAN {
                self.clean.clear();
            }
            for (i, block) in data.chunks(size).take(count).enumerate() {
                let m = n + i as u64;
                if !self.dirty.contains_key(&m) {
                    self.clean.insert(m, block.to_vec());
                }
            }
        }
        Ok(&self.clean[&n])
    }

    /// Reads whole blocks at `pos`, at least one; returns how many bytes.
    fn read_whole(&mut self, pos: u64, buf: &mut [u8]) -> io::Result<usize> {
        let have = pos
            .checked_sub(self.ahead.0)
            .and_then(|skip| self.ahead.1.get(usize::try_from(skip).ok()?..))
            .map_or(0, |ahead| {
                let n = ahead.len().min(buf.len());
                buf[..n].copy_from_slice(&ahead[..n]);
                n
            });
        if have > 0 {
            self.read_end = pos + have as u64;
            return Ok(have);
        }
        #[cfg(test)]
        self.reads.set(self.reads.get() + 1);
        let left = self.len.saturating_sub(pos).min(RUN_BYTES as u64) as usize;
        self.ahead.1.clear();
        self.file.seek(SeekFrom::Start(pos)).or_else(|e| Disk::check(Err(e)).map(|()| 0))?;
        if pos == self.read_end && buf.len() < left {
            let mut ahead = std::mem::take(&mut self.ahead.1);
            ahead.resize(left / self.size * self.size, 0);
            if self.file.read_exact(&mut ahead).is_ok() {
                buf.copy_from_slice(&ahead[..buf.len()]);
                self.ahead = (pos, ahead);
                self.read_end = pos + buf.len() as u64;
                return Ok(buf.len());
            }
            // A bad block further on is no error of this read.
            self.file.seek(SeekFrom::Start(pos)).or_else(|e| Disk::check(Err(e)).map(|()| 0))?;
        }
        Disk::check(self.file.read_exact(buf))?;
        self.read_end = pos + buf.len() as u64;
        Ok(buf.len())
    }

    /// Writes the dirty blocks, neighbours together. After an error they are
    /// dropped: the request that wrote them fails.
    fn write_back(&mut self) -> io::Result<()> {
        let mut dirty = std::mem::take(&mut self.dirty).into_iter().peekable();
        while let Some((first, block)) = dirty.next() {
            let mut run = Vec::new();
            let mut next = Some((first, block));
            let mut n = first;
            while let Some((_, block)) = next {
                run.extend_from_slice(&block.data);
                if block.part && self.clean.len() < CLEAN {
                    self.clean.insert(n, block.data);
                }
                n += 1;
                next = dirty.next_if(|(m, _)| *m == n && run.len() < RUN_BYTES);
            }
            let start = SeekFrom::Start(first * self.size as u64);
            let res = self.file.seek(start).and_then(|_| self.file.write_all(&run));
            #[cfg(test)]
            self.writes.set(self.writes.get() + 1);
            if res.is_err() {
                self.clean.clear();
            }
            Disk::check(res)?;
        }
        Ok(())
    }

    fn check(res: io::Result<()>) -> io::Result<()> {
        if let Err(err) = &res {
            if is_gone(err) {
                eprintln!("fatfsd: the disk is gone ({err}), exiting");
                leave(GONE);
            }
        }
        res
    }
}

impl Read for Disk {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = self.size;
        let mut done = 0;
        while done < buf.len() {
            let pos = self.pos + done as u64;
            let n = pos / size as u64;
            let skip = (pos % size as u64) as usize;
            // Whole blocks go in one read.
            let whole = (buf.len() - done) / size * size;
            if skip == 0 && whole > 0 {
                if self.dirty.range(n..n + (whole / size) as u64).next().is_some() {
                    self.write_back()?;
                }
                done += self.read_whole(pos, &mut buf[done..done + whole])?;
                continue;
            }
            let len = (size - skip).min(buf.len() - done);
            buf[done..done + len].copy_from_slice(&self.block(n)?[skip..skip + len]);
            done += len;
        }
        self.pos += done as u64;
        Ok(done)
    }
}

impl Write for Disk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let size = self.size;
        let mut done = 0;
        self.ahead.1.clear();
        while done < buf.len() {
            let pos = self.pos + done as u64;
            let n = pos / size as u64;
            let skip = (pos % size as u64) as usize;
            let len = (size - skip).min(buf.len() - done);
            let part = &buf[done..done + len];
            if len == size {
                self.dirty.insert(n, Dirty { data: part.to_vec(), part: false });
            } else {
                self.block(n)?;
                let mut block = match self.dirty.remove(&n) {
                    Some(block) => block.data,
                    None => self.clean[&n].clone(),
                };
                block[skip..skip + len].copy_from_slice(part);
                self.dirty.insert(n, Dirty { data: block, part: true });
            }
            // The block in `dirty` is the valid one now.
            self.clean.remove(&n);
            done += len;
            if self.dirty.len() * size >= DIRTY_BYTES {
                self.write_back()?;
            }
        }
        self.pos += done as u64;
        Ok(done)
    }

    /// The crate flushes after each file write and directory change; that
    /// no longer goes to the disk by itself. fatfsd calls `write_back` when
    /// it is time (see the top of this file).
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Disk {
    /// Changes not on the disk yet.
    fn waiting(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// Writes what is left and has the device write out its cache.
    fn sync(&mut self) -> io::Result<()> {
        self.write_back()?;
        Disk::check(self.file.sync_all())
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = self.write_back();
    }
}

impl Seek for Disk {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.pos = match from {
            SeekFrom::Start(n) => n,
            SeekFrom::Current(n) => self.pos.checked_add_signed(n).ok_or(io::ErrorKind::InvalidInput)?,
            SeekFrom::End(n) => {
                let end = self.file.seek(SeekFrom::End(0))?;
                end.checked_add_signed(n).ok_or(io::ErrorKind::InvalidInput)?
            }
        };
        Ok(self.pos)
    }
}

/// The disk, shared by the crate and `set_modified`. Every user seeks before
/// it reads or writes.
#[derive(Clone)]
struct SharedDisk(Rc<RefCell<Disk>>);

impl Read for SharedDisk {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.borrow_mut().read(buf)
    }
}

impl Write for SharedDisk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.borrow_mut().flush()
    }
}

impl Seek for SharedDisk {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.0.borrow_mut().seek(from)
    }
}

type FatFile = fatfs::File<'static, SharedDisk>;

// futimens puts these in TimeSpec.tv_nsec (sys/stat.h):
/// The current time.
const UTIME_NOW: i32 = 0x3fffffff;
/// Leave this time as it is.
const UTIME_OMIT: i32 = 0x3ffffffe;

/// renameat2: fail if the target exists (stdio.h).
const RENAME_NOREPLACE: u32 = 1;

/// Size of a directory entry, and where the modification time and date
/// are in it.
const ENTRY_SIZE: u64 = 32;
const ENTRY_MODIFIED: u64 = 22;
/// Where the two halves of the first cluster's number are in it.
const ENTRY_CLUSTER_HIGH: u64 = 20;
const ENTRY_CLUSTER_LOW: u64 = 26;

/// What a directory says about a file or directory.
struct Found {
    is_dir: bool,
    size: u64,
    /// Seconds since 1970; 0 for the root directory, which has no date.
    mtime: i64,
    /// Where its directory entry is on the disk; None for the root directory.
    entry: Option<u64>,
}

enum Handle {
    Root,
    Dir(String),
    /// `open`: the crate's file and its position, opened at first use.
    /// `append`: every write goes to the end (O_APPEND), which is the
    /// scheme's task.
    File { path: String, writable: bool, append: bool, open: Option<(FatFile, u64)> },
}

struct FatScheme {
    /// Leaked, so open files (which borrow it) can live in the handles.
    fs: &'static FileSystem<SharedDisk>,
    disk: SharedDisk,
    name: String,
    handles: BTreeMap<usize, Handle>,
    next_id: usize,
}

fn io_err(err: io::Error) -> Error {
    Error::new(match err.kind() {
        io::ErrorKind::NotFound => ENOENT,
        io::ErrorKind::AlreadyExists => EEXIST,
        io::ErrorKind::InvalidInput => EINVAL,
        _ => match err.raw_os_error() {
            Some(errno) => errno,
            // fatfs reports "Directory not empty" and similar as Other.
            None if err.to_string().contains("not empty") => ENOTEMPTY,
            None => EIO,
        },
    })
}

/// An inode number for `path`: FAT has none, but programs compare them to
/// see whether two names are the same file (`mv a b`). FNV-1a of the
/// lowercase path (FAT names ignore case); the root is 1.
fn inode(path: &str) -> u64 {
    if path.is_empty() {
        return 1;
    }
    let hash = path
        .bytes()
        .map(|b| b.to_ascii_lowercase())
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    hash.max(2)
}

/// `path` as seen from the directory `dir`, ignoring case: "" for `dir`
/// itself, "/x" for what is in it, None for anything else.
fn below<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    let head = path.get(..dir.len())?;
    let rest = &path[dir.len()..];
    (head.eq_ignore_ascii_case(dir) && (rest.is_empty() || rest.starts_with('/'))).then_some(rest)
}

/// Joins `path` to the directory `base` and removes ".", ".." and empty parts.
fn join(base: &str, path: &str) -> String {
    let mut parts: Vec<&str> = if path.starts_with('/') {
        Vec::new()
    } else {
        base.split('/').filter(|p| !p.is_empty()).collect()
    };
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

impl FatScheme {
    fn dir(&self, path: &str) -> Result<Dir<'_, SharedDisk>> {
        let root = self.fs.root_dir();
        if path.is_empty() {
            Ok(root)
        } else {
            root.open_dir(path).map_err(io_err)
        }
    }

    fn lookup(&self, path: &str) -> Result<Found> {
        if path.is_empty() {
            return Ok(Found { is_dir: true, size: 0, mtime: 0, entry: None });
        }
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        for entry in self.dir(parent)?.iter() {
            let entry = entry.map_err(io_err)?;
            if entry.file_name().eq_ignore_ascii_case(name) {
                return Ok(Found {
                    is_dir: entry.is_dir(),
                    size: entry.len(),
                    mtime: dates::to_unix(entry.modified()),
                    // The iterator has just read this entry, up to its end.
                    entry: Some(self.disk.0.borrow().pos - ENTRY_SIZE),
                });
            }
        }
        Err(Error::new(ENOENT))
    }

    /// Writes the modification time into the directory entry of `path`. The
    /// crate can do this for files only.
    fn set_modified(&mut self, path: &str, date: DateTime) -> Result<()> {
        let Some(pos) = self.lookup(path)?.entry else {
            return Ok(()); // the root directory has no date
        };
        // Open files keep a copy of their entry.
        self.close_files(path);
        let DateTime { date, time } = date;
        let time = time.hour << 11 | time.min << 5 | time.sec / 2;
        let date = (date.year - 1980) << 9 | date.month << 5 | date.day;
        let mut bytes = [0; 4];
        bytes[..2].copy_from_slice(&time.to_le_bytes());
        bytes[2..].copy_from_slice(&date.to_le_bytes());
        let mut disk = self.disk.0.borrow_mut();
        disk.seek(SeekFrom::Start(pos + ENTRY_MODIFIED))
            .and_then(|_| disk.write_all(&bytes))
            .and_then(|_| disk.flush())
            .map_err(io_err)
    }

    fn path(&self, id: usize) -> Result<&str> {
        match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Root => Ok(""),
            Handle::Dir(path) | Handle::File { path, .. } => Ok(path),
        }
    }

    fn file_path(&self, id: usize) -> Result<(&str, bool)> {
        match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::File { path, writable, .. } => Ok((path, *writable)),
            _ => Err(Error::new(EISDIR)),
        }
    }

    /// The handle's open file, seeked to `offset`, and the position it got:
    /// fatfs stops at the end of the file.
    fn file_at(&mut self, id: usize, offset: u64) -> Result<(&mut FatFile, u64)> {
        let fs = self.fs;
        let Some(Handle::File { path, open, .. }) = self.handles.get_mut(&id) else {
            return Err(Error::new(EISDIR));
        };
        if open.is_none() {
            *open = Some((fs.root_dir().open_file(path).map_err(io_err)?, 0));
        }
        let (file, pos) = open.as_mut().unwrap();
        if *pos != offset {
            *pos = file.seek(SeekFrom::Start(offset)).map_err(io_err)?;
        }
        Ok((file, *pos))
    }

    fn advance(&mut self, id: usize, n: u64) {
        if let Some(Handle::File { open: Some((_, pos)), .. }) = self.handles.get_mut(&id) {
            *pos += n;
        }
    }

    /// Closes the open files of `path` in all handles, before it is truncated
    /// or removed: an open file keeps its first cluster and would write to
    /// freed clusters. They reopen at their next use.
    fn close_files(&mut self, path: &str) {
        for handle in self.handles.values_mut() {
            if let Handle::File { path: p, open, .. } = handle {
                if p.eq_ignore_ascii_case(path) {
                    *open = None;
                }
            }
        }
    }

    /// The path the target of an `frename` names: `/scheme/<name>/...`, or a
    /// path in this filesystem.
    fn target_path(&self, path: &str) -> Result<String> {
        match path.strip_prefix("/scheme/") {
            Some(rest) => {
                let (scheme, rest) = rest.split_once('/').unwrap_or((rest, ""));
                if scheme != self.name {
                    return Err(Error::new(EXDEV));
                }
                Ok(join("", rest))
            }
            None => Ok(join("", path)),
        }
    }

    /// Renames a file or directory. Like POSIX, an existing target is
    /// replaced if it is a file, or an empty directory for a directory.
    /// With `keep`, an existing target is an error instead.
    fn rename(&mut self, from: &str, to: &str, keep: bool) -> Result<()> {
        if from.is_empty() || to.is_empty() {
            return Err(Error::new(EBUSY));
        }
        if to == from {
            return Ok(());
        }
        let from_dir = self.lookup(from)?.is_dir;
        // A different name for the same entry (only the case changes) is no
        // replacement. A directory cannot move into itself.
        let same = to.eq_ignore_ascii_case(from);
        if !same && below(to, from).is_some() {
            return Err(Error::new(if from_dir { EINVAL } else { ENOTDIR }));
        }
        let parent = |path: &str| path.rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_string());
        if !self.lookup(&parent(to))?.is_dir {
            return Err(Error::new(ENOTDIR));
        }
        if !same {
            match self.lookup(to) {
                Ok(_) if keep => return Err(Error::new(EEXIST)),
                Ok(found) if found.is_dir != from_dir => {
                    return Err(Error::new(if found.is_dir { EISDIR } else { ENOTDIR }));
                }
                Ok(_) => {
                    self.close_files(to);
                    self.fs.root_dir().remove(to).map_err(io_err)?;
                }
                Err(err) if err.errno == ENOENT => {}
                Err(err) => return Err(err),
            }
        }
        // Open files keep the place of their directory entry.
        for handle in self.handles.values_mut() {
            if let Handle::File { path, open, .. } = handle {
                if below(path, from).is_some() {
                    *open = None;
                }
            }
        }
        let root = self.fs.root_dir();
        root.rename(from, &root, to).map_err(io_err)?;
        if from_dir && !parent(from).eq_ignore_ascii_case(&parent(to)) {
            self.set_parent(to, &parent(to))?;
        }
        for handle in self.handles.values_mut() {
            if let Handle::Dir(path) | Handle::File { path, .. } = handle {
                if let Some(rest) = below(path, from) {
                    *path = format!("{to}{rest}");
                }
            }
        }
        self.flush()
    }

    /// Creates a directory. The crate gives `.` and `..` long names too, and
    /// on FAT32 points `..` of a directory in the root to the root's cluster
    /// instead of 0; other systems then find an error in the directory. So
    /// the first four entries (long name, `.`, long name, `..`) become `.`
    /// and `..`; the rest of a new directory is zero.
    fn make_dir(&mut self, path: &str) -> Result<()> {
        self.fs.root_dir().create_dir(path).map_err(io_err)?;
        let Some(dot) = self.lookup(&format!("{path}/."))?.entry else {
            return Err(Error::new(EIO));
        };
        const SIZE: usize = ENTRY_SIZE as usize;
        let start = dot - ENTRY_SIZE;
        let mut old = [0; 4 * SIZE];
        let mut disk = self.disk.0.borrow_mut();
        disk.seek(SeekFrom::Start(start)).and_then(|_| disk.read_exact(&mut old)).map_err(io_err)?;
        let (dot, dotdot) = (&old[SIZE..2 * SIZE], &old[3 * SIZE..]);
        if !dot.starts_with(b".          ") || !dotdot.starts_with(b"..         ") {
            return Ok(()); // a crate that writes them as they should be
        }
        let mut new = [0; 4 * SIZE];
        new[..SIZE].copy_from_slice(dot);
        new[SIZE..2 * SIZE].copy_from_slice(dotdot);
        if !path.contains('/') {
            for at in [ENTRY_CLUSTER_HIGH, ENTRY_CLUSTER_LOW] {
                new[SIZE + at as usize..][..2].fill(0);
            }
        }
        disk.seek(SeekFrom::Start(start)).and_then(|_| disk.write_all(&new)).map_err(io_err)
    }

    /// Writes what the crate changed to the disk; its files do this
    /// themselves in their own flush.
    fn flush(&mut self) -> Result<()> {
        self.disk.0.borrow_mut().write_back().map_err(io_err)
    }

    /// Writes the open files' directory entries and everything waiting.
    fn write_all_waiting(&mut self) -> Result<()> {
        for handle in self.handles.values_mut() {
            if let Handle::File { open: Some((file, _)), .. } = handle {
                file.flush().map_err(io_err)?;
            }
        }
        self.flush()
    }

    /// The first cluster in the directory entry at `pos`, as its four bytes
    /// (high half, low half).
    fn entry_cluster(&self, pos: u64) -> io::Result<[u8; 4]> {
        let mut disk = self.disk.0.borrow_mut();
        let mut bytes = [0; 4];
        disk.seek(SeekFrom::Start(pos + ENTRY_CLUSTER_HIGH))?;
        disk.read_exact(&mut bytes[..2])?;
        disk.seek(SeekFrom::Start(pos + ENTRY_CLUSTER_LOW))?;
        disk.read_exact(&mut bytes[2..])?;
        Ok(bytes)
    }

    /// Points `..` of the directory `path` to its new parent; the crate's
    /// rename leaves the old one there. For the root directory it is 0.
    fn set_parent(&mut self, path: &str, parent: &str) -> Result<()> {
        let cluster = match self.lookup(parent)?.entry {
            Some(pos) => self.entry_cluster(pos).map_err(io_err)?,
            None => [0; 4],
        };
        let Some(pos) = self.lookup(&format!("{path}/.."))?.entry else {
            return Err(Error::new(EIO));
        };
        let mut disk = self.disk.0.borrow_mut();
        disk.seek(SeekFrom::Start(pos + ENTRY_CLUSTER_HIGH))
            .and_then(|_| disk.write_all(&cluster[..2]))
            .and_then(|_| disk.seek(SeekFrom::Start(pos + ENTRY_CLUSTER_LOW)))
            .and_then(|_| disk.write_all(&cluster[2..]))
            .map_err(io_err)
    }

    fn insert(&mut self, handle: Handle) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.handles.insert(id, handle);
        id
    }
}

impl SchemeSync for FatScheme {
    fn scheme_root(&mut self) -> Result<usize> {
        Ok(self.insert(Handle::Root))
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
        let handle = match self.lookup(&path) {
            Ok(_) if flags & O_CREAT != 0 && flags & O_EXCL != 0 => return Err(Error::new(EEXIST)),
            Ok(found) if found.is_dir => Handle::Dir(path),
            Ok(_) if flags & O_DIRECTORY != 0 && flags & O_STAT == 0 => {
                return Err(Error::new(ENOTDIR))
            }
            Ok(_) => {
                let writable = flags & O_ACCMODE != O_RDONLY;
                if flags & O_TRUNC != 0 && writable {
                    self.close_files(&path);
                    let mut file = self.fs.root_dir().open_file(&path).map_err(io_err)?;
                    file.truncate().map_err(io_err)?;
                    file.flush().map_err(io_err)?;
                }
                Handle::File { path, writable, append: flags & O_APPEND != 0, open: None }
            }
            Err(err) if err.errno == ENOENT && flags & O_CREAT != 0 => {
                let root = self.fs.root_dir();
                if flags & O_DIRECTORY != 0 {
                    self.make_dir(&path)?;
                    self.flush()?;
                    Handle::Dir(path)
                } else {
                    root.create_file(&path).map_err(io_err)?.flush().map_err(io_err)?;
                    Handle::File {
                        path,
                        writable: flags & O_ACCMODE != O_RDONLY,
                        append: flags & O_APPEND != 0,
                        open: None,
                    }
                }
            }
            Err(err) => return Err(err),
        };
        Ok(OpenResult::ThisScheme {
            number: self.insert(handle),
            flags: NewFdFlags::POSITIONED,
        })
    }

    fn unlinkat(&mut self, dirfd: usize, path: &str, flags: usize, _ctx: &CallerCtx) -> Result<()> {
        let path = join(self.path(dirfd)?, path);
        let is_dir = self.lookup(&path)?.is_dir;
        if is_dir != (flags & AT_REMOVEDIR != 0) {
            return Err(Error::new(if is_dir { EISDIR } else { ENOTDIR }));
        }
        self.close_files(&path);
        self.fs.root_dir().remove(&path).map_err(io_err)?;
        self.flush()
    }

    fn read(
        &mut self,
        id: usize,
        buf: &mut [u8],
        offset: u64,
        _fcntl_flags: u32,
        _ctx: &CallerCtx,
    ) -> Result<usize> {
        let (file, _) = self.file_at(id, offset)?;
        let mut done = 0;
        let mut res = Ok(());
        while done < buf.len() {
            match file.read(&mut buf[done..]) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(err) => {
                    res = Err(io_err(err));
                    break;
                }
            }
        }
        self.advance(id, done as u64);
        res.map(|_| done)
    }

    fn write(
        &mut self,
        id: usize,
        buf: &[u8],
        mut offset: u64,
        fcntl_flags: u32,
        _ctx: &CallerCtx,
    ) -> Result<usize> {
        let (_, writable) = self.file_path(id)?;
        if !writable {
            return Err(Error::new(EBADF));
        }
        let append = matches!(self.handles.get(&id), Some(Handle::File { append: true, .. }));
        if append || fcntl_flags as usize & O_APPEND != 0 {
            let path = self.path(id)?.to_string();
            offset = self.lookup(&path)?.size;
        }
        let (file, pos) = self.file_at(id, offset)?;
        // Writing past the end: fill the gap.
        let res = (|| {
            if pos < offset {
                file.write_all(&vec![0; (offset - pos) as usize])?;
            }
            file.write_all(buf)?;
            file.flush()
        })();
        if res.is_err() {
            // Position unknown after a failed write: reopen next time.
            let path = self.path(id)?.to_string();
            self.close_files(&path);
        }
        res.map_err(io_err)?;
        self.advance(id, offset.max(pos) - pos + buf.len() as u64);
        Ok(buf.len())
    }

    fn fsize(&mut self, id: usize, _ctx: &CallerCtx) -> Result<u64> {
        let path = self.path(id)?.to_string();
        Ok(self.lookup(&path)?.size)
    }

    fn ftruncate(&mut self, id: usize, len: u64, _ctx: &CallerCtx) -> Result<()> {
        let (path, writable) = self.file_path(id)?;
        if !writable {
            return Err(Error::new(EBADF));
        }
        let path = path.to_string();
        self.close_files(&path);
        let mut file = self.fs.root_dir().open_file(&path).map_err(io_err)?;
        let old = file.seek(SeekFrom::End(0)).map_err(io_err)?;
        if len < old {
            file.seek(SeekFrom::Start(len)).map_err(io_err)?;
            file.truncate().map_err(io_err)?;
        } else if len > old {
            file.write_all(&vec![0; (len - old) as usize]).map_err(io_err)?;
        }
        file.flush().map_err(io_err)
    }

    /// What relibc called before it had `frenameat`; programs linked with an
    /// older one still do.
    fn frename(&mut self, id: usize, path: &str, _ctx: &CallerCtx) -> Result<usize> {
        let from = self.path(id)?.to_string();
        let to = self.target_path(path)?;
        self.rename(&from, &to, false).map(|()| 0)
    }

    fn frenameat(
        &mut self,
        old_dir: usize,
        old_path: &str,
        new_dir: usize,
        new_path: &str,
        flags: u32,
        _ctx: &CallerCtx,
    ) -> Result<usize> {
        if flags & !RENAME_NOREPLACE != 0 {
            return Err(Error::new(EINVAL));
        }
        let from = join(self.path(old_dir)?, old_path);
        let to = join(self.path(new_dir)?, new_path);
        self.rename(&from, &to, flags & RENAME_NOREPLACE != 0).map(|()| 0)
    }

    fn fstat(&mut self, id: usize, stat: &mut Stat, _ctx: &CallerCtx) -> Result<()> {
        let path = self.path(id)?.to_string();
        let Found { is_dir, size, mtime, .. } = self.lookup(&path)?;
        *stat = Stat {
            st_ino: inode(&path),
            // FAT has no owners: everybody who has the scheme may read and
            // write. No execute bit, so nothing is started from a stick.
            st_mode: if is_dir { MODE_DIR | 0o777 } else { MODE_FILE | 0o666 },
            st_nlink: 1,
            st_size: size,
            st_blksize: 512,
            st_blocks: size.div_ceil(512),
            st_mtime: mtime as u64,
            ..Default::default()
        };
        Ok(())
    }

    /// FAT has no owner and no mode. Accepted without effect, so `cp -p` and
    /// `cp -a` end well, as with Linux's mount option `quiet`.
    fn fchmod(&mut self, id: usize, _mode: u16, _ctx: &CallerCtx) -> Result<()> {
        self.path(id).map(|_| ())
    }

    fn fchown(&mut self, id: usize, _uid: u32, _gid: u32, _ctx: &CallerCtx) -> Result<()> {
        self.path(id).map(|_| ())
    }

    /// Sets the modification time. The access time is accepted but not stored.
    fn futimens(&mut self, id: usize, times: &[TimeSpec], _ctx: &CallerCtx) -> Result<()> {
        let path = self.path(id)?.to_string();
        let [atime, mtime] = times else {
            return Err(Error::new(EINVAL));
        };
        for time in [atime, mtime] {
            if !matches!(time.tv_nsec, UTIME_NOW | UTIME_OMIT | 0..=999_999_999) {
                return Err(Error::new(EINVAL));
            }
        }
        match mtime.tv_nsec {
            UTIME_OMIT => Ok(()),
            UTIME_NOW => self.set_modified(&path, dates::from_unix(dates::now())),
            _ => self.set_modified(&path, dates::from_unix(mtime.tv_sec)),
        }
    }

    fn fpath(&mut self, id: usize, buf: &mut [u8], _ctx: &CallerCtx) -> Result<usize> {
        let full = format!("/scheme/{}/{}", self.name, self.path(id)?);
        let n = full.len().min(buf.len());
        buf[..n].copy_from_slice(&full.as_bytes()[..n]);
        Ok(n)
    }

    /// Sizes in clusters. With this, `df` and `sync()` (which looks for
    /// schemes that answer `fstatvfs`, redox-rpi #1449) find the volume.
    /// FAT32 keeps the free count; on FAT12/16 the crate counts it on the
    /// first call and keeps it.
    fn fstatvfs(&mut self, id: usize, stat: &mut StatVfs, _ctx: &CallerCtx) -> Result<()> {
        self.path(id)?;
        let stats = self.fs.stats().map_err(io_err)?;
        stat.f_bsize = stats.cluster_size();
        stat.f_blocks = u64::from(stats.total_clusters());
        stat.f_bfree = u64::from(stats.free_clusters());
        stat.f_bavail = stat.f_bfree;
        Ok(())
    }

    fn fsync(&mut self, id: usize, _ctx: &CallerCtx) -> Result<()> {
        self.path(id)?;
        // The file's entry, what waits in memory, then the device's cache.
        if let Some(Handle::File { open: Some((file, _)), .. }) = self.handles.get_mut(&id) {
            file.flush().map_err(io_err)?;
        }
        self.disk.0.borrow_mut().sync().map_err(io_err)
    }

    fn getdents<'buf>(
        &mut self,
        id: usize,
        mut buf: DirentBuf<&'buf mut [u8]>,
        opaque_offset: u64,
    ) -> Result<DirentBuf<&'buf mut [u8]>> {
        let path = match self.handles.get(&id).ok_or(Error::new(EBADF))? {
            Handle::Root => String::new(),
            Handle::Dir(path) => path.clone(),
            Handle::File { .. } => return Err(Error::new(ENOTDIR)),
        };
        let entries = self
            .dir(&path)?
            .iter()
            .filter_map(|e| e.ok())
            .map(|e| (e.file_name(), e.is_dir()))
            .filter(|(name, _)| name != "." && name != "..");
        for (idx, (name, is_dir)) in entries.enumerate().skip(opaque_offset as usize) {
            let result = buf.entry(DirEntry {
                inode: inode(&join(&path, &name)),
                next_opaque_id: idx as u64 + 1,
                name: &name,
                kind: if is_dir { DirentKind::Directory } else { DirentKind::Regular },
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

impl FatScheme {
    fn new(disk: Disk, name: &str) -> io::Result<FatScheme> {
        let disk = SharedDisk(Rc::new(RefCell::new(disk)));
        let options = FsOptions::new().time_provider(&dates::Clock);
        let fs = Box::leak(Box::new(FileSystem::new(disk.clone(), options)?));
        Ok(FatScheme { fs, disk, name: name.to_string(), handles: BTreeMap::new(), next_id: 1 })
    }

    /// Writes the FAT32 free-space info and the clean flag (the crate's
    /// unmount), then has the disk write out its cache.
    fn unmount(mut self) -> io::Result<()> {
        // The open files borrow the filesystem; dropping them writes them.
        self.handles.clear();
        let FatScheme { fs, disk, .. } = self;
        let fs = std::ptr::from_ref(fs).cast_mut();
        // SAFETY: `fs` came from Box::leak in new(), and nothing borrows it
        // any more: the handles are gone and the scheme is taken apart.
        let fs = unsafe { Box::from_raw(fs) };
        fs.unmount()?;
        let result = disk.0.borrow_mut().sync();
        result
    }
}

/// SIGTERM sets [`UNMOUNT`].
fn catch_sigterm() {
    // SAFETY: an all-zero sigaction is valid, and the handler only stores to
    // an atomic. Without SA_RESTART, so that waiting for a request returns
    // EINTR.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_sigterm as *const () as usize;
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        action.sa_sigaction = on_alarm as *const () as usize;
        libc::sigaction(libc::SIGALRM, &action, std::ptr::null_mut());
    }
}

fn run(disk: &str, name: &str) -> io::Result<()> {
    let start = std::time::Instant::now();
    let mut disk_file = Disk::open(disk)?;
    let mut head = [0u8; 512];
    disk_file.read_exact(&mut head)?;
    disk_file.seek(SeekFrom::Start(0))?;
    if exfat::is_exfat(&head) {
        return exfat_scheme::run(disk_file, disk, name, start);
    }
    let block = disk_file.size;
    let mut scheme = FatScheme::new(disk_file, name)?;
    let fs = scheme.fs;
    eprintln!("fatfsd: {} {:?}, label {:?}, {} byte blocks", disk, fs.fat_type(), fs.volume_label(), block);

    let socket = Socket::create()?;
    let mut state = SchemeState::new();
    register_sync_scheme(&socket, name, &mut scheme).map_err(io::Error::from)?;
    let _ = SCHEME_NAME.set(name.to_string());
    eprintln!("fatfsd: serving /scheme/{name} after {} ms", start.elapsed().as_millis());
    catch_sigterm();

    let served = serve(&mut scheme, &socket, &mut state);
    if served.is_ok() && UNMOUNT.load(Ordering::SeqCst) {
        eprintln!("fatfsd: unmounting /scheme/{name}");
        scheme.unmount()?;
        eprintln!("fatfsd: unmounted, the disk can be removed");
        return Ok(());
    }
    // The socket ended or failed: what waits still goes to the disk.
    if let Err(err) = scheme.write_all_waiting() {
        eprintln!("fatfsd: writing at the end: {err}");
    }
    served
}

/// Answers requests until SIGTERM or the end of the socket.
fn serve(scheme: &mut FatScheme, socket: &Socket, state: &mut SchemeState) -> io::Result<()> {
    loop {
        if UNMOUNT.load(Ordering::SeqCst) {
            return Ok(());
        }
        if WRITE_DUE.swap(false, Ordering::SeqCst) {
            ALARM_SET.store(false, Ordering::SeqCst);
            if let Err(err) = scheme.write_all_waiting() {
                eprintln!("fatfsd: writing: {err}");
            }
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
                    // Dropping the handle writes the file's entry; then the
                    // file is on the disk.
                    scheme.on_close(id);
                    state.on_close(id);
                    if let Err(err) = scheme.flush() {
                        eprintln!("fatfsd: writing at close: {err}");
                    }
                    continue;
                }
                _ => continue,
            },
        };
        let response: Response = req.handle_sync(scheme, state);
        // Something waits: written when the alarm rings, unless sooner.
        if scheme.disk.0.borrow().waiting() && !ALARM_SET.swap(true, Ordering::SeqCst) {
            // SAFETY: alarm has no memory effects.
            unsafe { libc::alarm(WRITE_DELAY_S) };
        }
        if !socket.write_response(response, SignalBehavior::Restart)? {
            return Ok(());
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: fatfsd <disk> <scheme>   e.g. fatfsd /scheme/disk.mmc/0p0 boot (FAT, or exFAT read only)");
        process::exit(1);
    }
    if let Err(err) = run(&args[1], &args[2]) {
        eprintln!("fatfsd: {}: {err}", args[1]);
        leave(1);
    }
    leave(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dates of files and directories, at the root and below, with short and
    /// long names, in directories of many clusters; nothing else changes.
    fn dates_on(size: u64, kind: fatfs::FatType) {
        let path = std::env::temp_dir().join(format!("fatfsd-{}-{kind:?}", process::id()));
        File::create(&path).unwrap().set_len(size).unwrap();
        let open = || Disk::open(path.to_str().unwrap()).unwrap();
        fatfs::format_volume(open(), fatfs::FormatVolumeOptions::new().fat_type(kind)).unwrap();

        let mut names = Vec::new();
        let mut scheme = FatScheme::new(open(), "t").unwrap();
        for dir in ["", "sub/", "sub/A directory with a long name/"] {
            for n in 0..60 {
                names.push(format!("{dir}F{n}"));
                names.push(format!("{dir}a file with a long name, {n}.text"));
            }
            for name in &names[names.len() - 120..] {
                scheme.fs.root_dir().create_file(name).unwrap().write_all(name.as_bytes()).unwrap();
            }
            if dir != "sub/A directory with a long name/" {
                let next = if dir.is_empty() { "sub" } else { "sub/A directory with a long name" };
                scheme.fs.root_dir().create_dir(next).unwrap();
                names.push(next.to_string());
            }
        }
        for name in &names {
            assert!((dates::now() - scheme.lookup(name).unwrap().mtime).abs() < 60, "{name}: new");
        }
        let date = |n: usize| 1_577_919_600 + 86_400 * n as i64;
        for (n, name) in names.iter().enumerate() {
            scheme.set_modified(name, dates::from_unix(date(n))).unwrap();
        }
        scheme.set_modified("", dates::from_unix(0)).unwrap();
        scheme.write_all_waiting().unwrap();
        drop(scheme);

        let scheme = FatScheme::new(open(), "t").unwrap();
        for (n, name) in names.iter().enumerate() {
            let found = scheme.lookup(name).unwrap();
            assert_eq!(found.mtime, date(n), "{name}");
            if !found.is_dir {
                let mut text = String::new();
                scheme.fs.root_dir().open_file(name).unwrap().read_to_string(&mut text).unwrap();
                assert_eq!(&text, name);
            }
        }
        std::fs::remove_file(&path).unwrap();
    }

    /// Renames on a volume, then what is on it after an unmount.
    fn renames_on(size: u64, kind: fatfs::FatType) {
        let path = std::env::temp_dir().join(format!("fatfsd-mv-{}-{kind:?}", process::id()));
        File::create(&path).unwrap().set_len(size).unwrap();
        let open = || Disk::open(path.to_str().unwrap()).unwrap();
        fatfs::format_volume(open(), fatfs::FormatVolumeOptions::new().fat_type(kind)).unwrap();
        let big: Vec<u8> = (0..300_000u32).flat_map(u32::to_le_bytes).collect();

        let mut s = FatScheme::new(open(), "t").unwrap();
        for dir in ["a", "a/deep directory", "b", "full", "empty"] {
            s.make_dir(dir).unwrap();
            let start = s.lookup(&format!("{dir}/.")).unwrap().entry.unwrap();
            let mut entries = [0; 96];
            let mut disk = s.disk.0.borrow_mut();
            disk.seek(SeekFrom::Start(start)).unwrap();
            disk.read_exact(&mut entries).unwrap();
            assert!(entries.starts_with(b".          ") && entries[32..].starts_with(b"..         "), "{dir}");
            assert_eq!(entries[64..], [0; 32], "{dir}");
        }
        let root = s.fs.root_dir();
        for (name, data) in [("one", &b"one"[..]), ("two", b"two"), ("a/deep directory/big", &big), ("full/x", b"x")] {
            root.create_file(name).unwrap().write_all(data).unwrap();
        }
        let errno = |r: Result<()>| r.unwrap_err().errno;
        let open_file = s.insert(Handle::File { path: "a/deep directory/big".into(), writable: true, append: false, open: None });
        s.file_at(open_file, 4).unwrap();

        let cluster = |s: &FatScheme, p: &str| s.entry_cluster(s.lookup(p).unwrap().entry.unwrap()).unwrap();
        assert_eq!(cluster(&s, "a/.."), [0; 4]);
        assert_eq!(cluster(&s, "a/."), cluster(&s, "a"));
        assert_eq!(cluster(&s, "a/deep directory/.."), cluster(&s, "a"));

        assert_eq!(errno(s.rename("one", "missing/one", false)), ENOENT);
        assert_eq!(errno(s.rename("missing", "one", false)), ENOENT);
        assert_eq!(errno(s.rename("one", "a", false)), EISDIR);
        assert_eq!(errno(s.rename("a", "one", false)), ENOTDIR);
        assert_eq!(errno(s.rename("a", "A/x", false)), EINVAL);
        assert_eq!(errno(s.rename("b", "full", false)), ENOTEMPTY);
        assert_eq!(errno(s.rename("", "b", false)), EBUSY);
        assert_eq!(errno(s.rename("one", "two", true)), EEXIST);
        s.rename("one", "one", false).unwrap();
        s.rename("one", "two", false).unwrap(); // replaces two
        s.rename("two", "b/a file with a long name", false).unwrap();
        s.rename("a/deep directory", "b/moved", false).unwrap();
        s.rename("b", "empty", false).unwrap(); // replaces an empty directory
        s.rename("empty/moved", "moved", false).unwrap();
        assert_eq!(s.path(open_file).unwrap(), "moved/big");
        let mut four = [0; 4];
        s.file_at(open_file, 400).unwrap().0.read_exact(&mut four).unwrap();
        assert_eq!(u32::from_le_bytes(four), 100);
        assert_eq!(s.target_path("/scheme/t/x/../y").unwrap(), "y");
        assert_eq!(s.target_path("/scheme/other/y").unwrap_err().errno, EXDEV);
        s.unmount().unwrap();

        // `..` of a moved directory: 0 in the root, else its parent.
        let mut s = FatScheme::new(open(), "t").unwrap();
        assert_eq!(cluster(&s, "moved/.."), [0; 4]);
        s.rename("moved", "full/moved", false).unwrap();
        assert_eq!(cluster(&s, "full/moved/.."), cluster(&s, "full"));
        s.unmount().unwrap();

        let mut s = FatScheme::new(open(), "t").unwrap();
        let read = |name: &str| {
            let mut data = Vec::new();
            s.fs.root_dir().open_file(name).unwrap().read_to_end(&mut data).unwrap();
            data
        };
        assert_eq!(read("empty/a file with a long name"), b"one");
        assert!(read("full/moved/big") == big);
        for name in ["one", "two", "b", "moved", "a/deep directory"] {
            assert_eq!(s.lookup(name).err().map(|e| e.errno), Some(ENOENT), "{name}");
        }
        assert!(!s.fs.read_status_flags().unwrap().dirty(), "clean after the unmount");
        s.write_all_waiting().unwrap();
        drop(s);
        // fsck.vfat (dosfstools), where installed, finds nothing to repair.
        if let Ok(fsck) = process::Command::new("fsck.vfat").arg("-n").arg(&path).output() {
            assert!(fsck.status.success(), "{}", String::from_utf8_lossy(&fsck.stdout));
        }
        // FATFSD_KEEP=1 leaves the volumes in place, for a look with other tools.
        if std::env::var_os("FATFSD_KEEP").is_none() {
            std::fs::remove_file(&path).unwrap();
        }
    }

    /// A file written in pieces: the same bytes come back, before and after
    /// the disk is opened again, and the FAT costs few writes.
    fn writes_on(size: u64, kind: fatfs::FatType) {
        let path = std::env::temp_dir().join(format!("fatfsd-wr-{}-{kind:?}", process::id()));
        File::create(&path).unwrap().set_len(size).unwrap();
        let open = || Disk::open(path.to_str().unwrap()).unwrap();
        let options = fatfs::FormatVolumeOptions::new().fat_type(kind).bytes_per_cluster(512);
        fatfs::format_volume(open(), options).unwrap();
        let data: Vec<u8> = (0..1_000_000u32).map(|n| (n.wrapping_mul(n) >> 7) as u8).collect();
        let check = |s: &FatScheme, name: &str| {
            let mut back = Vec::new();
            s.fs.root_dir().open_file(name).unwrap().read_to_end(&mut back).unwrap();
            assert!(back == data, "{name}");
        };

        let s = FatScheme::new(open(), "t").unwrap();
        let writes = s.disk.0.borrow().writes.clone();
        for (name, piece) in [("big pieces", 65536), ("odd pieces", 7001)] {
            let mut file = s.fs.root_dir().create_file(name).unwrap();
            writes.set(0);
            for part in data.chunks(piece) {
                file.write_all(part).unwrap();
                file.flush().unwrap();
            }
            s.disk.0.borrow_mut().write_back().unwrap();
            // Runs of 64 KiB for the data, one run per FAT copy and the
            // entry: not a write per request (#1426).
            let runs = data.len().div_ceil(RUN_BYTES);
            assert!(writes.get() <= runs + 6, "{name}: {} writes, {runs} runs", writes.get());
            check(&s, name);
        }
        s.disk.0.borrow_mut().flush().unwrap();
        let s = FatScheme::new(open(), "t").unwrap();
        let reads = s.disk.0.borrow().reads.clone();
        check(&s, "big pieces");
        assert!(reads.get() <= 2 * data.len().div_ceil(RUN_BYTES), "{} reads", reads.get());
        check(&s, "odd pieces");
        s.unmount().unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    /// The free-cluster count (`fstatvfs`, which `sync()` asks) reads the FAT
    /// in runs, not block by block (#1449). FAT16 keeps no count, so the
    /// crate counts.
    #[test]
    fn free_count_reads_the_fat_in_runs() {
        let path = std::env::temp_dir().join(format!("fatfsd-free-{}", process::id()));
        File::create(&path).unwrap().set_len(32 << 20).unwrap();
        let open = || Disk::open(path.to_str().unwrap()).unwrap();
        let options = fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat16).bytes_per_cluster(512);
        fatfs::format_volume(open(), options).unwrap();
        let s = FatScheme::new(open(), "t").unwrap();
        s.fs.root_dir().create_file("one").unwrap().write_all(&[7; 5000]).unwrap();
        s.unmount().unwrap();

        let s = FatScheme::new(open(), "t").unwrap();
        let reads = s.disk.0.borrow().reads.clone();
        reads.set(0);
        let stats = s.fs.stats().unwrap();
        // 5000 bytes are 10 clusters of 512.
        assert_eq!(stats.total_clusters() - stats.free_clusters(), 10);
        let fat_blocks = (stats.total_clusters() as usize + 2) * 2 / 512;
        assert!(fat_blocks > 200, "{fat_blocks} FAT blocks");
        assert!(reads.get() <= fat_blocks.div_ceil(RUN_BYTES / 512) + 2, "{} reads", reads.get());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn writes_fat16() {
        writes_on(16 << 20, fatfs::FatType::Fat16);
    }

    #[test]
    fn writes_fat32() {
        writes_on(64 << 20, fatfs::FatType::Fat32);
    }

    #[test]
    fn renames_fat12() {
        renames_on(4 << 20, fatfs::FatType::Fat12);
    }

    #[test]
    fn renames_fat16() {
        renames_on(32 << 20, fatfs::FatType::Fat16);
    }

    #[test]
    fn renames_fat32() {
        renames_on(64 << 20, fatfs::FatType::Fat32);
    }

    #[test]
    fn below_ignores_case_and_needs_a_separator() {
        assert_eq!(below("Dir/file", "dir"), Some("/file"));
        assert_eq!(below("dir", "DIR"), Some(""));
        assert_eq!(below("directory", "dir"), None);
        assert_eq!(below("di", "dir"), None);
    }

    #[test]
    fn dates_fat12() {
        dates_on(4 << 20, fatfs::FatType::Fat12);
    }

    #[test]
    fn dates_fat16() {
        dates_on(32 << 20, fatfs::FatType::Fat16);
    }

    #[test]
    fn dates_fat32() {
        dates_on(64 << 20, fatfs::FatType::Fat32);
    }
}
