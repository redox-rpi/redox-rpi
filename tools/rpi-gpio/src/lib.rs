//! GPIO pins and PWM of the Raspberry Pi on Redox (redox-rpi #1334, #1356),
//! through the driver `bcm2835-gpiod`.
//!
//! ```no_run
//! use rpi_gpio::{Gpio, Pull, Pwm};
//!
//! # fn main() -> Result<(), rpi_gpio::Error> {
//! let led = Gpio::open(17)?.output(false)?;
//! led.set(true)?;
//! let button = Gpio::open(27)?.input(Pull::Up)?;
//! println!("pressed: {}", !button.is_high()?);
//!
//! let motor = Pwm::open(18, 20_000)?;
//! motor.set_duty(0.6)?;
//! # Ok(())
//! # }
//! ```
//!
//! Pins have their GPIO (BCM) number, not the number on the header. A pin
//! belongs to one program at a time; the others get [`Error::Busy`]. It is
//! free again when its value is dropped or the program ends, also by a
//! crash. An [`Output`] then keeps its level; a [`Pwm`] pin goes to 0, so a
//! motor stops.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io;

mod wire;

/// The highest GPIO number.
const LAST_PIN: u32 = 53;
/// The pins of the header with PWM: 12 and 18 share channel 0, 13 and 19
/// channel 1.
pub const PWM_PINS: [u32; 4] = [12, 13, 18, 19];

#[derive(Debug)]
pub enum Error {
    /// Another program holds the pin or, for PWM, the channel or the block
    /// (the headphone jack uses it too).
    Busy(u32),
    /// The serial console or the SD card uses the pin.
    Protected(u32),
    /// Only root may use the pins.
    Permission,
    /// No such pin, or no PWM on it.
    NoSuchPin(u32),
    /// A frequency or duty outside the limits.
    OutOfRange,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Busy(pin) => write!(
                f,
                "GPIO {pin} is in use: another program holds it, or its PWM channel, or the headphone jack plays \
                 (see /scheme/gpio/status)"
            ),
            Error::Protected(pin) => write!(f, "GPIO {pin} belongs to the serial console or the SD card"),
            Error::Permission => write!(f, "only root may use the GPIO pins"),
            Error::NoSuchPin(pin) => write!(f, "GPIO {pin} does not exist or has no PWM"),
            Error::OutOfRange => write!(
                f,
                "out of range: the frequency goes from {} to {} Hz, the duty from 0 to 1",
                wire::PWM_MIN_HZ,
                wire::PWM_MAX_HZ
            ),
            Error::Io(err) => write!(f, "GPIO driver: {err}"),
        }
    }
}

impl std::error::Error for Error {}

// Redox uses Linux's numbers.
const EPERM: i32 = 1;
const EACCES: i32 = 13;
const EBUSY: i32 = 16;

fn error(pin: u32, err: io::Error) -> Error {
    match err.raw_os_error() {
        Some(EPERM) => Error::Protected(pin),
        Some(EACCES) => Error::Permission,
        Some(EBUSY) => Error::Busy(pin),
        _ => Error::Io(err),
    }
}

/// A held pin; closing the file gives it back.
#[derive(Debug)]
struct Held {
    pin: u32,
    file: File,
}

impl Held {
    fn open(pin: u32, kind: &str) -> Result<Self, Error> {
        let path = format!("/scheme/gpio/{pin}/{kind}");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|err| error(pin, err))?;
        Ok(Self { pin, file })
    }

    fn command(&self, command: u64, arg: u64) -> Result<u64, Error> {
        call(&self.file, command, arg).map_err(|err| error(self.pin, err))
    }

    fn is_high(&self) -> Result<bool, Error> {
        Ok(self.command(wire::GET_LEVEL, 0)? == 1)
    }
}

#[cfg(target_os = "redox")]
fn call(file: &File, command: u64, arg: u64) -> io::Result<u64> {
    use std::os::fd::AsRawFd;
    let mut answer = [0; 8];
    libredox::call::call_ro(
        file.as_raw_fd() as usize,
        &mut answer,
        syscall::CallFlags::empty(),
        &[command, arg],
    )
    .map_err(|err| io::Error::from_raw_os_error(err.errno()))?;
    Ok(u64::from_le_bytes(answer))
}

/// There is no such driver elsewhere; the library still builds for tests.
#[cfg(not(target_os = "redox"))]
fn call(_file: &File, _command: u64, _arg: u64) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The pull resistor of an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    None,
    Down,
    Up,
}

/// A held pin that is neither input nor output yet.
#[derive(Debug)]
pub struct Gpio(Held);

impl Gpio {
    pub fn open(pin: u32) -> Result<Self, Error> {
        if pin > LAST_PIN {
            return Err(Error::NoSuchPin(pin));
        }
        Held::open(pin, "gpio").map(Self)
    }

    /// Make the pin an output that starts at `high`.
    pub fn output(self, high: bool) -> Result<Output, Error> {
        self.0.command(wire::OUTPUT, u64::from(high))?;
        Ok(Output(self.0))
    }

    pub fn input(self, pull: Pull) -> Result<Input, Error> {
        self.0.command(wire::INPUT, 0)?;
        let pull = match pull {
            Pull::None => wire::PULL_NONE,
            Pull::Down => wire::PULL_DOWN,
            Pull::Up => wire::PULL_UP,
        };
        self.0.command(wire::SET_PULL, pull)?;
        Ok(Input(self.0))
    }
}

/// An output. Dropping it frees the pin, which keeps its level.
#[derive(Debug)]
pub struct Output(Held);

impl Output {
    pub fn set(&self, high: bool) -> Result<(), Error> {
        self.0.command(wire::SET_LEVEL, u64::from(high)).map(|_| ())
    }

    /// The level on the pin.
    pub fn is_high(&self) -> Result<bool, Error> {
        self.0.is_high()
    }
}

#[derive(Debug)]
pub struct Input(Held);

impl Input {
    pub fn is_high(&self) -> Result<bool, Error> {
        self.0.is_high()
    }
}

/// A PWM output on GPIO 12, 13, 18 or 19. GPIO 12 and 18 cannot run at the
/// same time, nor 13 and 19; two pins on different channels can, each with
/// its own frequency. Dropping it sets the pin to 0.
#[derive(Debug)]
pub struct Pwm(Held);

impl Pwm {
    /// Take the pin at `hz`, with the output at 0 until
    /// [`set_duty`](Self::set_duty).
    pub fn open(pin: u32, hz: u32) -> Result<Self, Error> {
        if !PWM_PINS.contains(&pin) {
            return Err(Error::NoSuchPin(pin));
        }
        check_frequency(hz)?;
        let pwm = Self(Held::open(pin, "pwm")?);
        pwm.set_frequency(hz)?;
        Ok(pwm)
    }

    /// Change the frequency, keep the duty. Answers the real frequency in
    /// Hz, which is the nearest the clock can make.
    pub fn set_frequency(&self, hz: u32) -> Result<f64, Error> {
        check_frequency(hz)?;
        Ok(self.0.command(wire::PWM_FREQUENCY, u64::from(hz))? as f64 / 1000.0)
    }

    /// Set the part of the time the output is high, 0.0 to 1.0.
    pub fn set_duty(&self, duty: f64) -> Result<(), Error> {
        self.0
            .command(wire::PWM_DUTY, duty_steps(duty)?)
            .map(|_| ())
    }
}

fn check_frequency(hz: u32) -> Result<(), Error> {
    if (wire::PWM_MIN_HZ..=wire::PWM_MAX_HZ).contains(&u64::from(hz)) {
        Ok(())
    } else {
        Err(Error::OutOfRange)
    }
}

/// NaN is out of range too.
fn duty_steps(duty: f64) -> Result<u64, Error> {
    if (0.0..=1.0).contains(&duty) {
        Ok((duty * wire::DUTY_MAX as f64).round() as u64)
    } else {
        Err(Error::OutOfRange)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duty() {
        assert_eq!(duty_steps(0.0).unwrap(), 0);
        assert_eq!(duty_steps(0.6).unwrap(), 600_000);
        assert_eq!(duty_steps(1.0).unwrap(), wire::DUTY_MAX);
        for bad in [-0.1, 1.1, f64::NAN, f64::INFINITY] {
            assert!(duty_steps(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn wrong_pins_and_frequencies_do_not_reach_the_driver() {
        assert!(matches!(Gpio::open(54), Err(Error::NoSuchPin(54))));
        assert!(matches!(Pwm::open(17, 1000), Err(Error::NoSuchPin(17))));
        assert!(matches!(Pwm::open(18, 0), Err(Error::OutOfRange)));
        assert!(matches!(Pwm::open(18, 1_000_001), Err(Error::OutOfRange)));
    }

    #[test]
    fn errors_say_what_to_do() {
        let busy = error(18, io::Error::from_raw_os_error(EBUSY));
        assert!(matches!(busy, Error::Busy(18)));
        assert!(busy.to_string().contains("headphone jack"));
        assert!(matches!(
            error(14, io::Error::from_raw_os_error(EPERM)),
            Error::Protected(14)
        ));
        assert!(matches!(
            error(17, io::Error::from_raw_os_error(EACCES)),
            Error::Permission
        ));
    }

    /// The driver's copy of `wire.rs` is in a base patch. Later patches
    /// that change it need this test changed with them.
    #[test]
    fn the_driver_has_the_same_commands() {
        let patches = concat!(env!("CARGO_MANIFEST_DIR"), "/../../patches/base");
        let header = "\n+++ b/drivers/bcm2835-gpiod/src/wire.rs\n";
        let mut found = 0;
        for entry in std::fs::read_dir(patches).unwrap() {
            let text = std::fs::read(entry.unwrap().path()).unwrap();
            let text = String::from_utf8_lossy(&text);
            let Some((_, patch)) = text.split_once(header) else {
                continue;
            };
            let driver: String = patch
                .lines()
                .skip(1)
                .map_while(|line| line.strip_prefix('+'))
                .flat_map(|line| [line, "\n"])
                .collect();
            assert_eq!(driver, include_str!("wire.rs"));
            found += 1;
        }
        assert_eq!(found, 1, "patches that write wire.rs");
    }
}
