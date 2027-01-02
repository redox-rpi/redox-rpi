//! Checks PWM without wires: runs GPIO 18 and GPIO 13 at different low
//! frequencies and reads the level of each pin for 4 s, as often as it can.
//! Prints the frequency and the share of high next to what was asked. This
//! needs the level register to follow the pin while it runs on PWM.

use std::error::Error;
use std::fs;
use std::time::{Duration, Instant};

use rpi_gpio::Pwm;

fn main() -> Result<(), Box<dyn Error>> {
    let waves = [(18, 10, 0.25), (13, 25, 0.6)];
    let mut held = Vec::new();
    for (pin, hz, duty) in waves {
        let pwm = Pwm::open(pin, hz)?;
        pwm.set_duty(duty)?;
        held.push(pwm);
    }
    for (pin, hz, duty) in waves {
        let path = format!("/scheme/gpio/{pin}/value");
        let start = Instant::now();
        let (mut samples, mut high, mut last) = (0u32, 0u32, true);
        // Times of the first and the last rising edge, and the edges between.
        let (mut first, mut latest, mut periods) = (None, 0.0, 0u32);
        while start.elapsed() < Duration::from_secs(4) {
            let level = fs::read_to_string(&path)?.trim() == "1";
            if level && !last {
                latest = start.elapsed().as_secs_f64();
                match first {
                    None => first = Some(latest),
                    Some(_) => periods += 1,
                }
            }
            samples += 1;
            high += u32::from(level);
            last = level;
        }
        let real_hz = first.map_or(0.0, |first| f64::from(periods) / (latest - first).max(1e-9));
        let share = f64::from(high) / f64::from(samples);
        println!(
            "GPIO {pin}: {real_hz:.2} Hz of {hz}, high {share:.3} of {duty}, {samples} samples"
        );
    }
    Ok(())
}
