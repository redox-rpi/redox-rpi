# The clock from an NTP server and the saved time (was experiment `timesync`)

**Default now:** since v0.8.0 the `timesync` package and the service
`65_timesync.service` are in every image (`config/raspi3bp-sdcard.toml`,
[#780](https://github.com/redox-rpi/redox-rpi/issues/780)).
`--experiment timesync` is still accepted and does nothing, so older
commands, release options and other experiments' `needs` keep working.
This page stays as the documentation of `timesync`.

The Raspberry Pi has no real-time clock, so Redox starts at 1970 and files
are dated January 1st. [`tools/timesync`](../../../tools/timesync) asks an
NTP server (SNTP) for the time once the network is up and sets the clock.
It writes the boot time, in nanoseconds since 1970, to
`/scheme/sys/update_time_offset`, the same interface `rtcd` uses on PCs;
With relibc patch `0011` it uses `clock_settime`, which writes the same file.

Without a network the clock still moves forward, like `fake-hwclock` on
Linux: at start `timesync` sets it to the newest of
- the image's build time (`BUILD=` in `/etc/redox-rpi-release`) and
- the time saved by an earlier run, in `/scheme/data/timesync.last` (the
  data partition of the network-boot SD card) or else
  `/var/lib/timesync.last` (SD-card image, where the root filesystem is
  kept).

The clock is never set back by this step. After an NTP answer, and every
hour with `-d`, it saves the time again. So after a boot without a network
the clock is at least where the last run left it, and never before the
image was built.

The image config adds the `timesync` package and the service
`65_timesync.service`, which runs `timesync -d`. Named 65, it starts after `60_data.service` has mounted the
data partition (network-boot image). It does not wait for `10_net.target`:
it sets the saved time at once, waits until DHCP has set a default route
(`/scheme/netcfg/route/list`), then tries `pool.ntp.org` and
`time.cloudflare.com`. If no server answers within a minute it tries again
every 30 seconds until one does, then every hour. After the first answer
it writes `/tmp/timesync.synced`, which `timerd` waits for.

Redox' DNS lookup (relibc) waits for its answer without a timeout. On the
real Pi (test #27) `timesync` hung there when it asked before DHCP was
done. So it waits for the route first and runs each lookup in its own
thread with a 5-second timeout.

By hand:

```bash
timesync -n              # print the time from the server, do not set it
timesync                 # set the clock (root) and save it
timesync -d              # keep running: resync and save every hour
timesync <router>   # another server, here a router with NTP
date
cat /var/lib/timesync.last /scheme/data/timesync.last
```

**Result in QEMU** (`raspi3b`, SD-card image, 2026-10-27):

- First version (build `v0.1.0-alpha-24-g2e33285+ldso-diagnostics+timesync`,
  with `--usb-net`): `timesync: clock set to 2026-10-27 08:06:46 UTC from
  pool.ntp.org`; `date` then printed the same time as the build host.
- With build time and saved time (build
  `v0.1.0-alpha-31-g87477b6+ldso-diagnostics+timesync`, built 08:46:44):
  1. With network: `clock set to 2026-10-27 08:46:44 UTC from the build
     time`, then `clock set to 2026-10-27 08:48:42 UTC from pool.ntp.org`.
     `/var/lib/timesync.last` held `1793090922` (08:48:42), `timesync -d`
     kept running, `date` matched the build host.
  2. The same disk again, without network: `clock set to 2026-10-27
     08:48:42 UTC from the saved time`.
  3. A fresh copy of the image, without network: `clock set to 2026-10-27
     08:46:44 UTC from the build time`.

The service starts after the login prompt appears, so log lines from early
boot still carry 1970 timestamps.

**Result on the real Pi** (2026-10-27/28, [test reports](../../../docs/test-reports.md)):
part of v0.2.0. NTP time matches the build host and the daemon writes
`/scheme/data/timesync.last` (Pi 3B+, netboot). On the v0.3.0-rc1 SD card
the boot set the build time, then the saved time, then the time from
`pool.ntp.org`. Also works on the Zero 2 W through an RTL8152 adapter.

**Late DHCP** (branch `timerd`, build `v0.3.0-dev-95-g0d47c4f+x43ba`,
QEMU with experiment [`late-dhcp`](../late-dhcp/README.md), which starts
`dhcpd` 90 seconds late, 2026-10-29): `no time server answered within a
minute (last: no default route (DHCP not done))`, `trying again every 30 s`,
then `clock set to 2026-10-29 11:02:00 UTC from pool.ntp.org`, and
`timerd: clock set by timesync` a second later.

## Setting the clock by hand (branch `clock-settime`)

Redox' `date` cannot set the clock, so `timesync` does:

```sh
timesync -s '2026-10-29 14:05'       # UTC; seconds optional
timesync -s '@1793282730'            # seconds since 1970 (quote the @ in Ion)
```

It sets the clock with `clock_settime`, which relibc patch `0011` adds
([#51](https://github.com/redox-rpi/redox-rpi/issues/51)), and saves the
time like an NTP answer. With a relibc without the patch (ENOSYS) it writes
`/scheme/sys/update_time_offset` itself, as before.

QEMU (build `v0.3.0-dev-98-g723b343+x7f63`): `timesync -s "2030-01-02 03:04:05"`
→ `date -u` shows 2030 and a new file gets that time; a later `timesync`
sets the clock back from NTP through the same call and saves it; a bad
argument gives exit code 2. The built `libc.so` exports `clock_settime`
and `settimeofday`. `date -s` still says "setting the date is not supported
by Redox" (uutils turns it off for Redox).

Pi test 66 (real Pi 3B+, same build) passed the same checks; `date -u` was
in the same second as the build host. Again in QEMU with current main and
`timerd` merged (`v0.3.0-dev-495-g2d6bf55+x7f63`, 2026-10-30): the same
results, and `date -u` after `timesync` matched the host to the second.

## Checked answers and several servers

`timesync` checks every NTP answer before it uses it:

- it comes from the address asked, and its origin time is the transmit
  time of the request (otherwise: `answer does not match the request`);
- the server is synchronized: leap indicator not 3, stratum 1 to 15;
- a kiss-of-death (stratum 0) is printed with its code. After `RATE` that
  address is not asked again in this sync; after `DENY` or `RSTR` it is not
  asked again at all;
- the transmit time is not zero.

It asks up to three addresses (`pool.ntp.org` has several) and uses the
median offset, so one wrong server does not move the clock. Two answers
more than a second apart are not used: it waits for a third. After the
first sync (with `-d`, every hour) it leaves the clock alone when the
offset is below 50 ms, and a jump of more than an hour needs two answers
that agree. Each sync prints the offset of every answer:

```
timesync: clock set to 2026-10-31 15:46:50 UTC, offset +326.372 s (pool.ntp.org (185.170.216.123) +326.371 s, pool.ntp.org (31.58.102.164) +326.375 s, pool.ntp.org (141.144.241.16) +326.372 s)
```

A server can be given as `address:port`. [`fake-ntp.py`](fake-ntp.py)
runs nine test servers on ports 12301 to 12309, one per kind of answer
(good, leap indicator 3, `RATE`, wrong origin, two hours ahead, stratum
16, a second good one, transmit time 0, `DENY`).

**Result on Linux** (homenodellm, 2026-10-31): every bad kind is refused
with its message; `RATE` and `DENY` are asked once per run; good, ahead
and good gives offset 0.000 s; good and ahead alone wait for a third
answer; `pool.ntp.org` gives three answers within 4 ms.

**Result in QEMU** (`v0.3.0-dev-773-g2ffa68b+x7f63`, `--experiment
ldso-diagnostics --experiment timesync --experiment timerd`, `--usb-net`,
fake servers at `10.0.2.2`, 2026-10-31):

| Check | Result |
|---|---|
| Boot | `clock set … from the build time`, then `offset +326.372 s` from three `pool.ntp.org` addresses; `timerd: clock set by timesync` |
| `timesync -n` | three `pool.ntp.org` answers, offset +0.001 s |
| Ports 12302, 12303, 12304, 12306, 12308, 12309 | refused: leap indicator 3, `kiss-of-death RATE`, `answer does not match the request`, stratum 16, `no transmit time`, `kiss-of-death DENY`; RATE and DENY servers got one request each |
| 12301, 12305, 12307 | offset -0.003 s, the +7200 s answer outvoted |
| 12301, 12305 | `two answers 7200 s apart, waiting for a third`, clock not set |
| `timesync 10.0.2.2:12305`, then `timesync` | clock 2 h ahead (a single answer at the first sync), then back by -7199.995 s from three pool answers |

**Result on the Pi** (test 152, 2026-10-31): all of the above pass on a
Pi 3B+; the clock set 2 h ahead went back by -7199.999 s
([report](../../../docs/test-reports.md#2026-10-31-v030-dev-773-g2ffa68bx7f63-timesync-harden-checked-answers-and-several-servers)).

The hourly rules of `-d` (keep below 50 ms, no lone jump over an hour) are
covered by the unit tests (`cargo test` in `tools/timesync`).
