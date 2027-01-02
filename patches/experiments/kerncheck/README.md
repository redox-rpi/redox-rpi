# Experiment: kerncheck, calls that once panicked the kernel

Adds [`tools/kerncheck`](../../../tools/kerncheck) to the image (#673). Each
mode makes one system call that panicked the kernel; a fixed kernel returns
an error instead. The `kerncheck` check of `scripts/regression-set.py` runs
every mode, so a fixed panic cannot come back unseen.

```bash
scripts/build-image.sh --experiment kerncheck
```

On the target:

```text
kerncheck sendfd-empty; echo $?   # #1052: sendfd with no fds, 0 (EINVAL) expected
kerncheck sendfd-huge; echo $?    # #1056: sendfd with a 768 MiB fd list, 0 (EINVAL) expected
kerncheck regs-float-new; echo $? # #1055: regs/float of a thread that never ran, 0 expected
kerncheck sighandler-edge; echo $? # #1053: signal control at the end of its page, 0 expected
kerncheck scheme-dead; echo $?    # #1212: callers of a service that dies get ENODEV, 0 expected
kerncheck scheme-dead-poll; echo $? # #1222: poll() on a file of a service that dies gets POLLHUP, 0 expected
kerncheck orphan-reap; echo $?    # #1221: init collects every orphan, 0 expected
kerncheck futex-fork; echo $?     # #1196: futex waiters are woken after a fork, 0 expected
kerncheck kill-sleep; echo $?     # #1201: a SIGKILL as the child goes to sleep ends it, 0 expected
kerncheck lent-unmap; echo $?     # #1216, #1644: a lent payload unmapped or made read-only mid-call, 0 expected
```

`futex-fork` and `kill-sleep` were C programs that `scripts/regression-set.py`
built with tcc, which the test images do not have; the checks of the same
names now run these modes, and use tcc only on an older image without them.

`orphan-reap [rounds]` checks the process manager, not the kernel: per
round a parent forks four children and exits without waiting, once with
children that end after it and once with children that ended before it.
1 s after the last round, every child must be gone (`kill(pid, 0)` gives
ESRCH). It prints free memory before and after each case, with a parent
that waits as the control; `kerncheck orphan-reap 600` measures as in
#1221.

`scheme-dead` checks a hang, not a panic: a service of its own takes one
call and never answers, a second call waits in its queue, then the service
is SIGKILLed. Both callers and a new call must get ENODEV within 3 s; a
caller still waiting is killed and reported. `scheme-dead-poll` does the
same for `poll()`: one started before the service is SIGKILLed and one
started after it must both return POLLHUP (or POLLERR). Both need root (they
create a scheme).

Exit code 0 means the call failed with the expected error, 1 another result,
2 a setup failure. A kernel panic is the bug. This is a test tool only,
never for release images; config/test-experiments.conf gives it to every
test image.
