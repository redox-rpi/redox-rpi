import sys

p = "tools/kerncheck/src/main.rs"
s = open(p).read()


def rep(o, n):
    global s
    if s.count(o) != 1:
        sys.exit(f"{s.count(o)}x {o[:70]!r}")
    s = s.replace(o, n)


rep("""fn scheme_dead(mode: &str) -> i32 {
    // The layout""", """fn scheme_dead(mode: &str) -> i32 {
    scheme_dead_run(mode, false, scheme_dead_tester)
}

fn scheme_dead_poll(mode: &str) -> i32 {
    scheme_dead_run(mode, true, scheme_dead_poll_tester)
}

/// A service of its own for `scheme-dead` and `scheme-dead-poll`. With
/// `answer` false it takes one request and never answers; with `answer` true
/// it answers every request with 0 (an `fevent` too: nothing is ready).
/// `tester` runs in a child of the service with an fd of the scheme, kills
/// the service and returns the exit code.
fn scheme_dead_run(mode: &str, answer: bool, tester: fn(&str, usize) -> u8) -> i32 {
    // The layout""")
rep("""            let code = scheme_dead_tester(mode, file);""",
    """            let code = tester(mode, file);""")
rep("""        // Take one request and never answer it.
        let mut sqe = [0u8; SQE_SIZE];
        let got = syscall::Error::demux(unsafe { redox_read_v1(sock, sqe.as_mut_ptr(), SQE_SIZE) });
        if got != Ok(SQE_SIZE) {
            say(mode, &format!("setup: the service read {got:?}, not one request"));
        }
        loop {""", """        // Take one request and never answer it, or answer them all.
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
        loop {""")
rep("""fn main() {""", r'''/// One `poll()` for POLLIN on `file` in its own process, with `timeout_ms`.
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

fn main() {''')
rep('''        "scheme-dead" => scheme_dead(&mode),''', '''        "scheme-dead" => scheme_dead(&mode),
        "scheme-dead-poll" => scheme_dead_poll(&mode),''')
rep('''sighandler-edge|scheme-dead");''', '''sighandler-edge|scheme-dead|scheme-dead-poll");''')
rep("""//!   ENODEV within 3 s. A caller still waiting is killed and reported.
""", """//!   ENODEV within 3 s. A caller still waiting is killed and reported.
//! - `scheme-dead-poll` (redox-rpi#1222): a hang too. A service of its own
//!   answers every request (the `poll()` registration too) and is SIGKILLed
//!   1 s after a `poll()` for POLLIN on its file began; a second `poll()`
//!   starts after it ended. The first `poll()` waited into its timeout, the
//!   second failed with ENODEV. Expected: both return 1 with POLLHUP or
//!   POLLERR, the first within 2.5 s of its start, the second within 1 s.
""")
open(p, "w").write(s)

p = "scripts/regression-set.py"
s = open(p).read()
rep('''KERNCHECK_MODES = ("sendfd-empty", "sendfd-huge", "regs-float-new", "sighandler-edge",
                   "scheme-dead")''', '''KERNCHECK_MODES = ("sendfd-empty", "sendfd-huge", "regs-float-new", "sighandler-edge",
                   "scheme-dead", "scheme-dead-poll")''')
rep("""                calls must all get ENODEV. A kerncheck that does not know a""",
    """                calls must all get ENODEV. scheme-dead-poll (#1222): a
                poll() started before and one started after such a service
                ended must both return POLLHUP. A kerncheck that does not know a""")
open(p, "w").write(s)

p = "patches/experiments/kerncheck/README.md"
s = open(p).read()
rep("""kerncheck scheme-dead; echo $?    # #1212: callers of a service that dies get ENODEV, 0 expected
```""", """kerncheck scheme-dead; echo $?    # #1212: callers of a service that dies get ENODEV, 0 expected
kerncheck scheme-dead-poll; echo $? # #1222: poll() on a file of a service that dies gets POLLHUP, 0 expected
```""")
rep("""caller still waiting is killed and reported. It needs root (it creates a
scheme).""", """caller still waiting is killed and reported. `scheme-dead-poll` does the
same for `poll()`: one started before the service is SIGKILLed and one
started after it must both return POLLHUP (or POLLERR). Both need root (they
create a scheme).""")
open(p, "w").write(s)
print("ok")
