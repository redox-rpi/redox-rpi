# oomnotice: which program was ended because memory ran out

When memory runs out, the kernel ends one program (kernel patch 0056,
#662). The shell says so (`Killed: out of memory`) and procmgr logs it,
but on the desktop the window just disappears. `oomnotice` tells the
person at the screen which program it was (#791).

`desktop-session` (package `rpi-desktop`) starts it with the desktop, as
the desktop's user; `desktop-quit` ends it. It waits on
`/scheme/proc/oom` (base patch 0136, #806): procmgr adds a line
`<seq> <pid> <uid> <name>` for each kill and wakes the readers that
subscribed. For each new kill `oomnotice`:

- prints `oomnotice: <name> was closed: not enough memory (PID <pid>)`
  (the desktop's log, `/tmp/desktop.log`);
- shows a small window at the top of the screen, "Not enough memory",
  with "<name> was closed." Further kills while it is open are added to
  the same window; the same program again counts up (`cosmic-files (3x)`),
  so clicking a program that cannot start no longer looks like nothing
  happened. A click, any key or 20 s close it.

Kills from before it started are not shown.

```text
oomnotice           # the window, and the line on stdout
oomnotice --text    # only the line, no window (text console, regression set)
```

Without Orbital the window cannot open; it then prints the line only.

`qemu-check.sh` starts the desktop in QEMU, runs `oomtest` twice and
takes a screenshot of the notice (`images/oomnotice.ppm`). The regression
set checks the waiting part on the text console (`oom-notice`).
