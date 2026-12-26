//! bcm-hcid: the Bluetooth half of the Pi's Wi-Fi/Bluetooth chip (CYW43455
//! on the 3B+, CYW43456 on the Pi 400) as a Bluetooth adapter (redox-rpi
//! #1497 decision 5). It does what is Pi and Broadcom: the power line, the
//! mini UART's clock and rate (`/scheme/btuart`), the firmware file
//! (patchram) and the switch to 921600 baud; and it serves the first free
//! `/scheme/hci<n>` ([`bt::adapter`]), on a Pi `hci0`.
//!
//! The chip is off until a program writes `power on` (or `reset`) to `ctl`;
//! `power off` switches it off and lets go of the UART, so `bt diag` can
//! use it. When the chip was reset (switching Wi-Fi does that), the next
//! open of `data` finds its firmware gone and loads it again.

#[cfg(target_os = "redox")]
fn main() {
    use std::process;

    bcm::watch_power();
    if let Err(err) = bt::adapter::serve(bcm::Bcm { build: 0, lost: false }, false) {
        eprintln!("bcm-hcid: {err}");
        process::exit(1);
    }
}

#[cfg(not(target_os = "redox"))]
fn main() {
    eprintln!("bcm-hcid runs on Redox only");
}

#[cfg(target_os = "redox")]
mod bcm {
    use std::fs::{self, File};
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::thread;
    use std::time::Duration;

    use bt::adapter::Transport;
    use bt::chip::{self, FAST_BAUDS};
    use bt::hci::{START_BAUD, WL_POWER};

    /// WL_ON was seen off: the whole chip lost its power (Wi-Fi switched
    /// off), and is back at the start rate without firmware.
    static POWER_LOST: AtomicBool = AtomicBool::new(false);

    /// Looks at WL_ON four times a second. A Wi-Fi off and on in between
    /// goes unseen; then the version check at the fast rate finds no answer.
    pub fn watch_power() {
        thread::spawn(|| loop {
            if fs::read_to_string(WL_POWER).is_ok_and(|s| s.trim() == "0") {
                POWER_LOST.store(true, Ordering::Relaxed);
            }
            thread::sleep(Duration::from_millis(250));
        });
    }

    /// The steps of the start under way: [`chip::up_at`] tells them to a
    /// plain function.
    static STEPS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn step(line: &str) {
        STEPS.lock().unwrap().push(line.to_string());
    }

    pub struct Bcm {
        /// The firmware build; 0 while the chip is off.
        pub build: u16,
        /// The chip lost its power while it ran.
        pub lost: bool,
    }

    impl Transport for Bcm {
        fn kind(&self) -> &'static str {
            "bcm-uart"
        }

        fn start(&mut self, speed: Option<u32>, log: &mut Vec<String>) -> io::Result<File> {
            let bauds = match speed {
                None => FAST_BAUDS.to_vec(),
                Some(START_BAUD) => Vec::new(),
                Some(rate) => vec![rate],
            };
            STEPS.lock().unwrap().clear();
            POWER_LOST.store(false, Ordering::Relaxed);
            self.lost = false;
            let result = chip::up_at(step, &bauds);
            log.append(&mut STEPS.lock().unwrap());
            let (hci, build) = result?;
            self.build = build;
            Ok(hci.into_port())
        }

        fn stop(&mut self) {
            chip::power_down(self.build != 0 && !self.lost, step);
            STEPS.lock().unwrap().clear();
            self.build = 0;
        }

        fn lost(&mut self) -> bool {
            self.lost |= self.build != 0 && POWER_LOST.swap(false, Ordering::Relaxed);
            if self.lost {
                println!("bcm-uart: the chip lost its power (WL_ON was off)");
            }
            self.lost
        }

        /// The firmware build is in the low 12 bits of the HCI revision,
        /// 0 while the chip runs from ROM: it was reset.
        fn healthy(&self, ret: &[u8]) -> bool {
            ret.len() >= 4 && u16::from_le_bytes([ret[2], ret[3]]) & 0x0fff != 0
        }

        fn fields(&self) -> Vec<(&'static str, String)> {
            let on = self.build != 0;
            vec![
                ("speed", if on { chip::baud().map_or("?".into(), |b| b.to_string()) } else { "-".into() }),
                ("firmware", self.build.to_string()),
            ]
        }
    }
}
