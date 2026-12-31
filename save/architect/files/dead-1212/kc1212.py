import sys

p = "tools/kerncheck/src/main.rs"
s = open(p).read()


def rep(old, new):
    global s
    if s.count(old) != 1:
        sys.exit(f"found {s.count(old)} times: {old[:70]!r}")
    s = s.replace(old, new)


rep("""//!   control page in the kernel). The kernel's `sigcontrol_raw` assert
//!   (`off + size < PAGE_SIZE`) panicked. Expected: the child exits 0.
//!
""", """//!   control page in the kernel). The kernel's `sigcontrol_raw` assert
//!   (`off + size < PAGE_SIZE`) panicked. Expected: the child exits 0.
//! - `scheme-dead` (redox-rpi#1212): not a panic but a hang. A service of its
//!   own (a child with a scheme socket) takes one call (`fsync`) and never
//!   answers it; a second call (`write`, with a payload) waits in its queue.
//!   Then the service is SIGKILLed. The callers waited for good, and a new
//!   call (`read`, with a payload) gave ESRCH. Expected: all three get
//!   ENODEV within 3 s. A caller still waiting is killed and reported.
//!
""")
rep("""    /// relibc: this process's proc handle.
    fn redox_cur_procfd_v0() -> usize;
}
""", """    /// relibc: this process's proc handle.
    fn redox_cur_procfd_v0() -> usize;
    /// relibc: read, write and fsync, as error-muxed results.
    fn redox_read_v1(fd: usize, buf: *mut u8, len: usize) -> usize;
    fn redox_write_v1(fd: usize, buf: *const u8, len: usize) -> usize;
    fn redox_fsync_v1(fd: usize) -> usize;
}
""")
rep("""fn main() {""", r'''/// One call of `scheme_dead` in its own process: prints what it got and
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
    // The layout the kernel reads for a new fd of a scheme (`NewFdParams`).
    #[repr(C)]
    struct NewFdParams {
        offset: u64,
        number: usize,
        flags: usize,
        internal_flags: u8,
    }
    const SQE_SIZE: usize = 64;

    use std::os::fd::IntoRawFd;
    let cap = match std::fs::File::open("/scheme/namespace/scheme-creation-cap") {
        Ok(f) => f.into_raw_fd() as usize,
        Err(e) => {
            say(mode, &format!("setup: scheme-creation-cap: {e}"));
            return 2;
        }
    };
    let sock = match dup(cap, b"create-scheme") {
        Ok(fd) => fd,
        Err(e) => {
            say(mode, &format!("setup: create-scheme: {e}"));
            return 2;
        }
    };
    let params = NewFdParams { offset: 0, number: 1, flags: syscall::O_RDWR, internal_flags: 0 };
    let bytes = unsafe {
        std::slice::from_raw_parts(
            &params as *const NewFdParams as *const u8,
            std::mem::size_of::<NewFdParams>(),
        )
    };
    let file = match dup(sock, bytes) {
        Ok(fd) => fd,
        Err(e) => {
            say(mode, &format!("setup: fd of the scheme: {e}"));
            return 2;
        }
    };
    let mut pipe = [0; 2];
    if unsafe { libc::pipe(pipe.as_mut_ptr()) } != 0 {
        say(mode, "setup: pipe failed");
        return 2;
    }

    // The service: takes one request, says so, and never answers.
    let service = unsafe { libc::fork() };
    if service == 0 {
        unsafe {
            libc::close(file as i32);
            libc::close(pipe[0]);
        }
        let mut sqe = [0u8; SQE_SIZE];
        let got = syscall::Error::demux(unsafe { redox_read_v1(sock, sqe.as_mut_ptr(), SQE_SIZE) });
        let byte = [u8::from(got == Ok(SQE_SIZE))];
        unsafe { libc::write(pipe[1], byte.as_ptr().cast(), 1) };
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    // Only the service holds the socket now: when it dies, it is closed.
    unsafe {
        libc::close(sock as i32);
        libc::close(cap as i32);
        libc::close(pipe[1]);
    }

    let taken = dead_caller(mode, "call the service took (fsync)", || unsafe { redox_fsync_v1(file) });
    let mut byte = [0u8];
    let mut poll = libc::pollfd { fd: pipe[0], events: libc::POLLIN, revents: 0 };
    let ready = unsafe { libc::poll(&mut poll, 1, 5000) } == 1
        && unsafe { libc::read(pipe[0], byte.as_mut_ptr().cast(), 1) } == 1
        && byte[0] == 1;
    if !ready {
        say(mode, "setup: the service did not take the first call within 5 s");
        unsafe {
            libc::kill(service, libc::SIGKILL);
            libc::kill(taken, libc::SIGKILL);
        }
        return 2;
    }
    let payload = vec![7u8; 8192];
    let queued = dead_caller(mode, "queued call (write, 8 KiB)", || unsafe {
        redox_write_v1(file, payload.as_ptr(), payload.len())
    });
    std::thread::sleep(std::time::Duration::from_millis(300));

    let mut status = 0;
    unsafe {
        libc::kill(service, libc::SIGKILL);
        libc::waitpid(service, &mut status, 0);
    }
    let mut ok = dead_collect(mode, &[("call the service took", taken), ("queued call", queued)], 3000);
    let mut buf = vec![0u8; 8192];
    let new = dead_caller(mode, "new call (read, 8 KiB)", || unsafe {
        redox_read_v1(file, buf.as_mut_ptr(), buf.len())
    });
    ok &= dead_collect(mode, &[("new call", new)], 3000);
    say(mode, if ok { "all three got ENODEV" } else { "FAIL: not all three got ENODEV" });
    if ok { 0 } else { 1 }
}

fn main() {''')
rep('''        "sighandler-edge" => sighandler_edge(&mode),
        _ => {
            eprintln!("usage: kerncheck sendfd-empty|sendfd-huge|regs-float-new|sighandler-edge");''',
    '''        "sighandler-edge" => sighandler_edge(&mode),
        "scheme-dead" => scheme_dead(&mode),
        _ => {
            eprintln!("usage: kerncheck sendfd-empty|sendfd-huge|regs-float-new|sighandler-edge|scheme-dead");''')
open(p, "w").write(s)

p = "scripts/regression-set.py"
s = open(p).read()
rep('''KERNCHECK_MODES = ("sendfd-empty", "sendfd-huge", "regs-float-new", "sighandler-edge")''',
    '''KERNCHECK_MODES = ("sendfd-empty", "sendfd-huge", "regs-float-new", "sighandler-edge",
                   "scheme-dead")''')
open(p, "w").write(s)
print("ok")
