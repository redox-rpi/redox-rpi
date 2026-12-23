//! keyplay: plays a key script through inputd, as a keyboard would, so a
//! game can be driven without a person (redox-rpi #1391: Sopwith writes its
//! high score file).
//!
//! keyplay TOKEN...
//!
//!   KEY     press and release (a letter, a digit, or one of slash, comma,
//!           period, space, enter, esc)
//!   +KEY    press and hold
//!   -KEY    release
//!   wMS     wait MS milliseconds
//!   TEXT=s  type the letters of s

use std::{env, process, thread, time::Duration};

use inputd::ProducerHandle;
use orbclient::KeyEvent;

/// PC set 1 scancodes, what inputd expects.
fn scancode(name: &str) -> Option<u8> {
    const ROWS: [(&str, u8); 4] = [("1234567890", 0x02), ("qwertyuiop", 0x10), ("asdfghjkl", 0x1e), ("zxcvbnm", 0x2c)];
    match name {
        "slash" => Some(orbclient::K_SLASH),
        "comma" => Some(orbclient::K_COMMA),
        "period" => Some(orbclient::K_PERIOD),
        "space" => Some(orbclient::K_SPACE),
        "enter" => Some(orbclient::K_ENTER),
        "esc" => Some(orbclient::K_ESC),
        _ if name.chars().count() == 1 => {
            let c = name.chars().next()?.to_ascii_lowercase();
            ROWS.iter().find_map(|(row, first)| row.find(c).map(|i| first + i as u8))
        }
        _ => None,
    }
}

fn main() {
    let mut input = ProducerHandle::new().unwrap_or_else(|err| {
        eprintln!("keyplay: no inputd producer: {err}");
        process::exit(1)
    });
    let mut send = |name: &str, pressed: bool| {
        let Some(scancode) = scancode(name) else {
            eprintln!("keyplay: unknown key {name:?}");
            process::exit(2)
        };
        let event = KeyEvent { character: '\0', scancode, pressed }.to_event();
        if let Err(err) = input.write_event(event) {
            eprintln!("keyplay: write_event: {err}");
            process::exit(1)
        }
    };
    let tap = |send: &mut dyn FnMut(&str, bool), name: &str| {
        send(name, true);
        thread::sleep(Duration::from_millis(60));
        send(name, false);
        thread::sleep(Duration::from_millis(90));
    };
    for token in env::args().skip(1) {
        if let Some(ms) = token.strip_prefix('w').and_then(|ms| ms.parse::<u64>().ok()) {
            thread::sleep(Duration::from_millis(ms));
        } else if let Some(text) = token.strip_prefix("TEXT=") {
            for c in text.chars() {
                tap(&mut send, &c.to_string());
            }
        } else if let Some(name) = token.strip_prefix('+') {
            send(name, true);
        } else if let Some(name) = token.strip_prefix('-').filter(|n| !n.is_empty()) {
            send(name, false);
        } else {
            tap(&mut send, &token);
        }
        println!("keyplay: {token}");
    }
}
