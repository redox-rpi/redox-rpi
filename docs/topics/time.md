# Time

User docs, with examples: [docs/time.md](../time.md).

## State

- The Pi has no battery-backed clock. `tools/timesync` sets the time over
  NTP at boot, in every image since #781; without a network it falls back
  to the last saved time or the build time. It waits for the network
  (default route, DNS with a timeout) and syncs again every hour with
  `-d`. Tested on the Pi 3B+ and the Zero 2 W.
- `timerd` runs commands at set times from cron-format timer files, with
  catch-up after a restart, and waits for `timesync` (#22, PR #59).
- Time zones: `/etc/localtime` with Europe/Berlin and UTC, `tm_zone`
  CET/CEST (relibc `0012`), `timerd` in local time, in every image since
  v0.7.0 (#46, PR #102, Pi test 95).

## In progress

- [#51](https://github.com/redox-rpi/redox-rpi/issues/51) `clock_settime`
  / `settimeofday` in relibc (patch `0011`) and `timesync -s` to set the
  clock by hand. Branch `clock-settime` (based on `timerd`); Pi test #66
  passed; merged with #98. Upstream relibc does not have it yet, so
  `timesync -s` needs our patch; the upstream pointers are in #51 (closed).
- `timesync` checks NTP answers (origin time, leap indicator, stratum,
  kiss-of-death) and uses the median of up to three servers: PR
  [#875](https://github.com/redox-rpi/redox-rpi/pull/875) (replaces #135),
  QEMU passed, Test 785.
- [#859](https://github.com/redox-rpi/redox-rpi/issues/859) a Zero 2 W hung
  after the first hourly sync; most likely the firmware's clock switch
  (rpi-open-firmware #139), not timesync.

## Next

- `date -s` on Redox: uutils' `date` has the setting turned off for Redox;
  with #51 it can call `clock_settime` (needs uutils built from source).

## Later

- An I2C clock module (DS3231) for boots without a network.

## Timers for other services

Once `timerd` is in an image (experiment `timerd`, branch `timerd` until
it is merged), a service or a package gets periodic jobs by shipping a
timer file. No API, no restart:

- **A package** installs `/usr/lib/timer.d/<name>.toml`. Use the package
  or service name, so names do not clash.
- **An image config** adds the file with `[[files]]`, as the experiment
  configs do.
- **The user** puts a file of the same name in `/etc/timer.d/` to change
  it; a file there always wins over `/usr/lib/timer.d`. To switch a timer
  off, give that copy a schedule that never comes, such as `0 0 30 2 *`
  (February 30th).

`timerd` reads both directories every 30 seconds. Example, a daily record
of the free space on the data partition:

```toml
# /usr/lib/timer.d/df-daily.toml
[timer]
description = "Daily free space on the data partition"
schedule = "0 4 * * *"    # 04:00 UTC
persistent = true         # run after a boot if 04:00 was missed

[service]
cmd = "ion"
args = ["-c", "df >> /scheme/data/df.log"]
```

Things to know:

- **Local time:** schedules are in the system's local time if a zone is
  set (`/etc/localtime`, in every image,
  [#46](https://github.com/redox-rpi/redox-rpi/issues/46)), else UTC.
  `utc = true` in `[timer]` keeps a timer in UTC. When the clocks go
  forward, times in the skipped hour do not run; when they go back, a time
  in the repeated hour runs once.
- **One run at a time:** a run is skipped while the previous one of the
  same timer still runs.
- **Clock:** the first run waits for `timesync` (at most five minutes),
  so jobs see the right time.
- **Shell features** (pipes, `>>`) need `ion -c "…"`, as above. `cmd` is
  started directly, without a shell.
- **Output:** standard output and the exit code go to the system log
  (`timerd: <name>: …`). A job that needs its own log writes it itself.
- **No triggers:** there are no event or boot-relative triggers
  (`OnBootSec` in systemd), only cron schedules. Ask in
  [#22](https://github.com/redox-rpi/redox-rpi/issues/22) if a service
  needs them.
