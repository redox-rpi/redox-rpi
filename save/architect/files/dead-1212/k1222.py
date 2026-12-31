import sys


def edit(path, reps):
    s = open(path).read()
    for old, new in reps:
        if s.count(old) != 1:
            sys.exit(f"{path}: found {s.count(old)} times: {old[:80]!r}")
        s = s.replace(old, new)
    open(path, "w").write(s)
    print("ok", path)


edit("src/event.rs", [
    ("""use alloc::sync::Arc;
""", """use alloc::{sync::Arc, vec::Vec};
"""),
    ("""use syscall::{data::GlobalSchemes, EAGAIN, EINTR};""",
     """use syscall::{data::GlobalSchemes, EAGAIN, EINTR, ENODEV};"""),
    ("""            let (scheme, number) = {
                let description = file.description.read(token.token());
                // TODO: possibly slower than needed
                (
                    description.scheme_ref.upgrade()?.scheme_id(),
                    description.number,
                )
            };
""", """            let gone = |err: &Error| err.errno == ENODEV;
            let found = {
                let description = file.description.read(token.token());
                // TODO: possibly slower than needed
                description
                    .scheme_ref
                    .upgrade()
                    .map(|scheme| (scheme.scheme_id(), description.number))
            };
            let (scheme, number) = match found {
                Ok(found) => found,
                // The service of the file is gone (redox-rpi#1222).
                Err(err) if gone(&err) => {
                    self.file_gone(event, token);
                    continue;
                }
                Err(err) => return Err(err),
            };
"""),
    ("""            let flags = sync(RegKey { scheme, number }, token)?;
            if !flags.is_empty() {
                trigger(scheme, number, flags, token);
            }
        }

        Ok(events.len())
    }
""", """            let flags = match sync(RegKey { scheme, number }, token) {
                Ok(flags) => flags,
                // The service ended: no event will ever come from it, so do
                // not keep the registration (redox-rpi#1222).
                Err(err) if gone(&err) => {
                    register(
                        RegKey { scheme, number },
                        QueueKey {
                            queue: self.id,
                            id: event.id,
                            data: event.data,
                        },
                        EventFlags::empty(),
                        token,
                    );
                    self.file_gone(event, token);
                    continue;
                }
                Err(err) => return Err(err),
            };
            if !flags.is_empty() {
                trigger(scheme, number, flags, token);
            }
        }

        Ok(events.len())
    }

    /// A file whose service is gone was registered: report it as hung up
    /// at once, as for a pipe whose writer is gone, instead of failing the
    /// registration with ENODEV. A program in `poll()` sees POLLHUP for that
    /// file (redox-rpi#1222). Removing a registration needs nothing.
    fn file_gone(&self, event: &Event, token: &mut CleanLockToken) {
        if event.flags.is_empty() {
            return;
        }
        self.queue.send(
            Event {
                id: event.id,
                flags: EventFlags::EVENT_HUP | EventFlags::EVENT_ERR,
                data: event.data,
            },
            token,
        );
        // Queues that wait on this queue.
        trigger(
            GlobalSchemes::Event.scheme_id(),
            self.id.into(),
            EventFlags::EVENT_READ,
            token,
        );
    }
"""),
    ("""pub fn get_event_stat(""", """/// The service of `scheme` ended (redox-rpi#1222): wake every queue that
/// waits on one of its files with EVENT_HUP and EVENT_ERR (both always
/// delivered), so a program in `poll()` sees POLLHUP, and drop those
/// registrations, as no event will come from the service any more.
pub fn scheme_gone(scheme: SchemeId, token: &mut CleanLockToken) {
    let numbers: Vec<usize> = REGISTRY
        .read(token.token())
        .keys()
        .filter(|key| key.scheme == scheme)
        .map(|key| key.number)
        .collect();
    for number in numbers {
        trigger(
            scheme,
            number,
            EventFlags::EVENT_HUP | EventFlags::EVENT_ERR,
            token,
        );
        unregister_file(scheme, number, token);
    }
}

pub fn get_event_stat("""),
])

edit("src/scheme/user.rs", [
    ("""        for fd in to_close
            .into_iter()
            .filter_map(Arc::into_inner)
            .map(RwLock::into_inner)
        {
            let _ = fd.try_close(token);
        }
    }

    pub fn into_drop(""", """        for fd in to_close
            .into_iter()
            .filter_map(Arc::into_inner)
            .map(RwLock::into_inner)
        {
            let _ = fd.try_close(token);
        }

        // Programs that wait for an event on a file of the service, in
        // poll() or on an event queue (redox-rpi#1222).
        event::scheme_gone(self.scheme_id, token);
    }

    pub fn into_drop("""),
])
