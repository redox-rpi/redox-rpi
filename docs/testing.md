# Testing

Redox can be tested without a Pi: QEMU emulates a Raspberry Pi 3
(`-M raspi3b`) closely enough to boot U-Boot, the Redox bootloader and the
kernel, including all four cores and the SD card controller. QEMU does not
emulate the Pi's Ethernet chip.

## Interactive boot

[`scripts/qemu-raspi3b.sh`](../scripts/qemu-raspi3b.sh) works on macOS and
Linux (needs `qemu-system-aarch64`, `curl`, `zstd`) and over SSH.

Latest daily Redox image, with our kernel:

```sh
scripts/build-kernel.sh
scripts/qemu-raspi3b.sh --daily --kernel upstream/kernel/build/aarch64/kernel
```

`--daily` is needed: the daily image's own kernel panics on `raspi3b`
([#550](https://github.com/redox-rpi/redox-rpi/issues/550)), so always
boot it with `--kernel`.

Self-built image (after `scripts/build-image.sh` on the Linux host). Without
`--image` or `--daily` the script boots exactly this file and stops if it is
missing:

```sh
scripts/qemu-raspi3b.sh
scripts/qemu-raspi3b.sh --image upstream/redox/build/aarch64/minimal/harddrive.img   # the same
```

The script prints `image: …` before it boots, and `--test` names the image in
its `PASS`/`FAIL` line.

What happens:

1. U-Boot starts. Do not press a key during its countdown, otherwise it
   stops at its own `U-Boot>` prompt (type `boot` to continue).
2. The Redox bootloader shows a resolution menu: press **Enter**.
3. The kernel log follows, including `CPU activation complete: 4 CPUs online`.
4. At `redox login:` log in as `root`, password `password`.
5. Exit QEMU with **Ctrl-A**, then **X** (inside `screen`/`tmux`:
   Ctrl-A, A, X).

The daily server image boots in live mode and needs about 3 minutes in QEMU
on a Mac. Our own image boots from the emulated SD card in about 25 seconds
on the Linux build host.

## Automated boot test

```sh
scripts/qemu-raspi3b.sh --daily --test --kernel upstream/kernel/build/aarch64/kernel \
    --expect "CPU activation complete: 4 CPUs online" --expect "redox login:"
```

Answers the bootloader menu itself, passes once every `--expect` pattern
appeared on the serial console, fails on a kernel panic or timeout. The
console log is kept in `images/qemu-test.log`.

## CI

[`.github/workflows/qemu-boot.yml`](../.github/workflows/qemu-boot.yml) builds
the latest upstream kernel with our patches and runs the automated boot test
on every push, on pull requests and daily. Results:
[Actions](https://github.com/redox-rpi/redox-rpi/actions); the serial log of
each run is attached as an artifact.

[`.github/workflows/base-host-tests.yml`](../.github/workflows/base-host-tests.yml)
runs on changes to base patches or base experiments: it prepares the base
source at the pinned commit with `patches/base/` and the experiment that
adds a crate, then runs that crate's host unit tests (`dwc2-gadget`, from
the experiment usb-gadget). Without the experiment in the tree the job
does nothing.

[`.github/workflows/relibc.yml`](../.github/workflows/relibc.yml) runs on
changes to relibc patches, relibc experiments or `tools/sigregs`, and
weekly:

- builds relibc at the pinned commit with `patches/relibc/`, alone and
  with each relibc experiment, for `aarch64-unknown-redox`, and alone for
  `x86_64-unknown-redox`;
- runs clippy (relibc's own lint settings) and attaches the report;
- runs `sigregs` on an aarch64 Linux runner, to check the test itself.

The same checkout locally: `scripts/relibc-checkout.sh <dir>
[--experiment <name>]`, then in `<dir>`:

```bash
CC_aarch64_unknown_redox=clang cargo build --release --lib \
    --target aarch64-unknown-redox -Zbuild-std=core,alloc
```

Nothing in CI runs on Redox yet: `sigregs` and the relibc test suite on
Redox need the image build (QEMU) or a Pi ([tasks T13, T14](tasks.md)).

## Which U-Boot

If our U-Boot is built (`scripts/build-uboot.sh`, writes
`build/u-boot/u-boot.bin`), the script uses it automatically; otherwise it
downloads Redox's prebuilt U-Boot 2022.07. Choose explicitly with
`--uboot ours` or `--uboot redox`. The first line of the output says which one
runs.

Our U-Boot takes the devicetree from the Pi firmware, which QEMU does not
have. The script therefore passes the mainline devicetree built with U-Boot
and adjusts it the way the `config.txt` overlays do on a real Pi:
`stdout-path` on the PL011 (like `disable-bt`) and the `sdhost` controller
disabled, so the SD card is on the Arasan controller (like `dtoverlay=mmc`).

## Tests on the real Pi

[`scripts/pi-test.py`](../scripts/pi-test.py) runs the standard checks on a
netbooted Pi through devshd (version and manifest, `ps`, SD card, repeated
program starts); with `--report <file>` it appends the results to that file.

The queue for the test Pi and all reports are in the repository
[redox-rpi/pi-tests](https://github.com/redox-rpi/pi-tests):
[queue.md](https://github.com/redox-rpi/pi-tests/blob/main/queue.md),
[reports/](https://github.com/redox-rpi/pi-tests/tree/main/reports) and
[lab.md](https://github.com/redox-rpi/pi-tests/blob/main/lab.md) (the
hardware, the serial console, the stable image and the nightly run).
`scripts/pi-tests-queue.sh` prints the queue for scripts.
[process/test-standards.md](process/test-standards.md) says what a row and a
report contain.

### MQTT rows

[`scripts/mqtt-test-broker.sh`](../scripts/mqtt-test-broker.sh) runs a
mosquitto test broker on the build host for MQTT rows in QEMU or on the Pi
([#857](https://github.com/redox-rpi/redox-rpi/issues/857)). It needs
`mosquitto`, `mosquitto_sub` and `openssl` on the host and says which are
missing.

```bash
scripts/mqtt-test-broker.sh --tls --seconds 3600 &           # Pi: LAN address
scripts/mqtt-test-broker.sh --tls --addr 127.0.0.1 &         # QEMU: guest uses 10.0.2.2
scripts/devsh-put-file.py <pi> 2323 ~/rpi-project/scratch/mqtt-test/tls/ca.crt /etc/mqtt-ca.crt
```

- Plain MQTT on 1883; `--tls` adds 8883; `--client-cert` adds 8884, which
  wants a client certificate (#115).
- Test certificates (CA, server, client) are made on demand in
  `<dir>/tls` (`--dir`, default `~/rpi-project/scratch/mqtt-test`) and
  never go into the repository or an image config. The row copies the CA
  (and for 8884 `client.crt`/`client.key` with `--private`) onto the device
  with `devsh-put-file.py`.
- Every message lands in `<dir>/broker.out` with a time stamp; the row
  checks it there.

### Regression set before a Pi row

[`scripts/regression-set.py`](../scripts/regression-set.py) runs the checks
of regressions we already had, each named after the issue it guards
([#265](https://github.com/redox-rpi/redox-rpi/issues/265)). A PR that
changes `patches/`, `config/` or recipes runs it in QEMU on the build host
before its Pi row is queued; the row names the result. On the build host, in
the clone of the build, after `build-image.sh`:

```bash
scripts/regression-qemu.sh
```

It boots the last network-boot build in QEMU (`--usb-net --data`), runs the
set against it and writes `build/regression/<time>/report.md` next to the
console log; `--image <file>` boots another image. Exit 1 means a check
failed: fix it before the row. The checks:

| Check | Guards | Pass |
|---|---|---|
| basics | – | `pi-test.py` standard checks, 50 starts |
| signals-stop | #345 | inputd and logd survive SIGSTOP/SIGCONT with the same PIDs; `/scheme/log` still reaches the console |
| waitpid | #386 | `waitpid` while only default-action signals arrive returns the child, never EINTR (needs the experiment tcc) |
| fs-heap | #1121 | 20,000 opens and closes of a `/tmp` file leave at most 256 KB more kernel heap in use (`/scheme/sys/memory`); redoxfs once left one kernel event per request (needs the experiment tcc) |
| fs-wake | #1123 | While a second process writes to a file every 0.3 s, so redoxfs collects writes and sleeps on its flush timer, 40 opens of another file each answer within 500 ms (needs the experiment tcc) |
| sig-pipe | #205 | `check.ion` prints `SIGREPRO: pass` (experiments sig-pipe and tcc) |
| scanf-pipe | #338 | `check.ion` passes for its own pipe, a file and a shell pipe (experiments scanf-pipe and tcc) |
| kill-time | #405 | SIGTERM and SIGKILL end a process within 1 s whether it sleeps, loops, is blocked in `read()` or in a write to `/scheme/audio`, or has an SDL-style worker thread with SIGTERM blocked (experiments kill-time and tcc); the case `TERM audio` is reported but does not fail the check until #660 is fixed |
| kill-heap | #1129 | four rounds of 300 children blocked in `pause()`, each ended with SIGKILL: from the end of the first round to the end of the last one the kernel heap in use (`/scheme/sys/memory`) grows by at most 200 KB; the kernel once kept each killed sleeper's memory, about 600 KB there. A lost SIGKILL (#1201) is sent again and reported (needs the experiment tcc) |
| cp-times | #1232 | `cp -p` and `cp -a` keep a file's modification time. While the `set_times` fix is open it is reported, not failed (`cp -p` copies the file but not the time); it becomes a hard check once `cp` keeps the time |
| ion-jobs | #1255 | An ion script starts two background jobs and calls `wait`. SIGTERM to the second job's command ends only that job: the first job's command still runs and `wait` still waits; it returns once that command is killed too |
| driver-status | #1689 | every running driver of ours serves a read-only `status` file in its scheme (coding rule "Drivers: a status file in the scheme"). A driver that has the file fails the check when it is gone; one whose issue is still open (#1707-#1712, the table `DRIVER_STATUS` in `scripts/regression-set.py`) is reported, not failed. Drivers that do not run on the board are left out |
| ddc-scheme | #1648, #1782 | an image with the tool `ddc` has a live `/scheme/ddc`, from `ddcd` or from `vc4d`. On a Pi 4 or 400 run it with a monitor on at power-on, since only then `vc4d` serves it. The check does not talk to the monitor (skip without `/usr/bin/ddc`). The Pi 400 nightly checks the same over serial |
| usr-bin | #1231 | every program in `/usr/bin` can start: each script's `#!` interpreter and each ELF binary's `NEEDED` libraries are present in the image (static check of the built image with `scripts/check-usr-bin.py`; `c_rehash`/`perl` allowlisted) |
| usr-bin-run | #1231 | boot-time sweep: every program in `/usr/bin` still starts. Each program not on `config/usr-bin-run-baseline.txt` is run as `--help` then `--version` (stdin from `/dev/null`). "Starts" is the test: one the shell cannot find or the loader cannot load fails; one that launches and keeps running (a monitor, an interactive tool) has started. Daemons, drivers, system-changing commands, the missing-interpreter scripts and the panic-on-bad-argument tools (#1463–#1465) are on the baseline and left unrun, so the sweep starts no second daemon and provokes no panic (the serial check catches those). ~4 min in QEMU |
| old-call | #1193 | `waitpid` as a raw call without `CallFlags::READ` and `WRITE`, as a program linked to an older libc makes it, returns the child and its status, also for a payload in read-only memory (then without the status); with `WRITE` only it returns the child without the status; a payload of two pages gets EINVAL; a normal `waitpid` works afterwards (needs the experiment tcc) |
| big-call | #1202 | a raw `getsockopt` on a Unix socket with two or 17 whole pages as payload: with `CallFlags::READ` it gets the answer; with `WRITE` only it succeeds and the memory stays as it is; with neither flag, or when the service writes more than 16 pages, it gets EFAULT; a normal `getsockopt` works afterwards (needs the experiment tcc) |
| lent-unmap | #1216, #1644 | a thread unmaps the payload of a `read` while the service has the call, 50 times: every call ends and no page stays mapped in the caller; 50 times the thread makes the payload read-only instead: the pages stay unwritten; 50 normal calls work afterwards (`kerncheck lent-unmap`; tcc only on an older image without it) |
| tcc | REQ-TCC-1 crit. 5, #247 | `/usr/share/tcc-tests/run.ion` reaches `TCC-TEST done`; hello dynamic, `tcc -run`, the `hallo.c` shebang script (exit status 42), bench, self-hosting give their output; `-static` and bench-gcc not judged (experiment tcc) |
| kill-sleep | #1201 | 600 children that call `pause()`, each sent SIGKILL 0 to 3 ms after its `fork`, all end within 2 s; a kill that came before the child blocked once had no effect (needs the experiment tcc) |
| dns | #358, #374, REQ-NET-7 crit. 3 | name server from DHCP; unknown name, fully qualified and short: "Name does not resolve" within 1 s (ion's `time` on the guest) |
| dns-lan | REQ-NET-7 crit. 1 | with `--lan-name`: a LAN host's full name (with a host part, not the bare domain) and its short form each resolve within 2 s |
| dns-outside | REQ-NET-7 crit. 2 | with `--outside-name`: a name outside the LAN resolves (QEMU: `static.redox-os.org`) |
| dns-silent | REQ-NET-7 crit. 4, #374 | with `--dead-dns` as name server: "Try again" within 10 s (full name) and 15 s (short name, local domain set); unknown name resolves to "Name does not resolve" again after it is set back |
| service-sleep | #1218 | `sleeptest`: a service that sleeps 1 ms in each read answers 200 reads, none later than 5 s (skipped without `sleeptest`, test experiment service-sleep) |
| launcher-sopwith | #335, REQ-GFX-2 | launcher entry `68_sopwith` (`70_sopwith` up to v0.10.0) names `/usr/bin/sopwith` and its icon; both exist (experiment orbital-apps) |
| detach-heap | #1131 | 1000 threads that have ended before `pthread_detach()` leave at most 24 KB more kernel heap in use (`/scheme/sys/memory`); each once kept its thread handle and state (needs the experiment tcc) |
| futex-fork | #1196 | a thread waiting on a semaphore is woken within 2 s, 5 of 5 times, when another thread has called `fork()` (also with `exec`) in between; the same for a waiter in the forked child at the same address, and for one in another process through `MAP_SHARED` and `shm_open()` memory; the wake-up after a fork was once lost (needs the experiment tcc) |
| glmark2 | #1549 | `glmark2-es2-null` runs six short scenes at 320x240 on the GPU (build, texture, phong shading, and loop, conditionals and function, which need shader branches): each prints FPS, a score comes out, and Mesa prints no line about a refused job (`Draw call returned`, `wait failed`). Skipped without the experiment glmark2 or when Mesa runs on softpipe or llvmpipe, so in QEMU; fails when glmark2 or Mesa does not start; it counts on the Pi 3B+ (`mesa-vc4`) and Pi 400 (`mesa-v3d`) |
| ifconfig-mac | #444, #171 | `ifconfig eth0` shows the MAC address from `netcfg`, not zeros (skipped while ifconfig prints the netmask as a prefix length: netutils 0002, #446) |
| gamepad-console | #320 | `gamepad-test --console` prints every event `gamepad-test --send` sends; the last line holds A with X, Y and RZ set (skipped without `gamepad-test`, experiment gamepad-test, or while it reports no controllers handle or no `--console`: #455) |
| oom-notice | #791 | `oomnotice --text`, started before the oom runs, prints `oomtest was closed: not enough memory` once per oomtest run: it waits on `/scheme/proc/oom` (skipped without `oomtest` or `oomnotice`) |
| tcp | #364, #92 | 1 MiB (QEMU) or 4 MiB (Pi) from the host with `nc`, same SHA-256 |
| sopwith | #335, #33, REQ-GFX-2 | only with `--desktop`, last: starts the desktop and Sopwith; an Orbital window, SDL's Redox audio driver, still running after 15 s, `loud_chunks` higher than before it started; then SIGTERM (SIGKILL if needed; reported only until #460, #405). Orbital keeps running, so the caller reboots afterwards |
| serial | #92, #151, base 0030 | no panic, `RELIBC PANIC`, `UNHANDLED EXCEPTION` or `main loop stuck` in the console log; no pcid or rtcd |
| tcp-reset | #141 | own QEMU boot after the set (socket netdev): a read after a TCP reset returns all data that came before it (`scripts/test-tcp-reset-read.sh`, skipped until #454 brings it); QEMU only |
| tcp-resend | #1293 | own QEMU boot after the set (socket netdev): a TCP segment that got lost twice is sent a third time, and at least 15 of 20 short messages are acknowledged within 100 ms although the guest sends nothing (`scripts/test-tcp-resend.sh`); QEMU only |

A check whose experiment or fix is not in the image is skipped, not failed.
`sopwith` leaves Orbital running until the next reboot, so it runs only with
`--desktop` (`scripts/regression-qemu.sh --desktop`), after all other devsh
checks; on the Pi, reboot after it. Keys and audible sound stay a person step
in the rc test. On the Pi the same script runs against devshd (`scripts/regression-set.py <pi>
--serial-log <serial log of the Pi> --dead-dns 192.0.2.1
--lan-name <LAN host> --outside-name <outside name>`).
QEMU does not see hardware: the audio rate, real USB and the 3B+ external
abort stay with `pi-test.py --extended` and the Pi rows. A new regression
gets a check here at the cheapest level that sees it.

[`scripts/tcp-churn-check.py`](../scripts/tcp-churn-check.py) checks REQ-NET-4
criterion 2 (#494): 1000 short TCP connections out of Redox and 1000 into
devshd leave no growing `sockets_tcp` in `/scheme/netcfg/stats` (needs the
experiment `netdiag`). QEMU: `scripts/tcp-churn-check.py 127.0.0.1
--devsh-port <DEVSH_PORT> --host-ip 10.0.2.2`; Pi: `scripts/tcp-churn-check.py <pi>`.

[`scripts/test-pkg-remote.py`](../scripts/test-pkg-remote.py) checks #1141: a
package that `pkg` takes from another repository records that repository, so
the next update checks its header with the right key (our pkgutils 0002
until #1574; upstream 2444f51 since). Without
`/etc/pkg.d/40_redox-rpi` it updates `zlib` from static.redox-os.org, then with
the file back it must take our build again; before the fix that update failed
with `authentication failed`. Needs the experiments `pkg-hold` and `pkg-repo`
and both repositories reachable: `scripts/test-pkg-remote.py 127.0.0.1 --port
<DEVSH_PORT>` in QEMU, `scripts/test-pkg-remote.py <pi>` on a Pi.

### Building on the build host

`scripts/build-image.sh` waits for any other build in the same clone to
finish (lock file `build/.build-image.lock`). Run other jobs that use the
build output, such as a QEMU test, under `scripts/with-build-lock.sh
<command>`; it takes the same lock, and a `build-image.sh` inside it does
not lock again. Never wrap a command in `flock` on that file yourself:
`build-image.sh` would wait for it forever. Every build without `--release`
also gets the **test experiments** in `config/test-experiments.conf` (now
`netstack-watch`, for #92 and #217), and the manifest lists them. Benchmark
and A/B rows, where the watch thread would count, build with
`--no-test-experiments`.

## Reporting a bug from the image

`bugreport` (experiments `bugreport` and `bugreport-upload`, #759) writes
one text file with the system state, `~/bugreport-<date>-<time>.txt`, for
a tester who has only a keyboard and a screen. In dev images built with
`bugreport-upload` it also sends the file to the build host and prints an
ID such as `BR-0007`: pass on the ID, and a session reads the report with
`scripts/bugreport-receiver.py --list`. Release images keep the file only.
What goes into the report and what stays out:
[bugreport/README.md](../patches/experiments/bugreport/README.md).

## Known problems

- Programs started from the shell crash at random (`no filetable fd present`
  or a TLS index error in relibc). Not Pi-specific; see
  [status](status.md).
