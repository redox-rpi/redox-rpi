//! Who may be paired, and what a paired device may send (redox-rpi #54).
//!
//! Anyone nearby can answer a pairing without a passkey, or pass it on. So a
//! keyboard is paired only with a passkey, and a device paired without one
//! is used only as a game controller or a mouse: it cannot type.

/// What the applications in a report map are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kinds {
    pub keyboard: bool,
    pub pointer: bool,
    pub controller: bool,
}

const APPEARANCE_KEYBOARD: u16 = 0x03c1;

/// What a device says it looks like, for the user.
pub fn kind_name(appearance: u16) -> &'static str {
    match appearance {
        APPEARANCE_KEYBOARD => "keyboard",
        0x03c2 => "mouse",
        0x03c3 | 0x03c4 => "gamepad",
        _ => "device",
    }
}

/// What a classic device's class of device says it is, for the user
/// (Assigned Numbers, 2.8).
pub fn class_name(class: u32) -> &'static str {
    let (major, minor) = ((class >> 8) & 0x1f, (class >> 2) & 0x3f);
    match (major, minor) {
        (0x04, 0x01 | 0x02) => "headset",
        (0x04, 0x05) => "loudspeaker",
        (0x04, 0x06) => "headphones",
        (0x04, _) => "audio device",
        (0x05, m) if matches!(m & 0x0f, 0x01 | 0x02) => "gamepad",
        (0x05, _) => "input device",
        (0x02, _) => "phone",
        (0x01, _) => "computer",
        _ => "device",
    }
}

/// Classic devices that `bt pair` offers: audio, and game controllers
/// (#1551). Other classic input devices wait for their own rules.
pub fn classic_offered(class: u32) -> bool {
    classic_audio(class) || classic_controller(class)
}

/// Headphones, loudspeakers and other audio devices: they get the sound.
pub fn classic_audio(class: u32) -> bool {
    (class >> 8) & 0x1f == 0x04
}

/// A peripheral whose minor class says joystick (1) or gamepad (2). Its
/// reports become controller events only, never keys, so a controller
/// paired without a passkey cannot type.
pub fn classic_controller(class: u32) -> bool {
    (class >> 8) & 0x1f == 0x05 && matches!((class >> 2) & 0x0f, 0x01 | 0x02)
}

/// The application collections of a HID report map. Nothing for a map that
/// ends inside an item.
pub fn kinds(map: &[u8]) -> Kinds {
    let (mut kinds, mut page, mut usage, mut depth) = (Kinds::default(), 0u32, None::<u32>, 0);
    let mut rest = map;
    while let [item, tail @ ..] = rest {
        // A long item: its length is in the next byte.
        if *item == 0xfe {
            let Some(next) = tail.first().and_then(|len| tail.get(2 + *len as usize..)) else { return Kinds::default() };
            rest = next;
            continue;
        }
        let len = [0, 1, 2, 4][(item & 3) as usize];
        let Some(data) = tail.get(..len) else { return Kinds::default() };
        let value = data.iter().rev().fold(0u32, |value, byte| value << 8 | u32::from(*byte));
        match item & 0xfc {
            0x04 => page = value,
            // A usage of four bytes brings its own page.
            0x08 => usage = usage.or(Some(if len == 4 { value } else { page << 16 | value })),
            0xa0 => {
                if depth == 0 && value == 1 {
                    match usage {
                        Some(0x0001_0006 | 0x0001_0007) => kinds.keyboard = true,
                        Some(0x0001_0001 | 0x0001_0002) => kinds.pointer = true,
                        Some(0x0001_0004 | 0x0001_0005 | 0x0001_0008) => kinds.controller = true,
                        _ => {}
                    }
                }
                depth += 1;
                usage = None;
            }
            0xc0 => {
                depth = (depth - 1).max(0);
                usage = None;
            }
            // Input, output and feature end the local items too.
            0x80 | 0x90 | 0xb0 => usage = None,
            _ => {}
        }
        rest = &tail[len..];
    }
    kinds
}

/// What a device may send. `passkey`: it was paired with one.
pub fn allowed(passkey: bool, appearance: u16, map: &[u8]) -> Result<Kinds, &'static str> {
    let kinds = kinds(map);
    if kinds == Kinds::default() {
        return Err("it is neither a keyboard, a mouse nor a game controller");
    }
    if passkey {
        return Ok(kinds);
    }
    let kinds = Kinds { keyboard: false, ..kinds };
    if appearance == APPEARANCE_KEYBOARD || kinds == Kinds::default() {
        return Err("a keyboard has to ask for a passkey, and this one does not");
    }
    Ok(kinds)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYBOARD: &[u8] = &[0x05, 1, 0x09, 6, 0xa1, 1, 0x85, 1, 0x05, 7, 0x19, 0xe0, 0x29, 0xe7, 0x81, 2, 0xc0];
    const GAMEPAD: &[u8] = &[0x05, 1, 0x09, 5, 0xa1, 1, 0x09, 1, 0xa1, 0, 0x09, 0x30, 0x81, 2, 0xc0, 0xc0];
    const MOUSE: &[u8] = &[0x05, 1, 0x09, 2, 0xa1, 1, 0x09, 1, 0xa1, 0, 0x81, 6, 0xc0, 0xc0];

    fn only(keyboard: bool, pointer: bool, controller: bool) -> Kinds {
        Kinds { keyboard, pointer, controller }
    }

    #[test]
    fn report_maps() {
        assert_eq!(kinds(KEYBOARD), only(true, false, false));
        assert_eq!(kinds(GAMEPAD), only(false, false, true));
        assert_eq!(kinds(MOUSE), only(false, true, false));
        assert_eq!(kinds(&[GAMEPAD, KEYBOARD].concat()), only(true, false, true));
        // A usage with its page in four bytes.
        assert_eq!(kinds(&[0x0b, 6, 0, 1, 0, 0xa1, 1, 0xc0]), only(true, false, false));
        assert_eq!(kinds(&[]), Kinds::default());
        assert_eq!(kinds(&KEYBOARD[..5]), Kinds::default());
        assert_eq!(kinds(&[0xfe]), Kinds::default());
        assert_eq!(kinds(&[0xfe, 200, 1, 2]), Kinds::default());
        // Too many ends of collections.
        assert_eq!(kinds(&[&[0xc0, 0xc0], KEYBOARD].concat()), only(true, false, false));
    }

    #[test]
    fn no_keyboard_without_a_passkey() {
        assert_eq!(allowed(true, 0x3c1, KEYBOARD), Ok(only(true, false, false)));
        assert!(allowed(false, 0x3c1, KEYBOARD).is_err());
        // Whatever it calls itself.
        assert!(allowed(false, 0x3c4, KEYBOARD).is_err());
        assert!(allowed(false, 0x3c1, GAMEPAD).is_err());
    }

    #[test]
    fn without_a_passkey_no_keys() {
        assert_eq!(allowed(false, 0x3c4, GAMEPAD), Ok(only(false, false, true)));
        assert_eq!(allowed(false, 0x3c2, MOUSE), Ok(only(false, true, false)));
        assert_eq!(allowed(false, 0x3c4, &[GAMEPAD, KEYBOARD].concat()), Ok(only(false, false, true)));
        assert_eq!(allowed(true, 0x3c4, &[GAMEPAD, KEYBOARD].concat()), Ok(only(true, false, true)));
        assert!(allowed(true, 0, &[]).is_err());
    }

    #[test]
    fn classic_controllers() {
        // 0x002508: peripheral, gamepad (an Xbox controller, 8BitDo pads).
        assert!(classic_controller(0x002508) && classic_offered(0x002508) && !classic_audio(0x002508));
        assert_eq!(class_name(0x002508), "gamepad");
        // Joystick; a keyboard (0x002540) and a mouse (0x002580) are not offered.
        assert!(classic_controller(0x002504));
        assert!(!classic_offered(0x002540) && !classic_offered(0x002580));
        assert_eq!(class_name(0x002540), "input device");
        // Headphones stay audio.
        assert!(classic_audio(0x240418) && classic_offered(0x240418) && !classic_controller(0x240418));
    }
}
