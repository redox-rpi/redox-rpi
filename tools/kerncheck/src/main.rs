//! kerncheck: system calls that once panicked the kernel (#673). Each mode
//! makes one such call; a fixed kernel returns an error instead.
//!
//! - `sendfd-empty` (#1052): sendfd with an empty fd list to the process's
//!   own proc `filetable` handle. The kernel reached
//!   `descs.first().unwrap()` in `ProcScheme::kfdwrite`. Expected: EINVAL.
//! - `sendfd-huge` (#1056): sendfd on stdout with a 768 MiB payload of
//!   untouched memory as the fd list. The kernel copied the whole list into
//!   its heap, which grew until `map_heap` panicked. Expected: EINVAL.
//! - `regs-float-new` (#1055): reads and writes `regs/float` of a new thread
//!   that has not run yet (proc fd `new-thread`, never started). The kernel
//!   panicked in `get_fx_regs`/`set_fx_regs` ("TODO: make … always work").
//!   Expected: the read gives the whole register set, all zero (a new
//!   thread starts with cleared FP/SIMD registers), and the write succeeds.
//! - `sighandler-edge` (#1053): a child moves its thread signal control to
//!   the last `size_of::<Sigcontrol>()` bytes of a page, which the
//!   `sighandler` write accepts, then sleeps 1 ms (nanosleep reads the
//!   control page in the kernel). The kernel's `sigcontrol_raw` assert
//!   (`off + size < PAGE_SIZE`) panicked. Expected: the child exits 0.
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
    /// relibc: this process's proc handle.
    fn redox_cur_procfd_v0() -> usize;
}

fn dup(fd: usize, name: &[u8]) -> syscall::Result<usize> {
    syscall::Error::demux(unsafe { redox_dup_v1(fd, name.as_ptr(), name.len()) })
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

fn regs_float_new(mode: &str) -> i32 {
    // The new thread is never started; it ends with this process.
    let proc_fd = unsafe { redox_cur_procfd_v0() };
    let thr = match dup(proc_fd, b"new-thread") {
        Ok(fd) => fd,
        Err(e) => {
            say(mode, &format!("setup: dup(proc fd, new-thread) failed: {e}"));
            return 2;
        }
    };
    let regs = match dup(thr, b"regs/float") {
        Ok(fd) => fd,
        Err(e) => {
            say(mode, &format!("setup: dup(thread fd, regs/float) failed: {e}"));
            return 2;
        }
    };
    // aarch64 FloatRegisters: 32 x 128-bit registers, fpcr, fpsr (528 bytes).
    let mut buf = [0u8; 1024];
    let n = match syscall::read(regs, &mut buf) {
        Ok(n) => n,
        Err(e) => {
            say(mode, &format!("read of regs/float failed: {e}"));
            return 1;
        }
    };
    if n < 512 || buf[..n].iter().any(|&b| b != 0) {
        say(mode, &format!("read gave {n} bytes, not a zeroed register set"));
        return 1;
    }
    if let Err(e) = syscall::write(regs, &buf[..n]) {
        say(mode, &format!("write of regs/float failed: {e}"));
        return 1;
    }
    say(mode, &format!("read {n} zero bytes and wrote them back, as expected"));
    0
}

fn sighandler_edge(mode: &str) -> i32 {
    const PAGE: usize = 4096;
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        say(mode, "setup: fork failed");
        return 2;
    }
    if pid == 0 {
        // Child: exit codes 10+ are setup failures.
        let code = (|| -> i32 {
            let thr = unsafe { redox_cur_thrfd_v0() };
            let Ok(sh) = dup(thr, b"sighandler") else { return 10 };
            let mut data = syscall::SetSighandlerData::default();
            if syscall::read(sh, &mut data).is_err() {
                return 11;
            }
            let page = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    PAGE,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if page == libc::MAP_FAILED {
                return 12;
            }
            // The kernel needs allocated pages: touch it.
            unsafe { std::ptr::write_bytes(page as *mut u8, 0, PAGE) };
            data.proc_control_addr = page as usize;
            data.thread_control_addr =
                page as usize + PAGE - std::mem::size_of::<syscall::Sigcontrol>();
            if syscall::write(sh, &data).is_err() {
                return 13;
            }
            // Signals go through procmgr in user space; nanosleep is a
            // kernel path that reads the control page (syscall/time.rs).
            let ts = libc::timespec { tv_sec: 0, tv_nsec: 1_000_000 };
            unsafe { libc::nanosleep(&ts, std::ptr::null_mut()) };
            0
        })();
        unsafe { libc::_exit(code) };
    }
    let mut status = 0;
    if unsafe { libc::waitpid(pid, &mut status, 0) } != pid {
        say(mode, "waitpid failed");
        return 2;
    }
    if libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 {
        say(mode, "the child set the edge offset, slept and exited 0, as expected");
        0
    } else if libc::WIFEXITED(status) && libc::WEXITSTATUS(status) >= 10 {
        say(mode, &format!("setup in the child failed (exit {})", libc::WEXITSTATUS(status)));
        2
    } else {
        say(mode, &format!("unexpected child status {status:#x}"));
        1
    }
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let code = match mode.as_str() {
        "sendfd-empty" => sendfd_empty(&mode),
        "sendfd-huge" => sendfd_huge(&mode),
        "regs-float-new" => regs_float_new(&mode),
        "sighandler-edge" => sighandler_edge(&mode),
        _ => {
            eprintln!("usage: kerncheck sendfd-empty|sendfd-huge|regs-float-new|sighandler-edge");
            64
        }
    };
    exit(code);
}
