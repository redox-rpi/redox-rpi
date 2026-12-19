# Experiment: voltages

[rpi-open-firmware#139](https://github.com/redox-rpi/rpi-open-firmware/issues/139):
on the Pi Zero 2 W, the open firmware runs the ARM at 1000 MHz without
raising the core voltage, and Redox hangs or panics right after a raise to
1000 MHz. Broadcom's firmware ran the same card without a hang. To set the
core voltage as Broadcom's firmware does, the open firmware needs the value
it uses. This experiment reads it through the mailbox, on a card with
Broadcom's firmware.

```bash
scripts/build-image.sh --zero2w --experiment voltages
```

Base patch `0001` (`rpi-firmwared`): `/scheme/rpi-firmware/voltages`,
read only and not listed (`cat` it by name). One line per voltage the
firmware has, then the ARM clock:

```
core <value> min <min> max <max>
sdram_c <value> min <min> max <max>
sdram_p <value> min <min> max <max>
sdram_i <value> min <min> max <max>
arm_clock <rate in Hz> measured <measured rate in Hz>
```

The values are the raw answers of GET_VOLTAGE (`0x00030003`),
GET_MIN_VOLTAGE (`0x00030008`) and GET_MAX_VOLTAGE (`0x00030005`). The
mailbox documentation gives them in µV; older text describes an offset
from 1.2 V in steps of 25 mV. The Pi test reports the raw numbers. A
voltage the firmware does not have (`0x80000000`) is left out. The ARM
clock comes from GET_CLOCK_RATE and GET_CLOCK_MEASURED (`0x00030047`), in
the same snapshot.

Nothing is written; the file is for reading only. Under the open firmware
the voltage tags have no answer yet, so the lines may be missing there.

Test: a card with Broadcom's firmware on the Zero 2 W. Read the file at
idle (the governor at its minimum) and under load at 1000 MHz.
