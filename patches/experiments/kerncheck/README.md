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
```

Exit code 0 means the call failed with the expected error, 1 another result,
2 a setup failure. A kernel panic is the bug. This is a test tool only,
never for release images; config/test-experiments.conf gives it to every
test image.
