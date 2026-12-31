import sys

p = "getty/src/main.rs"
s = open(p).read()


def rep(old, new):
    global s
    if s.count(old) != 1:
        sys.exit(f"found {s.count(old)} times: {old[:60]!r}")
    s = s.replace(old, new)


rep("use std::process::{Child, Command};\nuse std::str;\n",
    "use std::process::Command;\nuse std::str;\nuse std::sync::Arc;\nuse std::sync::atomic::{AtomicBool, Ordering};\n")
rep("const MASTER: mio::Token = mio::Token(1);\n",
    "const MASTER: mio::Token = mio::Token(1);\n"
    "/// Woken when login has exited (redox-rpi#1732).\n"
    "const LOGIN_EXITED: mio::Token = mio::Token(2);\n")
rep("pub fn handle(event_queue: &mut mio::Poll, tty: &mut File, master: &mut File, process: &mut Child) {",
    "pub fn handle(event_queue: &mut mio::Poll, tty: &mut File, master: &mut File, exited: &AtomicBool) {")
rep("let mut events = mio::Events::with_capacity(2);", "let mut events = mio::Events::with_capacity(3);")
rep("""        match process.try_wait() {
            Ok(status) => match status {
                Some(_code) => break 'events,
                None => (),
            },
            Err(err) => match err.kind() {
                ErrorKind::WouldBlock => (),
                _ => panic!("getty: failed to wait on child: {:?}", err),
            },
        }
    }

    let _ = process.kill();
    process.wait().expect("getty: failed to wait on login");
}
""", """        // The PTY gives no event when login exits, so the check used to
        // run only after some output: an exit right after its last output
        // left getty waiting for good (redox-rpi#1732). The waiter thread
        // wakes the queue instead. Show what login wrote last, then return.
        if exited.load(Ordering::Acquire) {
            handle_event(MASTER);
            break 'events;
        }
    }
}
""")
rep("""    let mut event_queue = mio::Poll::new().expect("getty: failed to open event queue");
""", """    let mut event_queue = mio::Poll::new().expect("getty: failed to open event queue");
    let waker = Arc::new(
        mio::Waker::new(event_queue.registry(), LOGIN_EXITED)
            .expect("getty: failed to create waker"),
    );
""")
rep("""            Ok(mut process) => {
                handle(&mut event_queue, tty, &mut master, &mut process);
            }
""", """            Ok(mut process) => {
                // Wait for login in its own thread and wake the event queue
                // when it exits (redox-rpi#1732).
                let exited = Arc::new(AtomicBool::new(false));
                let waiter = {
                    let (exited, waker) = (exited.clone(), waker.clone());
                    std::thread::spawn(move || {
                        let _ = process.wait();
                        exited.store(true, Ordering::Release);
                        let _ = waker.wake();
                    })
                };
                handle(&mut event_queue, tty, &mut master, &exited);
                let _ = waiter.join();
            }
""")
open(p, "w").write(s)
print("ok")
