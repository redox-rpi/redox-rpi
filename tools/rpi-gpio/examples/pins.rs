//! Switches GPIO 17 and reads GPIO 27 with pull up and pull down. Without
//! wires GPIO 27 follows its pull.

use rpi_gpio::{Error, Gpio, Pull};

fn main() -> Result<(), Error> {
    let output = Gpio::open(17)?.output(false)?;
    for level in [true, false] {
        output.set(level)?;
        println!("GPIO 17 set to {level}, reads {}", output.is_high()?);
    }
    for pull in [Pull::Up, Pull::Down] {
        let input = Gpio::open(27)?.input(pull)?;
        println!("GPIO 27 with pull {pull:?} reads {}", input.is_high()?);
    }
    Ok(())
}
