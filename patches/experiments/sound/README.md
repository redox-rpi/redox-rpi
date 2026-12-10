# Experiment: sound

Everything that makes sound, as one build option
([#841](https://github.com/redox-rpi/redox-rpi/issues/841); maintainer
decision 2026-11-29). An image built without it has no audio driver
service, no `audiod`, no `tone`, `volume` or `audiotop`, and no startup
sound. **On in the release options and in the desktop and visit images;
headless images (homenode-dev) leave it out.** Background:
[docs/topics/audio.md](../../../docs/topics/audio.md).

`config.toml` installs the packages `tone`, `volume`, `audio-output`, `audiotop` and
**`startup-sound`** ([tools/startup-sound](../../../tools/startup-sound/README.md)),
which brings:

| What | Where |
|---|---|
| The sound driver as `/scheme/audiohw`: headphone jack and HDMI | `/usr/lib/init.d/19_audiohw.service`, runs `bcm2835-audiohwd` (`/usr/bin`) |
| `audiod` (`/scheme/audio`), after the driver | `/usr/lib/init.d/20_audiod.service` |
| The startup sound | `/usr/lib/startup-sound.ion`, `/usr/lib/init.d/21_startup-sound.service` |
| `sound-test`: test tones for a person at the screen, then the driver's counters | `/usr/bin/sound-test` (package startup-sound) |

On an image without `sound` (a headless lab card) `pkg install
startup-sound` adds the same files from the redox-rpi package repository
(maintainer, 2026-11-30: release images keep it built in; the package is
for images without the option).

The driver binary stays in base, in `/usr/bin` with the other Pi root
programs (base `0156`); base patch `0157` took the driver and `audiod`
units out of base, so only this experiment starts them.

## Jack or HDMI

Since #617 one driver, `bcm2835-audiohwd` (base `0171`), serves every
output the board has: the headphone jack and HDMI on the 3B+, HDMI only on
the Zero 2 W and the Pi 400. One output plays at a time:

```
audio-output          # output, outputs of this board, boot default
sudo audio-output jack
sudo audio-output hdmi
```

A switch takes effect at once and is kept (`/etc/audio-output`, or
`/scheme/data/audio-output` on images with `/` in RAM); the startup sound
runs `audio-output restore` at boot. `audio=jack` or `audio=hdmi` in
`cmdline.txt` sets the output after boot and wins over a kept choice.
Without either, HDMI plays. The former experiments `pwm-audio` and
`hdmi-audio` are still accepted as names and do nothing.

## Startup sound

Plays `tone chime` once after `audiod` starts, in the background. `off`
in `/etc/startup-sound` switches it off (no file: on); on images with `/` in RAM
(network and direct boot) the file on the data partition
(`/scheme/data/startup-sound`) wins, and the script waits up to 30 s for
that partition. It first restores the saved volume.

It plays only when the driver says the sound can be heard: the `output`
line of `/scheme/audiohw/stats` (base `0171`). Otherwise it writes one line and plays nothing:

| Line | When |
|---|---|
| `startup-sound: played (jack)` / `(hdmi)` | an output that can be heard |
| `startup-sound: skipped, no output can be heard: none (hdmi: no display)` | HDMI without a display |
| `startup-sound: skipped, no output can be heard: none (no HDMI output at 0x3f902000 (QEMU, or no display at boot?))` | QEMU (raspi3b has no HDMI block; HDMI is the boot default) |
| `startup-sound: skipped, no output can be heard: none (no audio driver)` | no `/scheme/audiohw` |
| `startup-sound: off (<file>)` | switched off |

## Checks

- `patches/experiments/pwm-audio/qemu-check.sh` on an image with `sound`:
  the driver, `audiod`, the tools and the startup sound's QEMU line.
- `qemu-check-off.sh` here on an image without `sound`: no audio
  services, no startup sound, and no init error about a missing unit.
