# Experiment: desktop-autostart, the desktop at boot without a login

Builds the package `desktop-autostart` (`tools/desktop-autostart/`,
[#1344](https://github.com/redox-rpi/redox-rpi/issues/1344)). Its
README says what it does and how it replaces the image's init entries.

- `--pkg-only desktop-autostart`: only into the package repository; a
  card gets it with `pkg install desktop-autostart`.
- `--experiment desktop-autostart`: in the image, the desktop comes up at
  boot. Replaces the experiment `pi400-ready` of the Pi 400 card branches
  ([#1382](https://github.com/redox-rpi/redox-rpi/issues/1382)), without
  COSMIC Edit, which is a package of its own.

`qemu-autostart-check.sh <harddrive.img> <flat repo> [de|en]` checks it in
QEMU raspi3b with three boots of one disk: `pkg install`, the desktop
without a login, `pkg remove`, the login again.
