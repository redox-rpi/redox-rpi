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
and the images name no server.

- logsink waits for the network (a default route), then sends the whole
  log from the start of the boot, then each new line.
- It never waits for the server: lines go into a queue of 4096; while
  the server or the network is away the oldest are dropped and counted,
  and a line `logsink: N lines dropped …` follows when sending works
  again.
- APP-NAME is the service name before the first `: ` of a line; the
  severity is err for lines with "error", "fail" or "panic", warning for
  "warn", info otherwise. Facility user.

A server on Linux, for example rsyslog with UDP on port 514:

```text
module(load="imudp")
input(type="imudp" port="514")
```

## Settings

| Name | Where | Effect |
|---|---|---|
| `LOG_SERVER=<host>[:<port>]` | `cmdline.txt`, `/etc/logsink.conf` | send the log to that syslog server |
| `LOG_FILE=off` | `cmdline.txt`, `/etc/logsink.conf` | no `/var/log/boot.log` |
