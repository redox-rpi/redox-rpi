# Experiment: quiet-boot, HDMI shows only the login (#518)

With `quiet` in the kernel command line (`cmdline.txt`), Redox draws no boot messages on the screen. HDMI shows the firmware's picture and then the login. The serial console and the log keep everything.

This experiment covers steps I2, I3 and I5 of the quiet-boot plan.

## How it works

| Part | What it does | Where |
|---|---|---|
| `rpi-boot-stub` | turns the word `quiet` in `/chosen/bootargs` into `QUIET=1` in the kernel environment; `QUIET=1` written directly also works | `tools/rpi-boot-stub` (default, harmless without the patches) |
| kernel | with `QUIET` set, `graphical_debug` does not set up the debug display: kernel lines and init's service output (`/scheme/debug`) go to serial and the log only | [`kernel/0001`](kernel/0001-graphical_debug-no-boot-messages-on-the-screen-with-.patch) |
| inputd | with `QUIET` set, opening the boot log (`fbbootlogd`) does not activate VT 1. The display driver leaves the framebuffer alone until the first normal console opens (the login on VT 2, or Orbital on the desktop image), which inputd activates as before | [`base/0001`](base/0001-inputd-with-QUIET-1-the-boot-log-does-not-take-the-s.patch), `10_inputd.service` inherits `QUIET` |

Without `QUIET` set, nothing changes.

## Silent serial line: SILENT=1 (#1063)

`quiet` keeps the screen clean; the serial line still gets every line.
`SILENT=1` in `cmdline.txt` also keeps the serial line quiet until the login
prompt, for the shortest boot (at 115200 baud the boot's lines cost about
half a second on the Pi):

| Part | What it does | Where |
|---|---|---|
| `rpi-boot-stub` | prints none of its lines (a panic still prints) | `tools/rpi-boot-stub` |
| kernel | its own lines and what the boot writes to `/scheme/debug` go to the kernel log (`/scheme/sys/log`) only; writes through `/scheme/debug/no-preserve` (the serial getty's prompt and session) always print; silence ends at the first read from `/scheme/debug` (the getty) or a kernel panic | [`kernel/0002`](kernel/0002-log-SILENT-1-keeps-the-boot-lines-off-the-serial-line.patch) |

In QEMU (minimal image, #1063) the serial output up to `redox login:` goes
from 6204 to 1360 bytes; what is left comes from services that start next
to the getty (`dwc2d`, `fbcond`). While silent, a crash before the prompt
shows only in the kernel log, so test rows keep `SILENT` off.

## A boot that hangs

A quiet boot that stops before the login would keep the firmware's picture (or black) forever, and look like a dead Pi. So:

- **After 60 seconds without a console,** inputd shows the boot log on VT 1 by itself, and the screen shows where the boot stopped. If the boot goes on, the login still comes. `QUIET_TIMEOUT=<seconds>` in `cmdline.txt` changes the wait, `QUIET_TIMEOUT=0` turns it off.
- **A kernel panic** shows its message on the screen as in a normal boot, until the display driver takes over.
- **By hand:** Super+F1 shows the log at any time, or boot without `quiet`.

## Boot steps on our firmware's boot screen

With our firmware ([rpi-open-firmware](https://github.com/redox-rpi/rpi-open-firmware), tag `0x000f0002`, rpi-open-firmware#43), the boot screen stays on HDMI and shows Redox's steps under the progress bar ([`base/0002`](base/0002-rpi-firmwared-boot-steps-on-our-firmware-s-boot-scre.patch)):

| Step | Bar | When |
|---|---|---|
| kernel | 5 % | `rpi-boot-stub`, just before it starts the kernel (with `quiet`; the stub is default code) |
| initfs | 15 % | as soon as `rpi-firmwared` runs in the initfs (`41_bootstep-initfs`, [`base/0005`](base/0005-quiet-boot-boot-step-initfs-as-soon-as-rpi-firmwared-runs.patch)) |
| drivers | 25 % | initfs drivers up (`45_bootstep-drivers`), after `initfs` |
| file system | 50 % | root file system mounted (`55_bootstep-rootfs`) |
| services | 75 % | `00_base.target` (`01_bootstep-base`) |
| login (last) | 100 % | before the first console; `fbcond@` waits for it (`29_bootstep-login`) |

- **The interface:** `rpi-firmwared` sends the tag. A line `PCT [fail] [last] TEXT` written to `/scheme/rpi-firmware/bootstep` is one step, and `rpi-firmwared step …` does the same for init. It only sends with `QUIET` set. The file is not listed in `ls /scheme/rpi-firmware`, and its code, tag and Makefile line are blocks of their own, so the experiment applies together with `rpi-fb` and `clock-states` (#687, #999).
- **Other firmware:** Broadcom's `start.elf`, QEMU and a firmware without HDMI do not draw the step. `rpi-firmwared` then logs one line and sends nothing more in this boot. The boot looks as without the steps.
- **A boot that hangs:** inputd's fallback sends a last step `boot stopped` (red) first, then shows the log.
- **No network step:** patch `0004` (#622) removed it. The network starts in the background after the boot (dhcpd on link-up), and the step showed on cards without network (rpi-open-firmware #56).
- **Boards:** the 3B+ only, like `rpi-firmwared` today.

## The full log

`fbbootlogd` still collects the whole boot log on VT 1:
- **Super+F1** shows it.
- **Shift+PgUp/PgDn** scrolls it.
- **Super+F2** goes back to the login.

These are upstream Redox's keys, which the maintainer chose for step I5 (#517).

## The login screen (I5, #517)

- **The hint.** This experiment installs `/etc/issue` with the line `Super+F1: boot messages` (`config.toml`); `login` prints `/etc/issue` above its prompt, so the login says where the log is. The file is part of the image, so the line shows with or without `quiet`, on the serial console too. An earlier getty patch printed it as well, so it showed twice (#599); it is gone.
- **No black frame before the login (experiment `rpi-fb`).** With `QUIET` set, `rpi-fbd` does not clear a new framebuffer when the console sets its mode, and the first frame covers the whole screen. So the login replaces the firmware's picture in one go ([`rpi-fb/base/0074`](../rpi-fb/base/0074-rpi-fbd-under-QUIET-keep-the-firmware-s-picture-unti.patch)). `vesad` never clears at start, so images without `rpi-fb` need nothing.

## Limits

- **Direct boot only.** With U-Boot and the Redox bootloader, `quiet` does not reach the kernel, and U-Boot and the bootloader print on HDMI themselves.
- **Our firmware.** It writes `cmdline.txt` to `/chosen/bootargs` only after step I1. Broadcom's `start.elf` already does.
- **A panic after the display driver starts** shows on serial only, as in a normal boot.

## Test

QEMU direct boot:

```sh
scripts/build-image.sh --experiment quiet-boot
scripts/fw-direct-boot.sh --qemu --append quiet
```

Take screen dumps through a QEMU monitor during the boot. Results are on the PR.
