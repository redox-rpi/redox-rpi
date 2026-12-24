//! reboot: restart the system.
//!
//! Flushes the file systems and asks the kernel for a reset through
//! `/scheme/sys/kstop`. Needs root. On the Raspberry Pi 3 the kernel resets
//! through the watchdog, as the firmware has no PSCI.
//!
//! Before the reset it asks the headphone jack driver to ramp its outputs
//! down to 0 V (`/scheme/audiohw/stop`, #292), so the reset does not click.
//! Without the driver this is skipped.
//!
//! `reboot --try` first sets the Pi firmware's one-shot tryboot flag
//! (`/scheme/rpi-firmware/reboot_flags`): this reset, and only this one,
//! boots with `tryboot.txt` instead of `config.txt` (#1519). Without the
//! firmware service it stops and does not reset.

use std::fs::OpenOptions;
use std::io::Write;

extern "C" {
    // In relibc, but not declared for Redox by the libc crate.
    fn sync();
}

fn main() {
    if matches!(std::env::args().nth(1).as_deref(), Some("--version" | "-V")) {
        println!("reboot {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let try_boot = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--try") => true,
        Some(_) => {
            eprintln!("usage: reboot [--try]");
            std::process::exit(2);
        }
    };
    if try_boot {
        if let Err(err) = std::fs::write("/scheme/rpi-firmware/reboot_flags", "tryboot") {
            eprintln!("reboot: cannot set the tryboot flag: {err}");
            std::process::exit(1);
        }
    }
    unsafe { sync() };
    // Returns once the outputs are at 0 V.
    let _ = std::fs::write("/scheme/audiohw/stop", "1");
    let result = OpenOptions::new()
        .write(true)
        .open("/scheme/sys/kstop")
        .and_then(|mut kstop| kstop.write_all(b"reset"));
    // Only reached if the reset failed.
    match result {
        Ok(()) => eprintln!("reboot: the kernel did not reset the system"),
        Err(err) => eprintln!("reboot: {err}"),
    }
    std::process::exit(1);
}
