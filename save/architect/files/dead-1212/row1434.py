p = "queue.md"
s = open(p).read()
row = ("| 1434 | v0.11.0, [#1222](https://github.com/redox-rpi/redox-rpi/issues/1222), PR [#1763](https://github.com/redox-rpi/redox-rpi/pull/1763) (stacked on #1762), redox-rpi branch `poll-1222` at `f81cfb73` (kernel 0105 + 0106). "
       "**poll() on a file of a service that ends returns POLLHUP instead of waiting, on the real Pi. Lab Pi 3B+, automated, network boot, serial plus devsh, no person, no card write, about 15 minutes.** "
       "Payload `$WORK/dead-1212/keep/poll-f81cfb73/` (`sha256sum -c SHA256SUMS` first; stage its `bootloader-live.efi` with the image), build `v0.11.0-dev-383-gf81cfb73+x1e60+o6da5`. "
       "(1) seconds from power-on to `redox login:`; (2) as root over devsh, three times: `kerncheck scheme-dead-poll; echo rc=$?`, its output into the report (a small service of its own is SIGKILLed 1 s after a `poll()` on its file began; a second `poll()` starts after it ended); "
       "(3) once `kerncheck scheme-dead; echo rc=$?` (#1212, same image); (4) `regression-set.py` from the same branch, as usual (its `kerncheck` check runs both modes). "
       "Pass: three times `both poll() calls got POLLHUP` and `rc=0`, the first `poll()` back after about 1000 ms; `all three got ENODEV`; 0 new `panicked` lines on serial; regression set as main. Results to reports/1434.md and the Architect session. "
       "| Architect (#1222) | build host `$WORK/dead-1212/keep/poll-f81cfb73/`; QEMU: 8 of 8 runs both POLLHUP (3 with this payload), with 0105 alone the first poll() ran into its 6 s timeout; regression set 18/0/19 | lab Pi 3B+, network boot, serial | ready |\n")
hdr = "|---|---|---|---|---|---|\n"
i = s.index("**Next number: 1434**")
j = s.index(hdr, i) + len(hdr)
s = s[:j] + row + s[j:]
s = s.replace("**Next number: 1434**", "**Next number: 1435**", 1)
open(p, "w").write(s)
print("ok")
