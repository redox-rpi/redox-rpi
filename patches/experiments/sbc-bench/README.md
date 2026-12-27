# Experiment: sbc-bench

For step 6 of [#1497](https://github.com/redox-rpi/redox-rpi/issues/1497)
(Bluetooth headphones): the package `sbc` from [`tools/sbc`](../../../tools/sbc/),
our SBC encoder, with its command `sbc-encode`. It measures how much of one
core the encoder needs on the Pi.

```
scripts/build-image.sh --experiment sbc-bench ...
```

or `--pkg-only sbc-bench` to build only the package for the package
repository (`pkg install sbc`).

On the Pi:

```
sbc-encode --bench 120                 # A2DP default: 44.1 kHz joint stereo, bitpool 53
sbc-encode --bench 120 -r 48000
sbc-encode --bench 120 -m mono
```

Each run encodes the given seconds of a synthetic test signal and prints
the time it took, as a share of one core and as a multiple of real time.

`sbc-encode in.wav out.sbc` encodes a 16-bit WAV file; libsbc's or
BlueZ's decoders can play the result back on another machine.
