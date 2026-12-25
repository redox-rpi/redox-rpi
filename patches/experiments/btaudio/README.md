# Experiment btaudio: Bluetooth headphones as a sound output

Redox-rpi [#1497](https://github.com/redox-rpi/redox-rpi/issues/1497) steps 8 and 9, on top of the experiment `sound`.

```text
program → /scheme/audio (audiod) → /scheme/audiohw   (jack or HDMI)
                                 → /scheme/btaudio   (btd: SBC → AVDTP → headphones)
```

- **`/scheme/btaudio`** (btd, `tools/bt/src/btaudio.rs`) takes PCM in the same format as `/scheme/audiohw`: 16-bit little endian, stereo, 44.1 kHz.
  - It encodes the PCM to SBC with `tools/sbc` and paces the media packets to the sample clock, so writers wait as they would for a sound card.
  - Opening it fails with ENODEV while no stream runs; a write after the stream ended fails with EPIPE.
  - `/scheme/btaudio/status` shows the stream, packets, frames, underruns and late packets.
- **audiod** (base 0287) has a file `/scheme/audio/output`: `hw`, `bt` (headphones playing) or `bt waiting` (chosen, no stream).
  - While `bt` is chosen and no stream runs, the sound card plays and audiod tries to open `/scheme/btaudio` once a second, so it moves to headphones that btd connects (step 9: btd connects the last paired ones at boot and when they come back).
  - When a write to the headphones fails (stream ended, btd gone) it logs one line and plays to the sound card until a stream is there again.
- **`audio-output bt`** chooses the headphones and keeps the choice (`bt jack` or `bt hdmi` in the kept file, the wired output behind it); `audio-output restore` sets it again at boot. `audio-output jack` and `audio-output hdmi` leave the headphones.

The seam to AVDTP (step 7) is `BtAudio::start(Stream { config, payload_max, sink })` and `BtAudio::stop()`. Until AVDTP lands, the only stream is the test one: `btd --audio-only --fake-sink <file>` writes the SBC frames to a file.

## Checks

- Host: `cargo test --lib` in `tools/bt` (btaudio), `cargo test` in `tools/sbc-check` (`tone_report`).
- QEMU: `patches/experiments/btaudio/qemu-check.sh [image]` on an image built with `--experiment sound --experiment btaudio`.
  - It plays a 2 s tone through the fake sink and decodes the SBC frames with libsbc on the build host: every frame valid, one tone of 2 s without a gap, 1000 Hz, good SNR.
  - It also checks the waiting choice (sound card meanwhile), the pick-up when the stream starts, the switch back, the fallback when btd goes and the pick-up when it comes back.
