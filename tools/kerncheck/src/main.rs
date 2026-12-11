//! kerncheck: system calls that once panicked the kernel (#673). Each mode
//! makes one such call; a fixed kernel returns an error instead.
//!
//! - `sendfd-empty` (#1052): sendfd with an empty fd list to the process's
//!   own proc `filetable` handle. The kernel reached
//!   `descs.first().unwrap()` in `ProcScheme::kfdwrite`. Expected: EINVAL.
//! - `sendfd-huge` (#1056): sendfd on stdout with a 768 MiB payload of
//!   untouched memory as the fd list. The kernel copied the whole list into
//!   its heap, which grew until `map_heap` panicked. Expected: EINVAL.
//!
//! Prints `kerncheck <mode>: <result>` and exits 0 when the call failed with
//! the expected error, 1 when it returned something else, 2 when the setup
//! failed, 64 for a wrong mode. A kernel panic stops the system instead.

use std::io::Write;
use std::process::exit;

use syscall::{CallFlags, EINVAL};

extern "C" {
    /// relibc: this thread's proc handle (the kernel proc scheme).
    fn redox_cur_thrfd_v0() -> usize;
    /// relibc: dup with a path, as an error-muxed result.
    fn redox_dup_v1(fd: usize, buf: *const u8, len: usize) -> usize;
}

fn say(mode: &str, msg: &str) {
    println!("kerncheck {mode}: {msg}");
    let _ = std::io::stdout().flush();
}

fn sendfd_empty(mode: &str) -> i32 {
    let thr = unsafe { redox_cur_thrfd_v0() };
    let name = b"filetable";
    let res = unsafe { redox_dup_v1(thr, name.as_ptr(), name.len()) };
    let filetable = match syscall::Error::demux(res) {
        Ok(fd) => fd,
        Err(e) => {
            say(mode, &format!("setup: dup(thread fd, filetable) failed: {e}"));
            return 2;
        }
    };
    // metadata[0] is the fd number in the target file table that the call
    // replaces; 1000 is not open, so nothing of ours is closed.
    let res = syscall::call_wo(filetable, &[], CallFlags::FD, &[1000]);
    unsafe { libc::close(filetable as libc::c_int) };
    match res {
        Err(e) if e.errno == EINVAL => {
            say(mode, "EINVAL, as expected");
            0
        }
        Err(e) => {
            say(mode, &format!("unexpected error {e}"));
            1
        }
        Ok(n) => {
            say(mode, &format!("unexpected success ({n})"));
            1
        }
    }
}

fn sendfd_huge(mode: &str) -> i32 {
    const LEN: usize = 768 << 20;
    // Untouched anonymous memory reads as zeros (fd 0, repeated): the kernel
    // has to copy the list before it can look at any fd.
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            LEN,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if ptr == libc::MAP_FAILED {
        say(mode, "setup: mmap of 768 MiB failed");
        return 2;
    }
    let payload = unsafe { std::slice::from_raw_parts(ptr as *const u8, LEN) };
    let res = syscall::call_wo(1usize, payload, CallFlags::FD, &[]);
    unsafe { libc::munmap(ptr, LEN) };
    match res {
        Err(e) if e.errno == EINVAL => {
            say(mode, "EINVAL, as expected");
            0
        }
        Err(e) => {
            say(mode, &format!("unexpected error {e}"));
            1
        }
        Ok(n) => {
            say(mode, &format!("unexpected success ({n})"));
            1
        }
    }
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let code = match mode.as_str() {
        "sendfd-empty" => sendfd_empty(&mode),
        "sendfd-huge" => sendfd_huge(&mode),
        _ => {
            eprintln!("usage: kerncheck sendfd-empty|sendfd-huge");
            64
        }
    };
    exit(code);
}
