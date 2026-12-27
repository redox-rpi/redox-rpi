# Known issues

Known issues live in one place per release: the **Known issues** section
of its release notes. For the current release, v0.10.0:
[releases/v0.10.0.md](releases/v0.10.0.md#known-issues). Open bugs are
[GitHub issues](https://github.com/redox-rpi/redox-rpi/issues?q=is%3Aissue+is%3Aopen+type%3ABug).

What holds for every release, because of the hardware:

- **`poweroff` halts, it does not cut the power.** The Pi has no power
  switch: `poweroff` halts it (ARM off, little power drawn, power LED still
  on). Pin 5 to ground or replugging the power starts it again
  ([getting started](getting-started.md#8-shutting-down)).
- **The clock needs the network.** The Pi has no battery-backed clock.
  `timesync` sets the time from the last saved time at boot and from the
  network once it is up ([time.md](time.md)).
- **Default password:** `root` / `password`. Change it before the Pi is
  on a network you do not trust.
