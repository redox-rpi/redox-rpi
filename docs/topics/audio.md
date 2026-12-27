# Audio

Sound on the Pi 3B+: what Redox already has, how the Pi makes sound, and
a plan that starts with the headphone jack through PWM. Written
2026-11-07 before any work started. The PWM driver is
[#250](https://github.com/redox-rpi/redox-rpi/issues/250), planned for
**v0.4.0 as a beta** (maintainer, 2026-11-07): A1 and A2 tested on the Pi
are enough; A3 and polish may follow in a later release.

## State

- **Sound from the headphone jack, beta** (v0.4.0,
  [#250](https://github.com/redox-rpi/redox-rpi/issues/250), PR #251):
  `bcm2835-pwmaudiod` (base patch `0086`) offers `audiohw`, and `audiod`
  runs on the Pi again (base `0030` no longer leaves it out). `tone -s 3 >
  /scheme/audio` plays a test tone. **Beta:** about 11 usable bits, one
  fixed format (44.1 kHz s16 stereo), the PWM never stops after silence
  yet, a faint hiss when quiet, and the boot click is not checked yet.
- **Startup sound, volume and Sopwith sound, Pi-tested** (v0.5.0,
  [#292](https://github.com/redox-rpi/redox-rpi/issues/292)): `tone
  chime`, our own generated chord (C, E, G, C, about 1.8 s), plays once
  per boot after `audiod` starts, in the background
  (`21_startup-sound.service`, oneshot_async). `off` in
  `/etc/startup-sound` switches it off; on network and direct boot, where
  `/` lives in RAM, `startup-sound` on the data partition
  (`/scheme/data/startup-sound`) wins. `reboot` and the new `poweroff`
  (tools/reboot; halts, then pull the power) first write
  `/scheme/audiohw/stop`, which ramps the outputs down to 0 V over 50 ms,
  so neither the reset nor pulling the power afterwards clicks. After the
  prebuilt `shutdown`, or pulling the plug while running, it still clicks.
  Pi test 335 (release-options image `v0.5.0-dev-24-g3a763e93+xb2f0`)
  passed: the chime plays once, `off` and the saved volume on the data
  partition hold across a reboot, Sopwith's sound reaches the driver,
  `stop` ramps to 0 V, boot 38–39 s with or without the chime. #314 had
  failed before the fix: ion's `test` has no `!`, so the script never
  waited for the data partition. Listening (row 315) at the next visit.
- **`volume` command, Pi-tested (335)**
  ([#336](https://github.com/redox-rpi/redox-rpi/issues/336), same PR):
  shows and sets the volume and keeps it across reboots; restored before
  the startup sound. The driver's `stats` count `loud_chunks` and `peak`,
  so tests tell sound from silence without listening.
- **Quiet when idle (A3)** (PR #354, base `0170`): after 3 s of silence
  the driver ramps the jack down to 0 V and stops the PWM, so there is no
  hiss between sounds; the next sound ramps it up again (46 ms). `audiod`
  keeps writing silence, paced by the clock meanwhile. `stats` shows
  `idle` and `sleeps`.
- **Sound in SDL games, Pi-tested (335)**
  ([#335](https://github.com/redox-rpi/redox-rpi/issues/335)): SDL2's
  Redox audio driver writes to `/scheme/audio` and is already built in;
  Sopwith opens it at start, and its title tune reaches the driver
  (`loud_chunks` 133 → 1553). No code needed. With A3 (PR #354, the PWM
  sleeps after 3 s of silence) Sopwith wakes the sleeping driver: QEMU
  `qemu-sdl-check.sh` 6/6 (2026-11-13); Pi row 399: asleep at the
  desktop, Sopwith wakes it (`loud_chunks` 133 → 5851, `dma_faults 0`),
  asleep again after Sopwith (SIGTERM does not end Sopwith, #405). Nobody has listened
  yet: row 315 (new card with #354, step 7 for the hiss and clicks),
  waiting for a visit.
- **Sound is a build option** ([#841](https://github.com/redox-rpi/redox-rpi/issues/841),
  maintainer decision 2026-11-29): the experiment
  [`sound`](../../patches/experiments/sound/README.md) brings the audio
  driver unit, `audiod`, `tone`, `volume`, `audiotop` and the startup
  sound; an image without it has none of them. On in the release options,
  the nightly stable image and the desktop visit image; off in headless
  images. The drivers write `output jack`, `output hdmi` or `output none
  (<why>)` in their `stats`, and the startup sound plays only when an
  output can be heard, else it writes one line saying why it skipped.
- **One driver for the jack and HDMI**
  ([#617](https://github.com/redox-rpi/redox-rpi/issues/617), v0.9.0,
  base `0171`): `bcm2835-audiohwd` replaces `bcm2835-pwmaudiod` and
  `bcm2835-hdmiaudiod`. It sets up every output the board has at start
  (jack and HDMI on the 3B+, HDMI only on the Zero 2 W and the Pi 400)
  and switches at run time: `sudo audio-output jack` or `hdmi`
  (`/scheme/audiohw/output`), kept across reboots. After boot plays
  `audio=` from `cmdline.txt`, else `/etc/audio-output`, else HDMI; a
  kept choice follows from the startup sound. The experiment `sound`
  installs everything; the names `hdmi-audio` and `pwm-audio` are
  accepted and do nothing. Design: [the plan below](#plan-one-driver-for-the-jack-and-hdmi);
  QEMU check: [`sound/qemu-check.sh`](../../patches/experiments/sound/qemu-check.sh).
  Pi test 839 (3B+, `v0.8.0-dev-107-g4f1a894e+x3ab3`) passed: jack/HDMI
  switches while a tone plays (rate within 0.12 %, no DMA, PWM or MAI
  faults), the kept choice across a reboot, `audio=jack` from the command
  line. Pi test 840 (Zero 2 W card) passed: HDMI only, the startup sound
  and `tone` heard on HDMI, `audio-output jack` refused.
- **HDMI audio** ([#423](https://github.com/redox-rpi/redox-rpi/issues/423),
  high priority: the Zero 2 W has no jack), now the HDMI output of
  `bcm2835-audiohwd`; before #617 the experiment `hdmi-audio` with its own
  driver `bcm2835-hdmiaudiod`. It programs only the audio part
  of the HDMI block, as Linux `vc4_hdmi.c` does (see
  [HDMI audio](#hdmi-audio)). The firmware keeps the picture.
  - Tests so far: 15 host tests; QEMU 18/18 (2026-11-14). QEMU has no
    HDMI, so the driver plays to the clock there.
  - Pi row 417 (automated, NanoKVM) checks that the HDMI block takes the
    samples.
  - Listening on a monitor with speakers is described in the issue and
    is not queued yet.
- **Listened to (#280):** the CPU tone, the tone through `audiod`, 440 Hz
  in the left ear only (so left and right are right), the sweep and
  volume 100 all played; a faint hiss at idle and a little crackle (cheap
  headphones, maybe). A WAV file of the user's (s16le, 44.1 kHz, stereo)
  played through `cat > /scheme/audio`. After 44 minutes: 44 008
  frames/s, no DMA faults or PWM errors.
- **Tested:** Pi test #283 passed (44 111 frames/s, no DMA faults or PWM
  errors, real-time playback through `audiod`, about 1 % of a core for
  the driver and 3 % for `audiod`). #279 had found half speed; #281
  showed the two channels take turns on the FIFO, so the range is 2834.
  QEMU has no PWM clock: there the driver plays to a timer
  ([`qemu-check.sh`](../../patches/experiments/pwm-audio/qemu-check.sh)).
- **The hardware is there.** The 3.5 mm jack is fed by the SoC's PWM
  block; HDMI can carry sound; the GPIO header has an I2S port for DAC
  boards.

## What Redox has

Redox has a small audio stack in `base`, made of two layers that talk
through schemes:

```
program ──write──▶ /scheme/audio ──▶ audiod (mixer) ──write──▶ /scheme/audiohw ──▶ hardware driver
                   (one handle per sound)          (512-frame chunks)
```

- **`audiod`** (`base/audiod`, about 300 lines) offers `/scheme/audio`.
  Every program that opens it gets its own buffer; `audiod` mixes all of
  them into chunks of 512 stereo frames and writes each chunk to
  `/scheme/audiohw`. It also offers `/scheme/audio/volume` (0–100; the
  volume is applied as a cube, to follow how loudness is heard). After
  start-up it drops into a namespace with only `memory` and `rand`.
- **The format is fixed:** signed 16-bit, little endian, two channels,
  44 100 Hz. Nothing in the scheme says so; it is what the drivers set up
  and what programs write. There is no resampling and no format
  negotiation.
- **A hardware driver** registers the scheme `audiohw` and takes writes of
  exactly 2048 bytes (512 frames × 4 bytes). When its queue is full it
  answers `EWOULDBLOCK` and `audiod` waits. A driver may also offer
  `audio_shm`, a shared-memory ring (`redox_rings`), so the chunks are not
  copied through a syscall (`ihdad` does; `audiod` falls back to plain
  writes otherwise).
- **Three drivers, all for PCs:**

| Driver | Hardware | Size |
|---|---|---|
| `ihdad` | Intel High Definition Audio (most PCs since 2004) | about 2 500 lines |
| `ac97d` | AC'97 (older PCs, QEMU `-device AC97`) | about 460 lines |
| `sb16d` | Sound Blaster 16 (ISA, QEMU `-device sb16`) | about 350 lines |

  All three are PCI or ISA devices started by `pcid`, with a ring of
  buffers that the sound chip reads by itself (bus master DMA). `ac97d`
  is the closest model for a Pi driver: one output, 32 sub-buffers of
  2048 bytes, an interrupt when one has been played.
- **Programs:** anything that writes raw samples to `/scheme/audio`, for
  example the Redox ports of SDL, which have an audio backend for it.
  `cat sound.raw > /scheme/audio` plays a raw file.

So a Pi driver only has to provide `audiohw`; the mixer, the volume and
the programs stay as they are.

## How the Pi makes sound

### The headphone jack: PWM

The 3B+ has no sound chip for the jack. Two PWM channels of the SoC make
the left and right signal, and a filter on the board turns them into an
analogue signal:

```
samples in RAM ─▶ DMA controller ─▶ PWM FIFO ─▶ PWM0 / PWM1 ─▶ GPIO 40 / 41 ─▶ RC low-pass + buffer ─▶ jack
                  (DREQ 5)                       (clock from the clock manager)
```

- **PWM:** each output switches between 0 V and 3.3 V many times per
  sample; the share of time it is high (the duty cycle) is the sample
  value. The low-pass filter on the board averages that into a voltage.
- **Registers** (BCM2835 ARM Peripherals, chapter 9; the 3B+ is the same):
  the PWM block at bus `0x7E20_C000` (ARM `0x3F20_C000`). `CTL` turns the
  channels on and selects the FIFO and mark-space mode, `RNG1`/`RNG2` set
  the range (the number of clock ticks per sample period), `FIF1` is the
  FIFO both channels read from (left and right words in turn), `STA`
  shows FIFO full or empty and errors, and `DMAC` turns on the DMA
  request with its thresholds.
- **Pins:** GPIO 40 (PWM0) and 41 (PWM1), function ALT0. They go only to
  the jack, not to the 40-pin header. `bcm2835-gpiod` already sets pin
  functions.
- **Clock:** the PWM clock comes from the clock manager (`CM_PWMCTL` and
  `CM_PWMDIV`, written with the password `0x5A`), with PLLD (500 MHz on
  the Pi 3) as its source. The clock manager is not in the datasheet's
  PWM chapter; its registers are documented by the community and in the
  devicetree bindings.
- **Resolution:** with both channels on the FIFO, the FIFO gives one word
  per range period, to the two channels in turn (measured on the Pi, test
  #281). So a stereo frame takes two periods and the range is clock ÷
  (2 × sample rate): at 250 MHz (PLLD divided by 2) and 44.1 kHz that is
  2834 steps, about 11.5 bits (the first try with 5669 played at half
  speed, #279). A 500 MHz clock (PLLD undivided) would give 5669 steps
  again; untested. The analogue part adds noise anyway, so expect about
  11 usable bits: fine for system sounds and speech, average for music. Oversampling with noise
  shaping can improve it later, at a higher CPU cost.
- **The DMA controller** feeds the FIFO: a ring of control blocks that
  points back to its start, paced by the PWM's DMA request (`PERMAP` 5).
  The driver refills one half of the buffer while the other half plays.
  Our [DMA plan](dma.md) covers the controller; audio is its third user
  after sdhost (channel 4) and the framebuffer blits (channel 5). The
  plan keeps channels 2 and 0 free "for SPI or audio".
- **Pops:** the outputs rest at 0 V, playing silence means half the
  range (1.65 V). Jumping between the two clicks in the headphones, so
  the driver ramps slowly up to the middle when it starts and down when
  it stops.
- **The fourth ring of the jack (TRRS)** carries composite video from the
  VideoCore's video encoder, not sound. Not part of this plan.

The firmware does not touch the PWM block unless Linux asks it to play
sound through VCHIQ, so a driver of ours owns it fully. It also works
with our own [open firmware](open-firmware.md), which brings no audio
service at all.

### HDMI audio

The HDMI output can carry sound next to the picture. Linux has two ways:

- `bcm2835-audio` sends samples over **VCHIQ** to the closed firmware,
  which plays them on HDMI or the jack. This is what the old wish list
  meant.
- The Linux `vc4` display driver plays HDMI sound **itself**: the samples
  go by DMA into the HDMI block's audio FIFO (MAI), and the driver sets the
  audio info frames.

The audio registers don't depend on who set the timing. Linux plays sound
whenever the output is in HDMI mode rather than DVI mode. So
The HDMI output of `bcm2835-audiohwd` (#423, formerly `bcm2835-hdmiaudiod`) leaves the picture to the firmware and needs
no `vc4d`. It sets:
- the MAI FIFO in the HD block (`0x7e808000`): reset, thresholds, format,
  and the sample clock `MAI_SMP` from the HSM clock
- in the HDMI core (`0x7e902000`): the channel map, the audio packets,
  N/CTS from the pixel clock, and the audio info frame in packet RAM
- DMA channel 0, DREQ 17, into `MAI_DATA`

The samples go as IEC958 subframes: preamble, the 16-bit sample in bits
12–27, the channel-status bit, and parity.

On the Pi 3B and 3B+ the HDMI hotplug line hangs on the firmware GPIO
expander, not on the HDMI core, whose hotplug bit stays 0
([#868](https://github.com/redox-rpi/redox-rpi/issues/868), base `0296`).
`rpi-firmwared` reads it as `/scheme/rpi-firmware/hdmi_hotplug`
(expander pin 4, active low, as Linux), and the driver counts it as
hotplug. Its stats show `hotplug_now` (either source), `hotplug_core` and
`hotplug_firmware`.

Open risk: the firmware may program HDMI again on a hotplug. The driver
checks its registers every 10 ms and sets them again when they change.

### I2S on the GPIO header

The PCM/I2S block (bus `0x7E20_3000`) sends digital audio on GPIO 18–21
(header pins 12, 35, 38, 40) to a DAC board. A board with a PCM5102A chip
(a few euros) needs no set-up over I2C; HiFiBerry-style boards with a
PCM5122 also need a few I2C writes (`bcm2835-i2cd` exists). Same DMA
pattern as PWM (`PERMAP` 2 for transmit). Best sound quality of all ways,
with little code.

### USB sound cards

Class-compliant USB sound cards (UAC 1) work on every OS without a vendor
driver. They need isochronous transfers in `dwc2d`, and they share the
one USB 2.0 port with Ethernet and the other USB devices.

## Ways compared

| Way | Needs | Depends on the closed firmware | Quality | Size |
|---|---|---|---|---|
| **PWM, headphone jack** | driver for clock, PWM, DMA; `audiod` on | no | about 11 bits | small to medium |
| I2S DAC board | driver for PCM/I2S and DMA, optional I2C | no | 16–24 bits | small to medium |
| HDMI through `vc4d` | `vc4d` owning HDMI, MAI FIFO, info frames | no | 16–24 bits | medium, after `vc4d` |
| USB sound card | isochronous transfers in `dwc2d`, USB audio class | no | 16–24 bits | large |
| VCHIQ, like Linux | VCHIQ protocol and its audio service | **yes** | jack and HDMI | large |

PWM comes first: it needs no extra hardware, every 3B+ has the jack, the
driver is small, and it builds on pieces we have (`bcm2835-gpiod`, the DMA
plan). I2S is the natural second step, with the same DMA code. VCHIQ is
no longer needed for sound; it stays on the wish list for the camera and
the video decoder.

## Plan: PWM driver

A new driver `bcm2835-pwmaudiod` in our base patches, started from the
devicetree (`/soc/pwm@7e20c000`), offering `audiohw`.

1. **A1, tone without DMA (a few days).** Set GPIO 40/41 to ALT0, start
   the PWM clock, set the range, and let the CPU write a 1 kHz sine into
   the FIFO while `STA` says it has room. Proves pins, clock and PWM. The
   CPU is busy all the time; that is fine for a first test.
2. **A2, `audiohw` with DMA (1–2 weeks).** A ring of control blocks over
   an uncached `Dma` buffer (step 1 of the DMA plan is enough: the driver
   owns the buffer, and 44.1 kHz stereo is only about 350 KB/s of
   writes). Take channel 2 if it is in the devicetree mask. Convert each
   512-frame chunk from `audiod` into PWM values; answer `EWOULDBLOCK`
   when the ring is full; an interrupt (or polling `CS`) when a half has
   played. Turn `audiod` back on for `raspi3bp` (drop the condition from
   patch `0030`). Then `cat sound.raw > /scheme/audio` plays.
3. **A3, behaviour (a few days).** Ramp against pops, silence on underrun
   instead of repeating old data, stop the PWM after a while without
   sound, a short report in the boot log (clock, range, channel). Measure
   the CPU time while playing.
4. **A4, later.** Oversampling with noise shaping; other sample rates;
   the `audio_shm` ring; then I2S on top of the same DMA module.

How A1 and A2 came out (experiment `pwm-audio`, #250):

- **One driver for both stages.** A1 is the file `/scheme/audiohw/tone`
  (`echo 3 > /scheme/audiohw/tone`): the driver holds the DMA ring and
  writes a 1 kHz sine into the FIFO with the CPU, and reports how many
  frames per second the PWM took. That measures the clock and the range
  without anyone listening.
- **A2:** 8 slots of 512 frames (about 93 ms), one control block per slot,
  the last pointing back to the first. No interrupt: a 10 ms timer reads
  `CONBLK_AD`, fills each played slot with silence and retries writes
  waiting for room. So two parts of A3 are already in: an underrun plays
  silence, and the ring starts with a 46 ms ramp from 0 V to the middle.
  `/scheme/audiohw/stats` has the measured rate, underruns and error
  counters.
- **Kernel patch `0050`** (cache clean over new DMA memory, from `rpi-fb`)
  is in the experiment too; the DMA plan wants it with the first DMA
  driver on `main`.
- **QEMU** keeps the PWM registers but has no PWM clock, and its DMA model
  would run an endless ring at once. The driver detects the missing clock
  and plays the ring to the timer instead, which is enough to test
  `audiod` and the scheme.
- **Tool `tone`** writes test sound (sine, sweep, one channel) for
  `/scheme/audio`. Rust's `stdout` is line buffered and splits binary data
  at `0x0a` bytes; `audiod` takes whole frames only, so the tool writes
  to file descriptor 1 directly.

Rules: hardware documentation (the BCM2835 ARM Peripherals datasheet and
its errata, the devicetree bindings) is fine to use. Code from GPL drivers
(Linux `pwm-bcm2835`, `bcm2835-audio`, `vc4_hdmi`) and from GPL bare-metal
libraries (Circle) is not.

## Plan: one driver for the jack and HDMI

Design note for [#617](https://github.com/redox-rpi/redox-rpi/issues/617)
(v0.8.0), written 2026-11-29 before the work started. The maintainer
asked (2026-11-29) for one BCM2835 audio driver with both outputs,
switchable at run time, a boot default, and HDMI only on boards without a
jack. The sound option it builds on is
[#841](https://github.com/redox-rpi/redox-rpi/issues/841) (experiment
`sound`).

### How upstream handles several devices

It doesn't. In upstream `base` (checked at 3f3e9c8, 2026-11-28) every
audio driver (`ihdad`, `ac97d`, `sb16d`) registers the same scheme
`audiohw`, and `audiod` opens `/scheme/audiohw` once at start. A second
driver can't register the name, and nothing picks one device over
another. `ihdad` picks its output pin inside the driver. So one driver
that switches its output inside itself fits upstream: `audiod`, `volume`,
SDL and every program stay unchanged, and nothing needs to go upstream.

### Shape

- **One driver, `bcm2835-audiohwd`**, in place of `bcm2835-pwmaudiod`
  (base `0086`) and `bcm2835-hdmiaudiod` (experiment `hdmi-audio`). It
  owns `/scheme/audiohw` for its whole life. Inside:
  - a **core**: the scheme (2048-byte writes, `EWOULDBLOCK` when full),
    a queue of chunks, the 10 ms timer, `stats`, `tone`, `stop`, the
    loudness counters. Both drivers have this today, almost line for line.
  - two **outputs** behind one trait: `pwm` (the jack: PWM0/1, DMA
    channel 2, DREQ 5) and `hdmi` (VC4 on the BCM2835/2837, the two vc5
    ports on the BCM2711; DMA channel 0, MAI). Each keeps its own DMA ring
    and sample format (PWM words, IEC958 subframes) and turns the core's
    s16 chunks into it. Only one output runs at a time.
- **Which outputs a board has:** HDMI on every board. The jack only where
  the board has one: not on the Zero family, the Pi 400 or the compute
  modules (the devicetree's root `compatible`, as `0157` of #841 does). On
  the BCM2711 the jack stays off for now (the Pi 4 audio pins differ),
  which also replaces the `pwmaudiod` step-aside in experiment `pi400`.

### Switching at run time

`/scheme/audiohw/output`:

| Access | What |
|---|---|
| read | `output hdmi` (the active one), `outputs jack hdmi` (what the board has), `default hdmi (<where it came from>)` |
| write `jack` or `hdmi` | switch now |

A switch ramps the running output down over 50 ms (as `stop` does
today), stops its DMA channel and block, starts the other output (the
PWM ramps up from 0 V) and goes on with the queued chunks. A gap of up to
one ring (93 ms) is fine. Writes that arrive meanwhile wait as when the
ring is full. Asking for an output the board doesn't have fails with
`ENODEV`, and the old output keeps playing. `stats` keeps the `output`
line from #841, so the startup sound and the tests read it as now.

### Boot default

The driver starts before the data partition is mounted, so it takes its
first choice from what is there at start, and a saved choice comes after:

1. `audio=jack` or `audio=hdmi` on the firmware command line
   (`cmdline.txt`). The driver reads it from the devicetree's `/chosen
   bootargs`, where the firmware puts it (on network boot U-Boot's
   `bootargs`), as `dwc2d` does for `RPI_ETH_SPEED`. (The plan first named
   the `rpi-firmwared` tag `0x00050001`; `bootargs` needs no change there.)
2. Else `/etc/audio-output` (one word).
3. Else **HDMI** (maintainer, 2026-11-29: as in v0.6 and v0.7).

A new small command **`audio-output`** (tools/, in experiment `sound`)
shows the outputs, switches (`audio-output jack`) and saves the choice
where `volume` saves the volume: `/scheme/data/audio-output` on images
with `/` in RAM, else `/etc/audio-output`. `audio-output restore` runs
in the startup sound script next to `volume restore`, before the chime,
so a saved choice wins over 1–3. A board without the saved output keeps
its default and says so in one line.

### What goes away

- The experiment `hdmi-audio` (its driver code becomes the `hdmi`
  output); `scripts/build-image.sh` keeps accepting the name and does
  nothing with it, as with `pwm-audio`.
- The separate `bcm2835-pwmaudiod` and `bcm2835-hdmiaudiod` binaries and
  the `/etc/init.d/19_audiohw.service` override; `sound` starts the one
  driver.

### Tests

- Host tests for the core: the switch sequence, the boot-default
  precedence, the board table; the existing ring, IEC958 and register
  tests carry over.
- QEMU: both outputs play to the clock there. Start, `audio-output` both
  ways while `tone` plays, the chime, `stop`, no lost writes, no panic.
- Pi 3B+, automated: switch jack → HDMI → jack while sound plays; per
  output `loud_chunks` grows, `dma_faults` 0, the rate within 1 %; HDMI
  checked with the NanoKVM. The boot default from `cmdline.txt` and from
  the saved file.
- Listening, person: jack and HDMI on the 3B+, switching back and forth
  (clicks?), the chime after a reboot on the saved output.
- Zero 2 W card (the maintainer's OK): HDMI only, `audio-output jack`
  refused with a clear line.

### Open

- An `auto` choice (HDMI when a display with audio is connected, else
  the jack) and following a hotplug are left for later.
- The chime goes to the chosen output only. Playing on both at once is
  not planned.

## Testing

Nobody can hear the Pi from the test rack, and the NanoKVM captures only
HDMI. Two ways:

- **Automatic (proposed):** a cheap USB sound card with a line input on
  the build server, a cable from the Pi's jack to it. The test plays a known
  tone or sweep on the Pi, records it on the build server, and checks the
  frequency, the level and the noise with a small script. Needs about
  10 euros of hardware and a cable, plugged in once by the maintainer.
- **By ear:** a person with headphones, bundled with other person tests
  ([prepare person tests](../test-plan.md)).

In QEMU `raspi3b` the PWM block is not emulated, so only the driver's
start-up and the `audiohw` scheme can be checked there; the sound needs
the Pi.

## Other Pi models

- **Zero 2 W:** no jack. PWM still works on header pins (GPIO 12/13 or
  18/19, ALT0/ALT5) with an external filter; I2S works the same as on the
  3B+.
- **Pi 4:** the same PWM jack on GPIO 40/41 and the same blocks, at the
  Pi 4's peripheral addresses (from the devicetree).
- **Pi 5:** no jack at all. Sound goes through HDMI or I2S in the RP1 chip,
  a new driver.

## Later

- HDMI audio through `vc4d`, once it owns HDMI.
- USB sound cards, once `dwc2d` has isochronous transfers.
- Input: a microphone through I2S or USB (`audiod` has no input side yet,
  that would be upstream work).
