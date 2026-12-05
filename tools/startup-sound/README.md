# startup-sound

The package of the startup sound and the audio services it needs
([#841](https://github.com/redox-rpi/redox-rpi/issues/841)). The
experiment `sound` installs it into the image (release images have it
built in); on an image built without `sound`, for example a headless lab
card, it can be added from the redox-rpi package repository:

```
pkg install startup-sound
```

and takes effect at the next boot. On a card root it stays; with `/` in
RAM it needs the `pkg-persist` experiment.

| File | What |
|---|---|
| `/usr/lib/init.d/19_audiohw.service` | the headphone jack driver (`bcm2835-pwmaudiod`, in base) as `/scheme/audiohw`; the experiment `hdmi-audio` replaces it through `/etc/init.d/19_audiohw.service` |
| `/usr/lib/init.d/20_audiod.service` | `audiod` (in base) as `/scheme/audio`, after the driver |
| `/usr/lib/init.d/21_startup-sound.service`, `/usr/lib/startup-sound.ion` | the chime (`tone chime`), once per boot, in the background |
| `/usr/bin/sound-test` | a few test tones for a person at the screen (low, middle, high, a sweep, left, right), then the driver's counters (#593) |

Dependencies: `tone` (the chime) and `volume` (the saved volume). There
is no sound file: `tone` makes the chime.

Needs an image whose base no longer starts the driver and `audiod` itself
(base patch 0157 of #841); on older images base already has
`20_audiod.service` and the package does not install.

The script plays only when the driver's `stats` say an output can be
heard, otherwise it writes one line saying why not, for example
`startup-sound: skipped, no output can be heard: none (no headphone jack
on this board (raspberrypi,model-zero-2-w))`. `off` in
`/etc/startup-sound` (or `/scheme/data/startup-sound` when `/` is in RAM)
switches it off; without that file it is on. Details:
[patches/experiments/sound/README.md](../../patches/experiments/sound/README.md).
