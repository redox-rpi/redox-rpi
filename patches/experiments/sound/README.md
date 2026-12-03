# Experiment: sound

Everything that makes sound, as one build option
([#841](https://github.com/redox-rpi/redox-rpi/issues/841); maintainer
decision 2026-11-29). An image built without it has no audio driver
service, no `audiod`, no `tone`, `volume` or `audiotop`, and no startup
sound. **On in the release options and in the desktop and visit images;
headless images (homenode-dev) leave it out.** Background:
[docs/topics/audio.md](../../../docs/topics/audio.md).

`config.toml` installs the packages `tone`, `volume`, `audiotop` and
**`startup-sound`** ([tools/startup-sound](../../../tools/startup-sound/README.md)),
which brings:

| What | Where |
|---|---|
| The headphone jack driver as `/scheme/audiohw` | `/usr/lib/init.d/19_audiohw.service`, runs `bcm2835-pwmaudiod` (`/usr/bin`) |
| `audiod` (`/scheme/audio`), after the driver | `/usr/lib/init.d/20_audiod.service` |
| The startup sound | `/usr/lib/startup-sound.ion`, `/usr/lib/init.d/21_startup-sound.service` |
| `sound-test`: test tones for a person at the screen, then the driver's counters | `/usr/bin/sound-test` (package startup-sound) |

On an image without `sound` (a headless lab card) `pkg install
startup-sound` adds the same files from the redox-rpi package repository
(maintainer, 2026-11-30: release images keep it built in; the package is
for images without the option).

The driver binaries stay in base, in `/usr/bin` with the other Pi root
programs (base `0156`); base patch `0157` took the driver and `audiod`
units out of base, so only this experiment starts
them. The experiment `hdmi-audio` replaces the jack driver with the HDMI
one through `/etc/init.d/19_audiohw.service`, which init takes over the
file of the same name in `/usr/lib/init.d`; it needs `sound`
(`scripts/build-image.sh` refuses it alone).

## Startup sound

Plays `tone chime` once after `audiod` starts, in the background. `off`
in `/etc/startup-sound` switches it off (no file: on); on images with `/` in RAM
(network and direct boot) the file on the data partition
(`/scheme/data/startup-sound`) wins, and the script waits up to 30 s for
that partition. It first restores the saved volume.

It plays only when the driver says the sound can be heard: the `output`
line of `/scheme/audiohw/stats` (base `0157` for the jack, hdmi-audio
`0003` for HDMI). Otherwise it writes one line and plays nothing:

| Line | When |
|---|---|
| `startup-sound: played (jack)` / `(hdmi)` | an output that can be heard |
| `startup-sound: skipped, no output can be heard: none (no headphone jack on this board (raspberrypi,model-zero-2-w))` | the jack driver on a board without a jack |
| `startup-sound: skipped, no output can be heard: none (hdmi: no display)` | HDMI without a display |
| `startup-sound: skipped, no output can be heard: none (PWM clock does not start (CM_PWMCTL 0x00000016) (QEMU?))` | QEMU (raspi3b keeps the PWM registers, not its clock) |
| `startup-sound: skipped, no output can be heard: none (no audio driver)` | no `/scheme/audiohw` |
| `startup-sound: off (<file>)` | switched off |

## Checks

- `patches/experiments/pwm-audio/qemu-check.sh` on an image with `sound`:
  the driver, `audiod`, the tools and the startup sound's QEMU line.
- `qemu-check-off.sh` here on an image without `sound`: no audio
  services, no startup sound, and no init error about a missing unit.
