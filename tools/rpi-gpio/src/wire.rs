//! The commands of `bcm2835-gpiod` (redox-rpi #1334, #1356). Opening one of
//! these paths for reading and writing takes the hardware for one program;
//! closing it, also when the program crashes, gives it back:
//!
//! - `/scheme/gpio/<pin>/gpio`: the pin, for input and output
//! - `/scheme/gpio/<pin>/pwm`: the pin and its PWM channel
//!
//! A command is a `call` with the metadata `[command, argument]` and room
//! for an 8-byte little endian answer. The same file is in
//! `tools/rpi-gpio` of redox-rpi; a test there compares the two.

/// Make the pin an input.
pub const INPUT: u64 = 1;
/// Make the pin an output at level 0 or 1; the level is set first, so the
/// old one does not show.
pub const OUTPUT: u64 = 2;
/// Set the output level, 0 or 1.
pub const SET_LEVEL: u64 = 3;
/// Answers the level on the pin, 0 or 1.
pub const GET_LEVEL: u64 = 4;
/// Set the pull resistor: `PULL_NONE`, `PULL_DOWN` or `PULL_UP`.
pub const SET_PULL: u64 = 5;
/// Set the PWM frequency in Hz, `PWM_MIN_HZ` to `PWM_MAX_HZ`. Answers the
/// real one in mHz: a period is a whole number of clock ticks.
pub const PWM_FREQUENCY: u64 = 6;
/// Set the part of the period the output is high, 0 to `DUTY_MAX`.
pub const PWM_DUTY: u64 = 7;

pub const PULL_NONE: u64 = 0;
pub const PULL_DOWN: u64 = 1;
pub const PULL_UP: u64 = 2;

pub const PWM_MIN_HZ: u64 = 1;
/// At this frequency a period still has 75 (Pi 4, 400) or 100 ticks.
pub const PWM_MAX_HZ: u64 = 1_000_000;
/// A duty of 100 %.
pub const DUTY_MAX: u64 = 1_000_000;
