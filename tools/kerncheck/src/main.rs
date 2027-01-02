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
//! - `futex-fork` (redox-rpi#1196): a thread waits on a semaphore while
//!   another thread forks (also with exec); a waiter in the forked child at
//!   the same address; and waiters in another process through MAP_SHARED and
//!   `shm_open()` memory. Each must be woken within 2 s, 5 of 5 times. The
//!   wake-up after a fork was once lost (the futex was keyed by the physical
//!   page, which the fork's copy-on-write changed). Prints `FUTEX-FORK ...`.
//! - `kill-sleep` (redox-rpi#1201): 600 children that call `pause()`, each
//!   sent SIGKILL 0 to 3 ms after its fork; every one must end within 2 s. A
//!   kill that came before the child blocked once had no effect. Prints
//!   `KILL-SLEEP ...`.
//!
//!   Both were C programs that the regression set built with tcc, which the
//!   test images do not have; here they run in every test image.
//!
//! - `lent-unmap` (redox-rpi#1216, #1644): a service made here holds a
//!   `read()` of four pages while a thread of the caller unmaps them, 50
//!   times: every call ends and no page stays mapped in the caller (the
//!   kernel once panicked on the next call with "cannot add_ref to free
//!   frame"); then 50 times the thread makes them read-only instead: the
//!   pages stay unwritten; then 50 normal calls work. Prints `LENT ...`.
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

/// The report pipe of `scheme_dead_run`, for stage letters (see there).
static STAGE_FD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Sends one stage letter to the parent of `scheme_dead_run`.
fn stage(letter: u8) {
    let fd = STAGE_FD.load(std::sync::atomic::Ordering::Relaxed);
    if fd >= 0 {
        unsafe { libc::write(fd, [letter].as_ptr().cast(), 1) };
    }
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
    // Besides the result (a byte below 32), the service and the tester send
    // stage letters through `report`; when the result does not come, the
    // parent prints the letters it got, to show where the setup stopped.
    STAGE_FD.store(report[1], std::sync::atomic::Ordering::Relaxed);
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
        stage(b'S');
        let params = NewFdParams { offset: 0, number: 1, flags: syscall::O_RDWR, internal_flags: 0 };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                &params as *const NewFdParams as *const u8,
                std::mem::size_of::<NewFdParams>(),
            )
        };
        let file = dup(sock, bytes).unwrap_or_else(|e| fail(format!("setup: fd of the scheme: {e}")));
        stage(b'F');

        let tester = unsafe { libc::fork() };
        if tester == 0 {
            // Only the service holds the socket: when it dies, it is closed.
            unsafe { libc::close(sock as i32) };
            stage(b's');
            let code = run_tester(mode, file);
            unsafe {
                libc::write(report[1], [code].as_ptr().cast(), 1);
                libc::_exit(0);
            }
        }
        stage(b'T');
        // The service keeps its end of `report` for its stage letter R.
        unsafe { libc::close(file as i32) };
        // Take one request and never answer it, or answer them all.
        loop {
            let mut sqe = [0u8; SQE_SIZE];
            let got = syscall::Error::demux(unsafe { redox_read_v1(sock, sqe.as_mut_ptr(), SQE_SIZE) });
            if got != Ok(SQE_SIZE) {
                say(mode, &format!("setup: the service read {got:?}, not one request"));
                break;
            }
            stage(b'R');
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
    STAGE_FD.store(-1, std::sync::atomic::Ordering::Relaxed);
    let mut code = [2u8];
    let mut stages = String::new();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut got = false;
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now()).as_millis() as i32;
        let mut poll = libc::pollfd { fd: report[0], events: libc::POLLIN, revents: 0 };
        if left <= 0 || unsafe { libc::poll(&mut poll, 1, left) } != 1 {
            break;
        }
        let mut b = [0u8];
        if unsafe { libc::read(report[0], b.as_mut_ptr().cast(), 1) } != 1 {
            break;
        }
        if b[0] < 32 {
            code = b;
            got = true;
            break;
        }
        stages.push(b[0] as char);
    }
    unsafe { libc::close(report[0]) };
    unsafe {
        libc::kill(service, libc::SIGKILL);
        libc::waitpid(service, std::ptr::null_mut(), 0);
    }
    if !got {
        say(mode, &format!("setup: no result from the tester within 30 s (stages: {stages:?})"));
        return 2;
    }
    code[0] as i32
}

/// The calling side of `scheme_dead`, a child of the service.
fn scheme_dead_tester(mode: &str, file: usize) -> u8 {
    let service = unsafe { libc::getppid() };
    let taken = dead_caller(mode, "call the service took (fsync)", || unsafe { redox_fsync_v1(file) });
    stage(b'a');
    // The service takes the request when it runs; give it time.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let payload = vec![7u8; 8192];
    let queued = dead_caller(mode, "queued call (write, 8 KiB)", || unsafe {
        redox_write_v1(file, payload.as_ptr(), payload.len())
    });
    stage(b'q');
    std::thread::sleep(std::time::Duration::from_millis(300));
    unsafe { libc::kill(service, libc::SIGKILL) };
    stage(b'k');
    let mut ok = dead_collect(mode, &[("call the service took", taken), ("queued call", queued)], 3000);
    stage(b'c');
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

/// `kill-sleep` (#1201): every child killed about when it blocks in pause()
/// must end. Prints the line the regression set reads.
fn kill_sleep(mode: &str) -> i32 {
    let (mut n, mut lost, mut refused) = (0, 0, 0);
    while n < 600 && lost < 5 {
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            unsafe {
                libc::pause();
                libc::_exit(0);
            }
        }
        let delay = (n % 60) * 50;
        if delay > 0 {
            unsafe { libc::usleep(delay) };
        }
        if unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
            refused += 1;
            while unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
                unsafe { libc::usleep(50) };
            }
        }
        let mut status = 0;
        let mut ended = false;
        for w in 0..2000 {
            if unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } == pid {
                ended = true;
                break;
            }
            unsafe { libc::usleep(if w < 100 { 100 } else { 1000 }) };
        }
        if !ended {
            // A second SIGKILL finds the child asleep and ends it.
            lost += 1;
            unsafe {
                libc::kill(pid, libc::SIGKILL);
                libc::waitpid(pid, &mut status, 0);
            }
        }
        n += 1;
    }
    println!("KILL-SLEEP n={n} lost={lost} refused={refused}");
    say(mode, &format!("{n} children killed 0-3 ms after fork: {lost} kills without effect, {refused} refused"));
    if n == 600 && lost == 0 && refused == 0 { 0 } else { 1 }
}

/// The semaphore of `futex-fork` and a word in the same page: the parent
/// writes `pid` after the fork, which copies the page (copy on write).
#[repr(C)]
struct FutexPage {
    sem: libc::sem_t,
    pid: libc::pid_t,
}

static mut FUTEX_PAGE: std::mem::MaybeUninit<FutexPage> = std::mem::MaybeUninit::uninit();

fn futex_page() -> *mut FutexPage {
    std::ptr::addr_of_mut!(FUTEX_PAGE).cast()
}

fn mono_secs() -> f64 {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 / 1e9
}

/// Waits on `sem` for up to 3 s; true when it was posted within 2 s.
fn futex_take(sem: *mut libc::sem_t) -> bool {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &mut t) };
    t.tv_sec += 3;
    let start = mono_secs();
    let r = unsafe { libc::sem_timedwait(sem, &t) };
    r == 0 && mono_secs() - start < 2.0
}

fn futex_waiter(sem: *mut libc::sem_t) -> std::thread::JoinHandle<bool> {
    let addr = sem as usize;
    std::thread::spawn(move || futex_take(addr as *mut libc::sem_t))
}

fn ms(n: u64) {
    std::thread::sleep(std::time::Duration::from_millis(n));
}

/// A thread waits; this one forks (mode 1), also with exec (mode 2), or not
/// (mode 0), then posts.
fn futex_private(mode: u8) -> bool {
    let page = futex_page();
    let sem = unsafe { std::ptr::addr_of_mut!((*page).sem) };
    unsafe {
        (*page).pid = 0;
        libc::sem_init(sem, 0, 0);
    }
    let waiter = futex_waiter(sem);
    ms(200);
    if mode != 0 {
        let pid = unsafe { libc::fork() };
        unsafe { (*page).pid = pid };
        if pid == 0 {
            if mode == 2 {
                let exe = std::env::current_exe()
                    .ok()
                    .and_then(|p| std::ffi::CString::new(p.into_os_string().into_encoded_bytes()).ok())
                    .unwrap_or_else(|| c"/usr/bin/kerncheck".to_owned());
                let arg = c"futex-fork-child";
                let argv = [exe.as_ptr(), arg.as_ptr(), std::ptr::null()];
                unsafe { libc::execv(exe.as_ptr(), argv.as_ptr()) };
            }
            ms(1000);
            unsafe { libc::_exit(0) };
        }
    }
    ms(200);
    unsafe { libc::sem_post(sem) };
    let woken = waiter.join().unwrap_or(false);
    let pid = unsafe { (*page).pid };
    if pid > 0 {
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
    }
    woken
}

/// The child of a fork has the same semaphore at the same address, where a
/// thread of the parent waits too: each is woken by its own process.
fn futex_child() -> bool {
    let page = futex_page();
    let sem = unsafe { std::ptr::addr_of_mut!((*page).sem) };
    unsafe { libc::sem_init(sem, 0, 0) };
    let waiter = futex_waiter(sem);
    ms(200);
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        let ok = futex_private(0);
        unsafe { libc::_exit(if ok { 0 } else { 1 }) };
    }
    let mut status = 1;
    unsafe {
        libc::waitpid(pid, &mut status, 0);
        libc::sem_post(sem);
    }
    let woken = waiter.join().unwrap_or(false);
    status == 0 && woken
}

/// Two processes, one shared page: anonymous, or `shm_open` mapped by each.
fn futex_shared(file: bool) -> bool {
    let name = c"/regr-futex";
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    let mut fd = -1;
    if file {
        fd = unsafe { libc::shm_open(name.as_ptr(), libc::O_RDWR | libc::O_CREAT, 0o600) };
        if fd < 0 || unsafe { libc::ftruncate(fd, 4096) } != 0 {
            return false;
        }
    }
    let flags = libc::MAP_SHARED | if file { 0 } else { libc::MAP_ANONYMOUS };
    let mut map = unsafe { libc::mmap(std::ptr::null_mut(), 4096, rw, flags, fd, 0) };
    if map == libc::MAP_FAILED {
        return false;
    }
    unsafe { libc::sem_init(map.cast(), 1, 0) };
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        if file {
            // Another address in the child.
            unsafe {
                libc::mmap(std::ptr::null_mut(), 65536, rw, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
                let fd2 = libc::shm_open(name.as_ptr(), libc::O_RDWR, 0o600);
                map = libc::mmap(std::ptr::null_mut(), 4096, rw, libc::MAP_SHARED, fd2, 0);
                if map == libc::MAP_FAILED {
                    libc::_exit(2);
                }
            }
        }
        let ok = futex_take(map.cast());
        unsafe { libc::_exit(if ok { 0 } else { 1 }) };
    }
    ms(400);
    let mut status = 1;
    unsafe {
        libc::sem_post(map.cast());
        libc::waitpid(pid, &mut status, 0);
        libc::munmap(map, 4096);
        if file {
            libc::close(fd);
            libc::shm_unlink(name.as_ptr());
        }
    }
    status == 0
}

/// `futex-fork` (#1196). Prints the line the regression set reads.
fn futex_fork(mode: &str) -> i32 {
    let mut n = [0u32; 6];
    for _ in 0..5 {
        for m in 0..3u8 {
            n[m as usize] += u32::from(futex_private(m));
        }
        n[3] += u32::from(futex_child());
        n[4] += u32::from(futex_shared(false));
        n[5] += u32::from(futex_shared(true));
    }
    println!(
        "FUTEX-FORK none={} fork={} exec={} child={} shared={} shm={}",
        n[0], n[1], n[2], n[3], n[4], n[5]
    );
    let ok = n.iter().all(|&x| x == 5);
    say(mode, if ok { "every waiter was woken in time" } else { "FAIL: a waiter was not woken in time" });
    if ok { 0 } else { 1 }
}

/// `lent-unmap` (#1216, #1644). This process creates the scheme and serves
/// it (the kernel wakes the context that created the socket); a child makes
/// the calls. Prints the lines the regression set reads.
fn lent_unmap(mode: &str) -> i32 {
    const LEN: usize = 16384;
    let (mut a, mut b, mut t) = ([0i32; 2], [0i32; 2], [0i32; 2]);
    unsafe {
        if libc::pipe(a.as_mut_ptr()) != 0 || libc::pipe(b.as_mut_ptr()) != 0 || libc::pipe(t.as_mut_ptr()) != 0 {
            say(mode, "setup: pipe failed");
            return 2;
        }
    }
    use std::os::fd::IntoRawFd;
    let cap = match std::fs::File::open("/scheme/namespace/scheme-creation-cap") {
        Ok(f) => f.into_raw_fd() as usize,
        Err(e) => {
            say(mode, &format!("setup: scheme-creation-cap: {e}"));
            return 2;
        }
    };
    let sock = dup(cap, b"create-scheme");
    unsafe { libc::close(cap as i32) };
    // NewFdParams, all zero.
    let file = sock.and_then(|s| dup(s, &[0u8; 32]).map(|f| (s, f)));
    let (sock, file) = match file {
        Ok(sf) => sf,
        Err(e) => {
            say(mode, &format!("setup: scheme: {e}"));
            return 2;
        }
    };
    let caller = unsafe { libc::fork() };
    if caller == 0 {
        unsafe {
            libc::close(sock as i32);
            libc::close(a[1]);
            libc::alarm(30);
        }
        let ok = lent_caller(file, LEN, a[0], b, t);
        let _ = std::io::stdout().flush();
        unsafe { libc::_exit(if ok { 0 } else { 1 }) };
    }
    unsafe {
        libc::close(file as i32);
        libc::close(a[0]);
        libc::close(b[1]);
    }
    // Serve until the caller closes its file. A read (opcode 5) first lets
    // the caller's thread act, then fills the lent buffer.
    loop {
        let mut q = [0u8; 64];
        if syscall::Error::demux(unsafe { redox_read_v1(sock, q.as_mut_ptr(), q.len()) }) != Ok(64) {
            break;
        }
        if q[0] == 27 || q[0] == 3 {
            break;
        }
        if q[1] & 1 != 0 {
            continue;
        }
        let mut r = [0u8; 16];
        r[4..8].copy_from_slice(&q[4..8]);
        let mut v = 0u64;
        if q[0] == 5 {
            let m = u64::from_ne_bytes(q[16..24].try_into().unwrap()) as usize as *mut u8;
            v = u64::from_ne_bytes(q[24..32].try_into().unwrap());
            let mut c = [0u8];
            unsafe {
                libc::write(a[1], c.as_ptr().cast(), 1);
                libc::read(b[0], c.as_mut_ptr().cast(), 1);
                std::ptr::write_bytes(m, 85, v as usize);
            }
        }
        r[8..16].copy_from_slice(&v.to_ne_bytes());
        unsafe { redox_write_v1(sock, r.as_ptr(), r.len()) };
    }
    let mut status = -1;
    unsafe { libc::waitpid(caller, &mut status, 0) };
    println!("LENT done {status}");
    let ok = status == 0;
    say(mode, if ok { "every call ended, nothing stayed mapped or was written" } else { "FAIL: see the LENT lines" });
    if ok { 0 } else { 1 }
}

/// The calling side of `lent_unmap`: 50 calls whose payload a thread unmaps,
/// 50 whose payload it makes read-only, 50 normal calls. True when all
/// counts are as they should be.
fn lent_caller(file: usize, len: usize, a0: i32, b: [i32; 2], t: [i32; 2]) -> bool {
    let b1 = b[1];
    let mut all_ok = true;
    let call = |p: *mut u8| syscall::Error::demux(unsafe { redox_read_v1(file, p, len) });
    let map = || unsafe {
        libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0)
    };
    for readonly in [false, true] {
        let (mut bad, mut left) = (0, 0);
        let mut leftover = None;
        for _ in 0..50 {
            let p = map();
            if p == libc::MAP_FAILED {
                bad += 1;
                continue;
            }
            let addr = p as usize;
            let thread = std::thread::spawn(move || {
                let mut c = [0u8];
                unsafe {
                    libc::read(a0, c.as_mut_ptr().cast(), 1);
                    if readonly {
                        libc::mprotect(addr as *mut libc::c_void, len, libc::PROT_READ);
                    } else {
                        libc::munmap(addr as *mut libc::c_void, len);
                    }
                    libc::write(b1, c.as_ptr().cast(), 1);
                }
            });
            let r = call(p.cast());
            let _ = thread.join();
            if !matches!(r, Ok(n) if n == len) && !matches!(r, Err(ref e) if e.errno == syscall::EFAULT) {
                bad += 1;
            }
            if readonly {
                let page = unsafe { std::slice::from_raw_parts(p as *const u8, len) };
                if page.iter().any(|&x| x != 0) {
                    left += 1;
                }
                unsafe { libc::munmap(p, len) };
            } else {
                // A write from a page that is no longer mapped fails.
                let mut here = 0;
                for k in 0..len / 4096 {
                    let mut c = [0u8];
                    if unsafe { libc::write(t[1], (addr + k * 4096) as *const libc::c_void, 1) } == 1 {
                        unsafe { libc::read(t[0], c.as_mut_ptr().cast(), 1) };
                        here += 1;
                    }
                }
                left += here;
                if here > 0 {
                    leftover = Some(addr);
                }
            }
        }
        if let Some(addr) = leftover {
            // A page that stayed mapped is lent once more. The kernel
            // panicked here once ("cannot add_ref to free frame", #1216); on
            // a kernel without the fix the call now fails, since no grant is
            // behind the page.
            let mut c = [0u8];
            unsafe { libc::write(b1, c.as_ptr().cast(), 1) };
            if call(addr as *mut u8).is_ok() {
                unsafe { libc::read(a0, c.as_mut_ptr().cast(), 1) };
            } else {
                // The service never got the call: take back the byte.
                unsafe { libc::read(b[0], c.as_mut_ptr().cast(), 1) };
                bad += 1;
            }
        }
        all_ok &= bad == 0 && left == 0;
        if readonly {
            println!("LENT readonly calls=50 bad={bad} written={left}");
        } else {
            println!("LENT unmapped calls=50 bad={bad} pages-left={left}");
        }
        let _ = std::io::stdout().flush();
    }
    let mut bad = 0;
    for _ in 0..50 {
        let p = map();
        if p == libc::MAP_FAILED {
            bad += 1;
            continue;
        }
        let mut c = [0u8];
        unsafe { libc::write(b1, c.as_ptr().cast(), 1) };
        let r = call(p.cast());
        unsafe { libc::read(a0, c.as_mut_ptr().cast(), 1) };
        let page = unsafe { std::slice::from_raw_parts(p as *const u8, len) };
        if r != Ok(len) || page[0] != 85 || page[len - 1] != 85 {
            bad += 1;
        }
        unsafe { libc::munmap(p, len) };
    }
    println!("LENT normal calls=50 bad={bad}");
    all_ok && bad == 0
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
        "kill-sleep" => kill_sleep(&mode),
        "futex-fork" => futex_fork(&mode),
        // The program `futex-fork` starts with exec.
        "futex-fork-child" => {
            ms(1000);
            0
        }
        "lent-unmap" => lent_unmap(&mode),
        "orphan-reap" => {
            let rounds = std::env::args().nth(2).and_then(|r| r.parse().ok()).unwrap_or(25);
            orphan_reap(&mode, rounds)
        }
        _ => {
            eprintln!("usage: kerncheck sendfd-empty|sendfd-huge|regs-float-new|sighandler-edge|scheme-dead|scheme-dead-poll|orphan-reap [rounds]|futex-fork|kill-sleep|lent-unmap");
            64
        }
    };
    exit(code);
}
