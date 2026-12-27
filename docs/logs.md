# System log: on the card and to a syslog server

`logsink` ([tools/logsink](../tools/logsink), #836) keeps the system log:
the kernel's lines and every line of a service (`init`, `dhcpd`,
`timesync`, drivers …), the same lines that go to the screen and the
serial console. It starts early (service `01_logsink`) and reads the
kernel log `/scheme/sys/log` once a second. That buffer (1 MiB) holds the
whole boot up to then, so nothing before the start is lost.

## On the card: /var/log/boot.log

On an image whose root filesystem is on the SD card (the 3B+ card, the
card-root Zero card):

| File | What it holds |
|---|---|
| `/var/log/boot.log` | this boot |
| `/var/log/boot.log.1` | the previous boot, also after a hang and a power cycle |
| `/var/log/boot.log.2` … | older boots |

Each line has the time (UTC) and the seconds since boot:

```text
2026-11-29T10:00:01.234Z [    12.345] dhcpd: eth0 got 192.0.2.10/24
```

The lines from before logsink's start carry the time logsink read them;
the first line of the file says so. Before `timesync` has set the clock
the time is the saved or build time; the seconds since boot are always
right.

- Written once a second and synced to the card, so after a hang at most
  the last second is missing. While the system is quiet nothing is written.
- At each boot the files move up one number. A file of 4 MiB also moves
  up (then `boot.log.1` is the first part of this boot).
- Files last written more than 48 hours ago are deleted, and the oldest
  go when all files together pass 16 MiB. `boot.log` and `boot.log.1`
  are always kept.
- No file on a RAM root (network boot, direct boot without card root):
  there it would be lost at reboot anyway. `LOG_FILE=off` switches the
  file off on a card root too.

`bugreport` (#759) puts the last 150 lines of `boot.log.1` into its
report, so a report written after a hang shows how the previous boot
ended.

## To a syslog server: LOG_SERVER

With `LOG_SERVER` set, logsink also sends every line to a syslog server,
RFC 5424 over UDP:

```text
LOG_SERVER=<host>[:<port>]
```

The port is 514 when none is given; `<host>` is a name or an address
(IPv6 in brackets with a port: `[fd00::1]:5514`). Set it in one of two
places:

- `cmdline.txt` on the card's first partition (direct boot), as one more
  word on the line: `LOG_SERVER=<host>`;
- `/etc/logsink.conf` on the image, a line `LOG_SERVER=<host>`.

`cmdline.txt` wins. Without `LOG_SERVER` nothing is sent. The repository
names no server; internal builds take it from the build host (below).

- logsink waits for the network (a default route), then sends the whole
  log from the start of the boot, then each new line.
- It never waits for the server: lines go into a queue of 4096; while
  the server or the network is away the oldest are dropped and counted,
  and a line `logsink: N lines dropped …` follows when sending works
  again.
- netstack's own lines about packets it dropped (`Dropped packet on eth0
  …`, `No route found …`) are not sent, only written to `boot.log`.
  Sent to a server that does not answer, each would be dropped and
  logged again (#1268). netstack writes such a line at most once a
  minute, with the number of drops since the last one (base `0253`).
- APP-NAME is the service name before the first `: ` of a line; the
  severity is err for lines with "error", "fail" or "panic", warning for
  "warn", info otherwise. Facility user.

A server on Linux, for example rsyslog with UDP on port 514:

```text
module(load="imudp")
input(type="imudp" port="514")
```

## Internal images: the lab's log server

Images built on the build host for the lab send their system log to the
lab's syslog server, so the log of every nightly, test row, QEMU run and
development card is in one place (#842). Release images never do.

- `scripts/build-image.sh` takes `--log-server <host>[:<port>]` (or
  `LOG_SERVER` in the environment). Without it, every build except a
  `--release` build takes `REDOX_LOG_SERVER`, else `REDOX_BUILD_SERVER`,
  from the build host's `lab.env` (`scripts/lab-env.sh`). Without a
  `lab.env`, as in CI, the image names no server. `--log-server off`
  switches it off for one build.
- The image then gets `logsink` (also on a network-boot image, which
  writes no file) and `/etc/logsink.conf` with `LOG_SERVER` and
  `LOG_HOSTNAME=rpi-<image>-{mac}`. `<image>` is the image name
  (`netboot`, `release-netboot`, `zero2w`, `sdcard`), and `{mac}` is the
  last six hex digits of the board's network address. Every board and
  every QEMU run sends under its own name.
- The build manifest records the server as `log_server`.
- A `--release` build with `--log-server` stops with an error.

On the server, each name has its own file; the admins keep the address,
the file place and how long logs are kept on the build host, not in this
repository. The first line from a boot is
`logsink: sending the log to the syslog server … as rpi-netboot-12abcd`.

`LOG_HOSTNAME` also works by hand, in `cmdline.txt` or
`/etc/logsink.conf`: without it the name is `/etc/hostname`.

## Settings

| Name | Where | Effect |
|---|---|---|
| `LOG_SERVER=<host>[:<port>]` | `cmdline.txt`, `/etc/logsink.conf` | send the log to that syslog server |
| `LOG_HOSTNAME=<name>` | `cmdline.txt`, `/etc/logsink.conf` | the HOSTNAME the server files the lines under; `{mac}` is the end of the board's MAC address (default `/etc/hostname`) |
| `LOG_FILE=off` | `cmdline.txt`, `/etc/logsink.conf` | no `/var/log/boot.log` |
