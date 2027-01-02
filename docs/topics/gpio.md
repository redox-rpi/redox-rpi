# GPIO, I2C and other Pi peripherals

## State

- GPIO, I2C and SPI drivers start at boot (base patches `0045`–`0048`,
  v0.8.0; Pi test #99 passed 21 of 21 without wiring):
  - [#38](https://github.com/redox-rpi/redox-rpi/issues/38) `bcm2835-gpiod`: the 54 pins as `/scheme/gpio`
    (`<pin>/mode`, `value`, `pull`, and the `pins` table); the 3B+ power
    LED as `/scheme/rpi-firmware/power_led`. See
    [gpio](../../patches/experiments/gpio/README.md).
  - [#39](https://github.com/redox-rpi/redox-rpi/issues/39) `bcm2835-i2cd`: I2C bus 1 (pins 3 and 5) as
    `/scheme/i2c`, and the `i2c` tool (`detect`, `dump`, `get`, `set`). See
    [i2c](../../patches/experiments/i2c/README.md).
  - [#42](https://github.com/redox-rpi/redox-rpi/issues/42) `bcm2835-spid`: SPI0 (pins 19, 21, 23, 24, 26) as
    `/scheme/spi`, and the `spi` tool. See
    [spi](../../patches/experiments/spi/README.md).
- Pins and PWM from Rust and the shell
  ([#1334](https://github.com/redox-rpi/redox-rpi/issues/1334),
  [#1356](https://github.com/redox-rpi/redox-rpi/issues/1356)): see
  [Library, `gpio` command and PWM](#library-gpio-command-and-pwm).
- [`nowire-check.py`](../../patches/experiments/gpio/nowire-check.py) checks
  all three on a Pi without wiring or a person; each experiment directory
  keeps its `qemu-check.sh`.

## Library, `gpio` command and PWM

The library [`rpi-gpio`](../../tools/rpi-gpio/src/lib.rs) and the command
`gpio` use the pins through `bcm2835-gpiod`. Pins have their GPIO (BCM)
number. Only root may change a pin.

```
gpio                     all pins: number, mode, level
gpio get 27              the level; changes nothing
gpio set 17 1            output, high
gpio in 27 up            input with pull up, prints the level
gpio pwm 18 20000 60     20 kHz, high 60 % of the time, until Ctrl+C
```

- **One program per pin.** The others get `EBUSY`, also through the files
  in `/scheme/gpio/<pin>/`. `/scheme/gpio/status` shows who holds a pin. It
  is free again when the program ends, also by a crash.
- **After the program:** an output keeps its level. A PWM pin goes to 0, so
  a motor stops.
- **PWM is beta:** not measured with an instrument and not tested with a
  motor. The Pi 3B+ comes first. Beta ends after a report from someone with
  a real motor or a measuring device (#1356).
- **PWM pins:** GPIO 12 and 18 share one channel, GPIO 13 and 19 the other.
  Two pins on different channels run at the same time, each with its own
  frequency from 1 Hz to 1 MHz.
- **Duty steps:** the clock is 100 MHz (75 MHz on the Pi 4 and 400), so a
  period at 20 kHz has 5000 (3750) steps.
- **Headphone jack or PWM:** the jack of the Pi 3 uses both channels. While
  it is the chosen output, also when nothing plays, PWM is refused
  (`audio-output hdmi` frees it). While a program uses PWM,
  `audio-output jack` is refused. Sound over HDMI does not use the PWM.
- **A motor needs a driver board and its own supply**, with the grounds
  connected. Never connect a motor to a pin: a pin gives a few mA. Example:
  [`motor.rs`](../../tools/rpi-gpio/examples/motor.rs).

The commands between library and driver are in `wire.rs`, in the driver
(base patch `0328`) and in the library; a test compares the two.

## In progress

- The files `mode`, `value` and `pull` still take writes for pins nobody
  holds. They become read-only when `bcm2835-i2cd`, `bcm2835-spid`,
  `bcm2835-btuartd` and `tools/bt` use the library (#1334).

- Pi tests #38–#40 need a person and wiring: LEDs watched, a DS3231 module
  on pins 1/3/5/6, a jumper from pin 19 to 21. Until then, chip select
  lines, real I2C devices and the LEDs as seen are untested on the Pi.
- The DS3231 as the system clock at boot: branch `ds3231`, with the
  [time](time.md) topic.
- Bluetooth (#54, [firmware](firmware.md)) uses `bcm2835-gpiod` for its
  pins; its branch still applies `gpio` as an experiment and moves on top
  of these defaults after the merge.

## Later

- I2C bus 0, interrupts instead of polling, transfers without a register
  number.
- SPI1 and SPI2 (the auxiliary SPI), SPI with DMA.
- GPIO edge events (interrupts), 1-Wire.
