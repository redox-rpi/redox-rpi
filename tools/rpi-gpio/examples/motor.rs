//! Speed of a DC motor: GPIO 18 to the PWM input of a motor driver board,
//! from standstill to full speed and back. Never connect a motor to the pin
//! itself: it needs a driver board and its own supply, with the grounds
//! connected.

use std::thread::sleep;
use std::time::Duration;

use rpi_gpio::{Error, Pwm};

fn main() -> Result<(), Error> {
    // Above what people hear.
    let motor = Pwm::open(18, 20_000)?;
    for percent in (0..=100).chain((0..100).rev()) {
        motor.set_duty(f64::from(percent) / 100.0)?;
        sleep(Duration::from_millis(50));
    }
    Ok(())
}
