//! `gpio`: switch and read the GPIO pins of the Raspberry Pi from the
//! shell, through the library `rpi-gpio` and the driver `bcm2835-gpiod`.

use std::process::ExitCode;

use rpi_gpio::{Gpio, Pull, Pwm};

const USAGE: &str = "\
usage: gpio                          all pins: number, mode, level
       gpio get <pin>                the level, 0 or 1; changes nothing
       gpio set <pin> 0|1            make the pin an output at this level
       gpio in <pin> [up|down|none]  make the pin an input, print its level
       gpio pwm <pin> <hz> <percent> PWM on GPIO 12, 13, 18 or 19 until Ctrl+C

Pins have their GPIO (BCM) number. Changing a pin needs root.";

fn number<T: std::str::FromStr>(text: &str, what: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("bad {what}: {text}"))
}

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|err| format!("{path}: {err}"))
}

fn run(args: &[&str]) -> Result<(), String> {
    let text = |err: rpi_gpio::Error| err.to_string();
    match *args {
        [] => print!("{}", read("/scheme/gpio/pins")?),
        ["get", pin] => print!(
            "{}",
            read(&format!(
                "/scheme/gpio/{}/value",
                number::<u32>(pin, "pin")?
            ))?
        ),
        ["set", pin, level @ ("0" | "1")] => {
            Gpio::open(number(pin, "pin")?)
                .and_then(|gpio| gpio.output(level == "1"))
                .map_err(text)?;
        }
        ["in", pin, ref pull @ ..] => {
            let pull = match *pull {
                [] | ["none"] => Pull::None,
                ["up"] => Pull::Up,
                ["down"] => Pull::Down,
                _ => return Err(USAGE.to_string()),
            };
            let input = Gpio::open(number(pin, "pin")?)
                .and_then(|gpio| gpio.input(pull))
                .map_err(text)?;
            println!("{}", u8::from(input.is_high().map_err(text)?));
        }
        ["pwm", pin, hz, percent] => {
            let percent: f64 = number(percent.trim_end_matches('%'), "percent")?;
            let (pin, hz) = (number(pin, "pin")?, number(hz, "frequency")?);
            let pwm = Pwm::open(pin, hz).map_err(text)?;
            pwm.set_duty(percent / 100.0).map_err(text)?;
            println!("GPIO {pin}: {hz} Hz, {percent} % until Ctrl+C");
            // The driver sets the pin to 0 when this program ends.
            loop {
                std::thread::park();
            }
        }
        _ => return Err(USAGE.to_string()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if matches!(args[..], ["-h" | "--help"]) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("gpio: {err}");
            ExitCode::FAILURE
        }
    }
}
