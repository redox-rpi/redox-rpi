//! What both sides say while they pair, for the log and for an error message
//! that names the cause (redox-rpi #54). TrouBLE's error does not tell which
//! side ended the pairing. The values here say what a device can do; none of
//! them is an address, a name or a key.

/// The channel of the pairing protocol (SMP).
const CHANNEL: u16 = 6;
const PAIRING_REQUEST: u8 = 1;
const PAIRING_RESPONSE: u8 = 2;
const PAIRING_FAILED: u8 = 5;
const SECURITY_REQUEST: u8 = 11;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Us,
    Device,
}

/// What a side says in a pairing request or its answer that it can do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offer {
    io: u8,
    auth: u8,
    key_size: u8,
}

impl Offer {
    fn bonding(self) -> bool {
        self.auth & 3 != 0
    }
    fn mitm(self) -> bool {
        self.auth & 4 != 0
    }
    /// LE Secure Connections, since Bluetooth 4.2.
    fn secure(self) -> bool {
        self.auth & 8 != 0
    }
    fn line(self) -> String {
        format!("io={}, secure-connections={}, mitm={}, bonding={}, key-size={}", io(self.io), yes(self.secure()), yes(self.mitm()), yes(self.bonding()), self.key_size)
    }
}

fn yes(yes: bool) -> &'static str {
    if yes { "yes" } else { "no" }
}

/// A packet's pairing command and its content; `None` for other channels.
fn command(data: &[u8]) -> Option<(u8, &[u8])> {
    let [_, _, low, high, command, content @ ..] = data else { return None };
    (u16::from_le_bytes([*low, *high]) == CHANNEL).then_some((*command, content))
}

/// One step of a pairing for `bt pair -v`. Of a step that has to do with keys
/// it gives only the name.
pub fn step(from: Side, data: &[u8]) -> Option<String> {
    let (command, content) = command(data)?;
    let what = match (command, content) {
        (PAIRING_REQUEST | PAIRING_RESPONSE, [io, oob, auth, key_size, ours, theirs, ..]) => {
            let offer = Offer { io: *io, auth: *auth, key_size: *key_size };
            let name = if command == PAIRING_REQUEST { "pairing request" } else { "pairing response" };
            format!("{name}: {}, keypress={}, auth={auth:#04x}, oob={oob}, keys={ours:#04x}/{theirs:#04x}", offer.line(), yes(auth & 0x10 != 0))
        }
        (PAIRING_FAILED, [reason, ..]) => format!("pairing failed: reason {reason:#04x} ({})", reason_name(*reason)),
        (SECURITY_REQUEST, [auth, ..]) => format!("security request: secure-connections={}, mitm={}, bonding={}, auth={auth:#04x}", yes(auth & 8 != 0), yes(auth & 4 != 0), yes(auth & 3 != 0)),
        (3, _) => "confirm value".into(),
        (4, _) => "random value".into(),
        (6..=10, _) => "a key or identity for later".into(),
        (12, _) => "public key".into(),
        (13, _) => "check value".into(),
        (14, _) => "a passkey digit was typed".into(),
        _ => format!("command {command:#04x}, {} bytes", content.len()),
    };
    let from = if from == Side::Us { "we" } else { "device" };
    Some(format!("{from}: {what}"))
}

/// The part of a pairing that explains how it ended.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Talk {
    offer: Option<Offer>,
    /// Who ended it first, and the reason.
    failed: Option<(Side, u8)>,
}

impl Talk {
    /// Takes the data of a packet that `from` sent.
    pub fn hear(&mut self, from: Side, data: &[u8]) {
        let Some((command, content)) = command(data) else { return };
        match (command, content, from) {
            (PAIRING_RESPONSE, [io, _, auth, key_size, ..], Side::Device) => {
                self.offer = Some(Offer { io: *io, auth: *auth, key_size: *key_size })
            }
            (PAIRING_FAILED, [reason, ..], _) => self.failed = self.failed.or(Some((from, *reason))),
            _ => {}
        }
    }

    /// Whether one side said that it ends the pairing.
    pub fn ended(&self) -> bool {
        self.failed.is_some()
    }

    /// One line for the log.
    pub fn line(&self) -> String {
        let offer = match self.offer {
            Some(offer) => format!("the device offers {}", offer.line()),
            None => "the device did not say what it offers".into(),
        };
        let end = match self.failed {
            Some((side, reason)) => {
                let side = if side == Side::Us { "us" } else { "the device" };
                format!("; ended by {side}, reason {reason:#04x} ({})", reason_name(reason))
            }
            None => String::new(),
        };
        offer + &end
    }

    /// Why it failed, for the user, if this explains it.
    pub fn why(&self) -> Option<String> {
        if let Some((Side::Device, reason)) = self.failed {
            return Some(format!("the device refused to pair: {}", reason_name(reason)));
        }
        None
    }

    /// The device knows only the pairing of Bluetooth 4.0 and 4.1.
    pub fn older(&self) -> bool {
        self.offer.is_some_and(|offer| !offer.secure())
    }

    /// The key would have fewer than 16 bytes. The older pairing allows down
    /// to 7, and a wrong value even less.
    pub fn short_key(&self) -> bool {
        self.offer.is_some_and(|offer| offer.key_size < 16)
    }
}

fn io(value: u8) -> &'static str {
    ["display", "display-yes-no", "keyboard", "none", "keyboard-display"].get(value as usize).copied().unwrap_or("unknown")
}

fn reason_name(reason: u8) -> &'static str {
    match reason {
        0x01 => "passkey entry failed",
        0x02 => "no out-of-band data",
        0x03 => "authentication requirements",
        0x04 => "wrong confirm value",
        0x05 => "pairing not supported",
        0x06 => "encryption key size",
        0x07 => "command not supported",
        0x08 => "unspecified reason",
        0x09 => "repeated attempts, wait a moment",
        0x0a => "invalid parameters",
        0x0b => "wrong check value",
        0x0c => "numeric comparison failed",
        _ => "another reason",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Security manager packets as they are on the air.
    fn talk(packets: &[(Side, &[u8])]) -> Talk {
        let mut talk = Talk::default();
        for (side, content) in packets {
            talk.hear(*side, &[&[content.len() as u8, 0, 6, 0], *content].concat());
        }
        talk
    }

    #[test]
    fn old_pairing() {
        // No input, no output, bonding only.
        let talk = talk(&[(Side::Us, &[1, 0, 0, 0x0d, 16, 0, 3]), (Side::Device, &[2, 3, 0, 1, 16, 0, 1]), (Side::Us, &[5, 3])]);
        assert_eq!(
            talk.line(),
            "the device offers io=none, secure-connections=no, mitm=no, bonding=yes, key-size=16; ended by us, reason 0x03 (authentication requirements)"
        );
        assert_eq!(talk.why(), None);
        assert!(talk.older() && !talk.short_key());
    }

    #[test]
    fn device_refuses() {
        let refused = talk(&[(Side::Device, &[5, 3])]);
        assert_eq!(refused.line(), "the device did not say what it offers; ended by the device, reason 0x03 (authentication requirements)");
        assert_eq!(refused.why().unwrap(), "the device refused to pair: authentication requirements");
        // Who was first counts.
        assert_eq!(talk(&[(Side::Us, &[5, 4]), (Side::Device, &[5, 8])]).failed, Some((Side::Us, 4)));
    }

    #[test]
    fn steps() {
        let step = |side, content: &[u8]| step(side, &[&[content.len() as u8, 0, 6, 0], content].concat());
        assert_eq!(
            step(Side::Device, &[2, 3, 0, 1, 16, 0, 1]).unwrap(),
            "device: pairing response: io=none, secure-connections=no, mitm=no, bonding=yes, key-size=16, keypress=no, auth=0x01, oob=0, keys=0x00/0x01"
        );
        assert_eq!(step(Side::Us, &[5, 3]).unwrap(), "we: pairing failed: reason 0x03 (authentication requirements)");
        // Nothing of a key, of an address or of a value the passkey is in.
        for command in [3, 4, 6, 7, 8, 9, 10, 12, 13] {
            let line = step(Side::Device, &[&[command][..], &[0xab; 16]].concat()).unwrap();
            assert!(!line.contains("ab") && !line.contains("171"), "{line}");
        }
        assert_eq!(super::step(Side::Us, &[2, 0, 4, 0, 5, 3]), None);
    }

    #[test]
    fn nothing_to_explain() {
        let good = talk(&[(Side::Device, &[2, 2, 0, 0x0d, 16, 2, 3])]);
        assert_eq!(good.line(), "the device offers io=keyboard, secure-connections=yes, mitm=yes, bonding=yes, key-size=16");
        assert_eq!(good.why(), None);
        assert!(!good.older() && !good.short_key());
        assert!(talk(&[(Side::Device, &[2, 2, 0, 0x0d, 7, 2, 3])]).short_key());
        assert!(!Talk::default().older() && !Talk::default().short_key());
    }

    #[test]
    fn other_and_short_packets() {
        let mut talk = Talk::default();
        for data in [&[][..], &[2, 0, 6, 0], &[1, 0, 6, 0, 5], &[4, 0, 6, 0, 2, 3, 0, 1], &[2, 0, 4, 0, 5, 3]] {
            talk.hear(Side::Device, data);
        }
        assert_eq!(talk, Talk::default());
    }
}
