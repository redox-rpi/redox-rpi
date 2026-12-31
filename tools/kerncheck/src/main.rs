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
//! - `scheme-dead` (redox-rpi#1212): not a panic but a hang. A service of its
//!   own (a child with a scheme socket) takes one call (`fsync`) and never
//!   answers it; a second call (`write`, with a payload) waits in its queue.
//!   Then the service is SIGKILLed. The callers waited for good, and a new
//!   call (`read`, with a payload) gave ESRCH. Expected: all three get
//!   ENODEV within 3 s. A caller still waiting is killed and reported.
//! - `scheme-dead-poll` (redox-rpi#1222): a hang too. A service of its own
//!   answers every request (the `poll()` registration too) and is SIGKILLed
//!   1 s after a `poll()` for POLLIN on its file began; a second `poll()`
//!   starts after it ended. The first `poll()` waited into its timeout (the
//!   second already gets POLLHUP with kernel 0105). Expected: both return 1
//!   with POLLHUP or POLLERR, the first within 2.5 s of its start, the second
//!   within 1 s.
//!
//! - `orphan-reap [rounds]` (redox-rpi#1221): not a kernel call but the
//!   process manager. Each round, a parent forks four children and exits
//!   without waiting for them: (a) the children end after it (they become
//!   init's), (b) they end before it (their exit statuses were the parent's).
//!   Then nobody collected them: procmgr kept each for good (about 4.7 KB).
//!   Expected: 1 s after the last round, `kill(pid, 0)` gives ESRCH for
//!   every one of them (init collected it). Prints free memory before and
//!   after each case; (c) is the control, a parent that waits. 25 rounds
//!   per case unless given.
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
    /// relibc: read, write and fsync, as error-muxed results.
    fn redox_read_v1(fd: usize, buf: *mut u8, len: usize) -> usize;
    fn redox_write_v1(fd: usize, buf: *const u8, len: usize) -> usize;
    fn redox_fsync_v1(fd: usize) -> usize;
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

/// One call of `scheme_dead` in its own process: prints what it got and
/// exits 0 for ENODEV, 1 for anything else.
fn dead_caller(mode: &str, what: &str, call: impl FnOnce() -> usize) -> libc::pid_t {
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        let res = syscall::Error::demux(call());
        say(mode, &format!("{what}: {res:?}"));
        let ok = matches!(res, Err(ref e) if e.errno == syscall::ENODEV);
        unsafe { libc::_exit(if ok { 0 } else { 1 }) };
    }
    pid
}

/// Waits up to `ms` for each caller; kills and reports the ones still
/// waiting. Returns whether all of them got ENODEV.
fn dead_collect(mode: &str, callers: &[(&str, libc::pid_t)], ms: u64) -> bool {
    let mut ok = true;
    for &(what, pid) in callers {
        let mut status = 0;
        let mut done = false;
        for _ in 0..ms / 50 {
            if unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } == pid {
                done = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !done {
            say(mode, &format!("{what}: still waits after {ms} ms"));
            unsafe {
                libc::kill(pid, libc::SIGKILL);
                libc::waitpid(pid, &mut status, 0);
            }
            ok = false;
        } else if !(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0) {
            ok = false;
        }
    }
    ok
}

fn scheme_dead(mode: &str) -> i32 {
    scheme_dead_run(mode, false, scheme_dead_tester)
}

fn scheme_dead_poll(mode: &str) -> i32 {
    scheme_dead_run(mode, true, scheme_dead_poll_tester)
}

/// A service of its own for `scheme-dead` and `scheme-dead-poll`. With
/// `answer` false it takes one request and never answers; with `answer` true
/// it answers every request with 0 (an `fevent` too: nothing is ready).
/// `run_tester` runs in a child of the service with an fd of the scheme, kills
/// the service and returns the exit code.
fn scheme_dead_run(mode: &str, answer: bool, run_tester: fn(&str, usize) -> u8) -> i32 {
    // The layout the kernel reads for a new fd of a scheme (`NewFdParams`).
    #[repr(C)]
    struct NewFdParams {
        offset: u64,
        number: usize,
        flags: usize,
        internal_flags: u8,
    }
    const SQE_SIZE: usize = 64;

    // The kernel hands requests to, and wakes, the thread that created the
    // scheme socket. So the service creates it itself, and a child of the
    // service (the tester) makes the calls, kills the service and reports to
    // this process through `report`.
    let mut report = [0; 2];
    if unsafe { libc::pipe(report.as_mut_ptr()) } != 0 {
        say(mode, "setup: pipe failed");
        return 2;
    }
    let service = unsafe { libc::fork() };
    if service == 0 {
        unsafe { libc::close(report[0]) };
        let fail = |msg: String| -> ! {
            say(mode, &msg);
            unsafe { libc::write(report[1], [2u8].as_ptr().cast(), 1) };
            unsafe { libc::_exit(2) };
        };
        use std::os::fd::IntoRawFd;
        let cap = match std::fs::File::open("/scheme/namespace/scheme-creation-cap") {
            Ok(f) => f.into_raw_fd() as usize,
            Err(e) => fail(format!("setup: scheme-creation-cap: {e}")),
        };
        let sock = dup(cap, b"create-scheme").unwrap_or_else(|e| fail(format!("setup: create-scheme: {e}")));
        unsafe { libc::close(cap as i32) };
        let params = NewFdParams { offset: 0, number: 1, flags: syscall::O_RDWR, internal_flags: 0 };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                &params as *const NewFdParams as *const u8,
                std::mem::size_of::<NewFdParams>(),
            )
        };
        let file = dup(sock, bytes).unwrap_or_else(|e| fail(format!("setup: fd of the scheme: {e}")));

        let tester = unsafe { libc::fork() };
        if tester == 0 {
            // Only the service holds the socket: when it dies, it is closed.
            unsafe { libc::close(sock as i32) };
            let code = run_tester(mode, file);
            unsafe {
                libc::write(report[1], [code].as_ptr().cast(), 1);
                libc::_exit(0);
            }
        }
        unsafe {
            libc::close(file as i32);
            libc::close(report[1]);
        }
        // Take one request and never answer it, or answer them all.
        loop {
            let mut sqe = [0u8; SQE_SIZE];
            let got = syscall::Error::demux(unsafe { redox_read_v1(sock, sqe.as_mut_ptr(), SQE_SIZE) });
            if got != Ok(SQE_SIZE) {
                say(mode, &format!("setup: the service read {got:?}, not one request"));
                break;
            }
            if !answer {
                break;
            }
            // Sqe: opcode, flags (bit 0: one way, no answer), _, tag (u32 at 4).
            if sqe[1] & 1 == 0 {
                // Cqe: flags (RespondRegular = 0), 3 bytes, tag, result (u64).
                let mut cqe = [0u8; 16];
                cqe[4..8].copy_from_slice(&sqe[4..8]);
                let _ = unsafe { redox_write_v1(sock, cqe.as_ptr(), cqe.len()) };
            }
        }
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    unsafe { libc::close(report[1]) };
    let mut code = [2u8];
    let mut poll = libc::pollfd { fd: report[0], events: libc::POLLIN, revents: 0 };
    let got = unsafe { libc::poll(&mut poll, 1, 30_000) } == 1
        && unsafe { libc::read(report[0], code.as_mut_ptr().cast(), 1) } == 1;
    unsafe {
        libc::kill(service, libc::SIGKILL);
        libc::waitpid(service, std::ptr::null_mut(), 0);
    }
    if !got {
        say(mode, "setup: no result from the tester within 30 s");
        return 2;
    }
    code[0] as i32
}

/// The calling side of `scheme_dead`, a child of the service.
fn scheme_dead_tester(mode: &str, file: usize) -> u8 {
    let service = unsafe { libc::getppid() };
    let taken = dead_caller(mode, "call the service took (fsync)", || unsafe { redox_fsync_v1(file) });
    // The service takes the request when it runs; give it time.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let payload = vec![7u8; 8192];
    let queued = dead_caller(mode, "queued call (write, 8 KiB)", || unsafe {
        redox_write_v1(file, payload.as_ptr(), payload.len())
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    unsafe { libc::kill(service, libc::SIGKILL) };
    let mut ok = dead_collect(mode, &[("call the service took", taken), ("queued call", queued)], 3000);
    let mut buf = vec![0u8; 8192];
    let new = dead_caller(mode, "new call (read, 8 KiB)", || unsafe {
        redox_read_v1(file, buf.as_mut_ptr(), buf.len())
    });
    ok &= dead_collect(mode, &[("new call", new)], 3000);
    say(mode, if ok { "all three got ENODEV" } else { "FAIL: not all three got ENODEV" });
    u8::from(!ok)
}

/// One `poll()` for POLLIN on `file` in its own process, with `timeout_ms`.
/// Exits 0 when it returns 1 with POLLHUP or POLLERR within `max_ms`.
fn dead_poller(mode: &str, what: &str, file: usize, timeout_ms: i32, max_ms: u128) -> libc::pid_t {
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        let mut pfd = libc::pollfd { fd: file as i32, events: libc::POLLIN, revents: 0 };
        let t0 = std::time::Instant::now();
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        let err = std::io::Error::last_os_error();
        let ms = t0.elapsed().as_millis();
        let res = if rc < 0 {
            format!("rc=-1 ({err})")
        } else {
            format!("rc={rc} revents={:#x}", pfd.revents)
        };
        say(mode, &format!("{what}: {res} after {ms} ms"));
        let ok = rc == 1 && pfd.revents & (libc::POLLHUP | libc::POLLERR) != 0 && ms <= max_ms;
        unsafe { libc::_exit(if ok { 0 } else { 1 }) };
    }
    pid
}

/// The calling side of `scheme_dead_poll`, a child of the service.
fn scheme_dead_poll_tester(mode: &str, file: usize) -> u8 {
    let service = unsafe { libc::getppid() };
    // Waits in poll() while the service ends 1 s later.
    let before = dead_poller(mode, "poll() started before the service ended", file, 6000, 2500);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    unsafe { libc::kill(service, libc::SIGKILL) };
    let mut ok = dead_collect(mode, &[("poll() before", before)], 8000);
    let after = dead_poller(mode, "poll() started after the service ended", file, 3000, 1000);
    ok &= dead_collect(mode, &[("poll() after", after)], 5000);
    say(mode, if ok { "both poll() calls got POLLHUP" } else { "FAIL: not both poll() calls got POLLHUP" });
    u8::from(!ok)
}

/// Free memory in KiB, from the memory scheme (as `free` shows it).
fn free_kib() -> Option<u64> {
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let path = b"/scheme/memory\0";
    if unsafe { libc::statvfs(path.as_ptr().cast(), &mut st) } != 0 {
        return None;
    }
    Some(st.f_bfree as u64 * st.f_bsize as u64 / 1024)
}

/// One case of `orphan_reap`: `rounds` parents with four children each.
/// `case` 0: the children end after their parent; 1: before it, unwaited;
/// 2: the parent waits for them (control). Returns the pids of the
/// children nobody waited for (empty for the control).
fn orphan_round(case: u8, rounds: usize) -> Vec<libc::pid_t> {
    let mut pids = Vec::new();
    for _ in 0..rounds {
        let mut pipe = [0; 2];
        if unsafe { libc::pipe(pipe.as_mut_ptr()) } != 0 {
            break;
        }
        let parent = unsafe { libc::fork() };
        if parent == 0 {
            unsafe { libc::close(pipe[0]) };
            let mut kids = [0 as libc::pid_t; 4];
            for kid in kids.iter_mut() {
                let pid = unsafe { libc::fork() };
                if pid == 0 {
                    if case != 1 {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    unsafe { libc::_exit(0) };
                }
                *kid = pid;
            }
            match case {
                // Ended, not waited for: their statuses are this parent's.
                1 => std::thread::sleep(std::time::Duration::from_millis(100)),
                2 => {
                    for &kid in &kids {
                        unsafe { libc::waitpid(kid, std::ptr::null_mut(), 0) };
                    }
                }
                _ => {}
            }
            unsafe {
                libc::write(pipe[1], kids.as_ptr().cast(), std::mem::size_of_val(&kids));
                libc::_exit(0);
            }
        }
        unsafe { libc::close(pipe[1]) };
        let mut kids = [0 as libc::pid_t; 4];
        let n = unsafe { libc::read(pipe[0], kids.as_mut_ptr().cast(), std::mem::size_of_val(&kids)) };
        unsafe {
            libc::close(pipe[0]);
            libc::waitpid(parent, std::ptr::null_mut(), 0);
        }
        if case != 2 && n as usize == std::mem::size_of_val(&kids) {
            pids.extend_from_slice(&kids);
        }
    }
    pids
}

fn orphan_reap(mode: &str, rounds: usize) -> i32 {
    let names = ["children end after their parent", "children end before their parent, unwaited",
                 "control: the parent waits"];
    let mut ok = true;
    for case in 0..3u8 {
        let before = free_kib();
        let pids = orphan_round(case, rounds);
        // Every child has ended by now; give init the time to collect them.
        std::thread::sleep(std::time::Duration::from_millis(1000));
        let after = free_kib();
        let kept = pids
            .iter()
            .filter(|&&pid| unsafe { libc::kill(pid, 0) } == 0)
            .count();
        let mem = match (before, after) {
            (Some(b), Some(a)) => format!("free {b} -> {a} KiB ({:+} KiB)", a as i64 - b as i64),
            _ => "free memory n/a".to_string(),
        };
        if case == 2 {
            say(mode, &format!("{}: {rounds} rounds, {mem}", names[case as usize]));
        } else {
            say(mode, &format!("{}: {rounds} rounds, {kept} of {} children never collected, {mem}",
                               names[case as usize], pids.len()));
            ok &= kept == 0 && pids.len() == 4 * rounds;
        }
    }
    say(mode, if ok { "every orphan was collected" } else { "FAIL: orphans kept for good" });
    if ok { 0 } else { 1 }
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let code = match mode.as_str() {
        "sendfd-empty" => sendfd_empty(&mode),
        "sendfd-huge" => sendfd_huge(&mode),
        "regs-float-new" => regs_float_new(&mode),
        "sighandler-edge" => sighandler_edge(&mode),
        "scheme-dead" => scheme_dead(&mode),
        "scheme-dead-poll" => scheme_dead_poll(&mode),
        "orphan-reap" => {
            let rounds = std::env::args().nth(2).and_then(|r| r.parse().ok()).unwrap_or(25);
            orphan_reap(&mode, rounds)
        }
        _ => {
            eprintln!("usage: kerncheck sendfd-empty|sendfd-huge|regs-float-new|sighandler-edge|scheme-dead|scheme-dead-poll|orphan-reap [rounds]");
            64
        }
    };
    exit(code);
}
