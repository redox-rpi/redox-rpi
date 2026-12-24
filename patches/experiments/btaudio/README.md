# Experiment btaudio: Bluetooth headphones as a sound output

Redox-rpi [#1497](https://github.com/redox-rpi/redox-rpi/issues/1497) step 8, on top of the experiment `sound`.

```text
program → /scheme/audio (audiod) → /scheme/audiohw   (jack or HDMI)
                                 → /scheme/btaudio   (btd: SBC → AVDTP → headphones)
```

- **`/scheme/btaudio`** (btd, `tools/bt/src/btaudio.rs`) takes PCM in the same format as `/scheme/audiohw`: 16-bit little endian, stereo, 44.1 kHz.
  - It encodes the PCM to SBC with `tools/sbc` and paces the media packets to the sample clock, so writers wait as they would for a sound card.
  - Opening it fails with ENODEV while no stream runs; a write after the stream ended fails with EPIPE.
  - `/scheme/btaudio/status` shows the stream, packets, frames, underruns and late packets.
- **audiod** (base 0287) has a file `/scheme/audio/output`, `hw` or `bt`. When a write to the headphones fails it logs one line and goes back to the sound card.
- **`audio-output bt`** switches to the headphones; `audio-output jack` and `audio-output hdmi` switch back. `bt` is not kept over a reboot yet (step 9).

The seam to AVDTP (step 7) is `BtAudio::start(Stream { config, payload_max, sink })` and `BtAudio::stop()`. Until AVDTP lands, the only stream is the test one: `btd --audio-only --fake-sink <file>` writes the SBC frames to a file.

## Checks

- Host: `cargo test --lib` in `tools/bt` (btaudio), `cargo test` in `tools/sbc-check` (`tone_report`).
- QEMU: `patches/experiments/btaudio/qemu-check.sh [image]` on an image built with `--experiment sound --experiment btaudio`.
  - It plays a 2 s tone through the fake sink and decodes the SBC frames with libsbc on the build host: every frame valid, one tone of 2 s without a gap, 1000 Hz, good SNR.
  - It also checks the switch back, and the fallback when btd goes.
