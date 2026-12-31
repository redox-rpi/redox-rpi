import sys


def edit(path, reps):
    s = open(path).read()
    for old, new in reps:
        if s.count(old) != 1:
            sys.exit(f"{path}: found {s.count(old)} times: {old[:80]!r}")
        s = s.replace(old, new)
    open(path, "w").write(s)
    print("ok", path)


SCHEME_GONE = '''    /// The service closed its scheme socket: it ended, or it gave the scheme
    /// up. Answer every open call with ENODEV and wake its caller, taken by the
    /// service or still queued, so no caller waits for an answer that cannot
    /// come any more. A thread that waits for a page of the service is woken
    /// without one (its page fault fails). New calls fail at once, see
    /// `States::dead` (redox-rpi#1212).
    pub fn scheme_gone(&self, token: &mut CleanLockToken) {
        let mut to_close: Vec<Arc<LockedFileDescription>> = Vec::new();
        let mut callee_spans: Vec<PageSpan> = Vec::new();
        {
            let mut states_lock = self.states.lock(token.token());
            let (states, mut lock_token) = states_lock.token_split();
            // Under the lock of the call table: a call that comes after this
            // sees `dead` and is never queued.
            states.dead = true;
            states.sqes.clear();
            let tags: Vec<usize> = states.states.iter().map(|(tag, _)| tag).collect();
            for tag in tags {
                let Some(o) = states.states.get_mut(tag) else {
                    continue;
                };
                match mem::replace(o, State::Placeholder) {
                    State::Waiting {
                        context,
                        fds,
                        callee_responsible,
                        ..
                    } => {
                        to_close.extend(fds);
                        if !callee_responsible.is_empty() {
                            callee_spans.push(callee_responsible);
                        }
                        match context.upgrade() {
                            Some(context) => {
                                *o = State::Responded(Response::Regular(
                                    Err(Error::new(ENODEV)),
                                    0,
                                    false,
                                ));
                                unblock_context(&context, &mut lock_token.token().downgrade());
                            }
                            // The caller is gone (SIGKILL): nobody collects it.
                            None => {
                                states.states.remove(tag);
                            }
                        }
                    }
                    State::Fmap(context) => {
                        states.states.remove(tag);
                        if let Some(context) = context.upgrade() {
                            let mut wake = (false, None);
                            {
                                let mut guard = context.write(lock_token.token());
                                if let Status::HardBlocked {
                                    reason: HardBlockedReason::AwaitingMmap { .. },
                                } = guard.status
                                {
                                    guard.status = Status::Runnable;
                                    wake = (true, guard.cpu_id);
                                }
                            }
                            if wake.0 {
                                wakeup_context(&context, wake.1, &mut lock_token.token().downgrade());
                            }
                        }
                    }
                    // Answered already: the caller collects it.
                    other => *o = other,
                }
            }
        }

        // Pages of callers that were SIGKILLed during the call are the
        // service's to unmap (see `respond`). Without its thread its address
        // space is gone, and the pages with it.
        if !callee_spans.is_empty()
            && let Some(service) = self.context.upgrade()
        {
            let addr_space = service.read(token.token()).addr_space().ok().cloned();
            if let Some(addr_space) = addr_space {
                for span in callee_spans {
                    if let Ok(res) = addr_space.munmap(span, true, token) {
                        handle_notify_files(res, token);
                    }
                }
            }
        }

        for fd in to_close
            .into_iter()
            .filter_map(Arc::into_inner)
            .map(RwLock::into_inner)
        {
            let _ = fd.try_close(token);
        }
    }

    pub fn into_drop(self, token: &mut CleanLockToken) {'''

edit("src/scheme/user.rs", [
    ("""struct States {
    sqes: VecDeque<Sqe>,
    states: Slab<State>,
    is_waiting: bool,
}""", """struct States {
    sqes: VecDeque<Sqe>,
    states: Slab<State>,
    is_waiting: bool,
    /// The service closed its scheme socket: every call fails with ENODEV
    /// (redox-rpi#1212).
    dead: bool,
}"""),
    ("""                is_waiting: false,
            }),""", """                is_waiting: false,
                dead: false,
            }),"""),
    ("""            unblock_context(&self.context.upgrade().ok_or(Error::new(ESRCH))?, token);""",
     """            unblock_context(&self.context.upgrade().ok_or(Error::new(ENODEV))?, token);"""),
    ("""            let mut states_guard = self.states.lock(token.token());
            let (states, mut token) = states_guard.token_split();
""", """            let mut states_guard = self.states.lock(token.token());
            let (states, mut token) = states_guard.token_split();

            // The service is gone: fail at once, nothing would answer
            // (redox-rpi#1212).
            if states.dead {
                return Err(Error::new(ENODEV));
            }
"""),
    ("""                                    &self.context.upgrade().ok_or(Error::new(ESRCH))?,""",
     """                                    &self.context.upgrade().ok_or(Error::new(ENODEV))?,"""),
    ("""                None => return Err(Error::new(ESRCH)),
            }
        };""", """                // The service's thread is gone (redox-rpi#1212).
                None => return Err(Error::new(ENODEV)),
            }
        };"""),
    ("""            let mut states = self.states.lock(token.token());
            let (states, mut token) = states.token_split();

            let tag = states""", """            let mut states = self.states.lock(token.token());
            let (states, mut token) = states.token_split();

            // The service is gone (redox-rpi#1212).
            if states.dead {
                return Err(Error::new(ENODEV));
            }

            let tag = states"""),
    ("""    pub fn into_drop(self, token: &mut CleanLockToken) {""", SCHEME_GONE),
])

edit("src/scheme/mod.rs", [
    ("""        assert!(scheme.is_some());
        if let Some(Handle::Scheme(KernelSchemes::User(user))) = scheme
            && let Some(user) = Arc::into_inner(user.inner)
        {
            user.into_drop(token);
        }""", """        assert!(scheme.is_some());
        if let Some(Handle::Scheme(KernelSchemes::User(user))) = scheme {
            // Callers may still wait for the service, holding a reference to
            // it: answer them (redox-rpi#1212).
            user.inner.scheme_gone(token);
            if let Some(user) = Arc::into_inner(user.inner) {
                user.into_drop(token);
            }
        }"""),
])
