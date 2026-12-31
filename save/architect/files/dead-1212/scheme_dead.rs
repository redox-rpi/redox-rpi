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
            let code = scheme_dead_tester(mode, file);
            unsafe {
                libc::write(report[1], [code].as_ptr().cast(), 1);
                libc::_exit(0);
            }
        }
        unsafe {
            libc::close(file as i32);
            libc::close(report[1]);
        }
        // Take one request and never answer it.
        let mut sqe = [0u8; SQE_SIZE];
        let got = syscall::Error::demux(unsafe { redox_read_v1(sock, sqe.as_mut_ptr(), SQE_SIZE) });
        if got != Ok(SQE_SIZE) {
            say(mode, &format!("setup: the service read {got:?}, not one request"));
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

