//! The keys and mouse movement on their way to Redox: `inputd` gets them as
//! from USB devices, so layout, consoles and programs work alike.

use std::fs::File;
use std::io::{self, Write};
use std::sync::mpsc::{channel, Sender};
use std::thread;

use orbclient::{ButtonEvent, Event, KeyEvent, MouseRelativeEvent, ScrollEvent};

use crate::keys::{Change, Pointer};

/// Hands keys to a thread that writes them: inputd waits for the display
/// driver, and the radio must not wait for either.
pub struct Input(Sender<Event>);

impl Input {
    pub fn new() -> io::Result<Self> {
        let (sender, events) = channel::<Event>();
        thread::Builder::new().name("btd-input".into()).stack_size(64 * 1024).spawn(move || {
            let mut inputd = None;
            for event in events {
                if inputd.is_none() {
                    inputd = File::open("/scheme/input/producer").inspect_err(|err| eprintln!("btd: no way to inputd: {err}")).ok();
                }
                if let Some(Err(err)) = inputd.as_mut().map(|file| file.write_all(&event)) {
                    eprintln!("btd: inputd takes no events: {err}");
                    inputd = None;
                }
            }
        })?;
        Ok(Self(sender))
    }

    pub fn key(&self, (key, pressed): Change) {
        if let Some(scancode) = scancode(key) {
            let _ = self.0.send(KeyEvent { character: '\0', scancode, pressed }.to_event());
        }
    }

    pub fn pointer(&self, change: Pointer) {
        let _ = self.0.send(match change {
            Pointer::Moved { x, y } => MouseRelativeEvent { dx: x, dy: y }.to_event(),
            Pointer::Wheel(y) => ScrollEvent { x: 0, y }.to_event(),
            Pointer::Buttons([left, right, middle]) => ButtonEvent { left, right, middle }.to_event(),
        });
    }
}

/// The scancode inputd expects for a key from the HID keyboard usage page,
/// as in dwc2d.
fn scancode(usage: u8) -> Option<u8> {
    use orbclient::*;
    Some(match usage {
        0x04..=0x1D => {
            const LETTERS: [u8; 26] = [
                K_A, K_B, K_C, K_D, K_E, K_F, K_G, K_H, K_I, K_J, K_K, K_L, K_M, K_N, K_O, K_P,
                K_Q, K_R, K_S, K_T, K_U, K_V, K_W, K_X, K_Y, K_Z,
            ];
            LETTERS[usize::from(usage - 0x04)]
        }
        0x1E..=0x27 => {
            const DIGITS: [u8; 10] = [K_1, K_2, K_3, K_4, K_5, K_6, K_7, K_8, K_9, K_0];
            DIGITS[usize::from(usage - 0x1E)]
        }
        0x28 => K_ENTER,
        0x29 => K_ESC,
        0x2A => K_BKSP,
        0x2B => K_TAB,
        0x2C => K_SPACE,
        0x2D => K_MINUS,
        0x2E => K_EQUALS,
        0x2F => K_BRACE_OPEN,
        0x30 => K_BRACE_CLOSE,
        0x31 => K_BACKSLASH,
        // Non-US # and ~, where PS/2 keyboards have \ and |
        0x32 => K_BACKSLASH,
        0x33 => K_SEMICOLON,
        0x34 => K_QUOTE,
        0x35 => K_TICK,
        0x36 => K_COMMA,
        0x37 => K_PERIOD,
        0x38 => K_SLASH,
        0x39 => K_CAPS,
        0x3A..=0x45 => {
            const FKEYS: [u8; 12] = [K_F1, K_F2, K_F3, K_F4, K_F5, K_F6, K_F7, K_F8, K_F9, K_F10, K_F11, K_F12];
            FKEYS[usize::from(usage - 0x3A)]
        }
        0x46 => K_PRTSC,
        0x47 => K_SCROLL,
        0x49 => K_INS,
        0x4A => K_HOME,
        0x4B => K_PGUP,
        0x4C => K_DEL,
        0x4D => K_END,
        0x4E => K_PGDN,
        0x4F => K_RIGHT,
        0x50 => K_LEFT,
        0x51 => K_DOWN,
        0x52 => K_UP,
        0x53 => K_NUM,
        0x54 => K_NUM_SLASH,
        0x55 => K_NUM_ASTERISK,
        0x56 => K_NUM_MINUS,
        0x57 => K_NUM_PLUS,
        0x58 => K_NUM_ENTER,
        0x59..=0x62 => {
            const NUMPAD: [u8; 10] = [
                K_NUM_1, K_NUM_2, K_NUM_3, K_NUM_4, K_NUM_5, K_NUM_6, K_NUM_7, K_NUM_8, K_NUM_9,
                K_NUM_0,
            ];
            NUMPAD[usize::from(usage - 0x59)]
        }
        // Non-US \ and | (the < > key on German keyboards)
        0x64 => 0x56,
        0x65 => K_APP,
        0x66 => K_POWER,
        0xE0 => K_LEFT_CTRL,
        0xE1 => K_LEFT_SHIFT,
        0xE2 => K_ALT,
        0xE3 => K_LEFT_SUPER,
        0xE4 => K_RIGHT_CTRL,
        0xE5 => K_RIGHT_SHIFT,
        0xE6 => K_ALT_GR,
        0xE7 => K_RIGHT_SUPER,
        _ => return None,
    })
}
