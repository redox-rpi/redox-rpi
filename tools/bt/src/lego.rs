//! LEGO Powered Up hubs (redox-rpi #1331): the train hub 88009 and the Duplo
//! train, with the LEGO Wireless Protocol 3.0 that LEGO publishes. A hub
//! offers one GATT value; messages to the hub are written to it, and the
//! hub's messages come as notifications of it. A hub needs no pairing: it
//! can be connected while its light flashes.
//!
//! Nothing here prints names or addresses; a hub is named by its kind.

use std::collections::BTreeSet;

/// LEGO's company identifier, at the start of the manufacturer data.
pub const COMPANY: u16 = 0x0397;
/// The LEGO Hub Service and its one value, the LEGO Hub Characteristic.
pub const SERVICE: u128 = 0x0000_1623_1212_efde_1623_785f_eabc_d123;
pub const CHARACTERISTIC: u128 = 0x0000_1624_1212_efde_1623_785f_eabc_d123;
/// The highest power, in per cent; the hub takes -100 to 100.
pub const MAX_POWER: i8 = 100;
/// The power value that brakes a motor (0 lets it run free).
const BRAKE: u8 = 127;

/// The hubs a train can have, by the "system type and device number" in the
/// manufacturer data.
pub fn hub_kind(system_type: u8) -> Option<&'static str> {
    match system_type {
        0x41 => Some("train hub"),
        0x20 => Some("Duplo train"),
        _ => None,
    }
}

/// The system type in manufacturer data (advertising type 0xff): company
/// identifier, button state, system type, then more.
pub fn system_type(manufacturer: &[u8]) -> Option<u8> {
    match manufacturer {
        [low, high, _button, kind, ..] if u16::from_le_bytes([*low, *high]) == COMPANY => Some(*kind),
        _ => None,
    }
}

/// The port as the hub's case names it.
pub fn port_name(port: u8) -> String {
    match port {
        0..=3 => char::from(b'A' + port).to_string(),
        _ => format!("{port:#04x}"),
    }
}

/// Port Output Command, Start Power (Write Direct Mode Data, mode 0): run the
/// motor on `port` with `power` per cent, at once, and tell when done.
pub fn power(port: u8, power: i8) -> [u8; 8] {
    let power = power.clamp(-MAX_POWER, MAX_POWER);
    [8, 0, 0x81, port, 0x11, 0x51, 0, power as u8]
}

/// The same with the brake.
pub fn brake(port: u8) -> [u8; 8] {
    [8, 0, 0x81, port, 0x11, 0x51, 0, BRAKE]
}

/// Hub Properties, Battery Voltage (in per cent), Request Update.
pub const BATTERY_REQUEST: [u8; 5] = [5, 0, 0x01, 0x06, 0x05];

/// Motors whose power is set as above: simple medium motor, train motor,
/// Duplo train base motor.
fn is_motor(io_type: u16) -> bool {
    matches!(io_type, 0x0001 | 0x0002 | 0x0029)
}

/// What a hub says.
#[derive(Debug, PartialEq)]
pub enum Message {
    /// Battery, in per cent.
    Battery(u8),
    /// Something was plugged into a port, or is there since the connection.
    Attached { port: u8, io_type: u16 },
    Detached { port: u8 },
    /// The hub could not do a command (Generic Error Messages).
    Error { command: u8, code: u8 },
    Other,
}

/// One message from the hub: length (one byte, or two if the first has its
/// top bit set), hub ID, message type, content.
pub fn parse(data: &[u8]) -> Option<Message> {
    let (len, header) = match data {
        [first, second, ..] if first & 0x80 != 0 => ((usize::from(first & 0x7f)) | usize::from(*second) << 7, 2),
        [first, ..] => (usize::from(*first), 1),
        [] => return None,
    };
    let body = data.get(header..len)?;
    let message = match body {
        // Hub Properties: property, operation "update", value.
        [_hub, 0x01, 0x06, 0x06, percent, ..] => Message::Battery(*percent),
        // Hub Attached I/O: port, event (0 detached, 1 attached, 2 virtual).
        [_hub, 0x04, port, 0x00, ..] => Message::Detached { port: *port },
        [_hub, 0x04, port, 0x01 | 0x02, low, high, ..] => Message::Attached { port: *port, io_type: u16::from_le_bytes([*low, *high]) },
        [_hub, 0x05, command, code, ..] => Message::Error { command: *command, code: *code },
        [_hub, _, ..] => Message::Other,
        _ => return None,
    };
    Some(message)
}

/// The motors of one hub.
#[derive(Default)]
pub struct Motors(BTreeSet<u8>);

impl Motors {
    /// Takes what the hub says; returns a line for the user if it changed.
    pub fn update(&mut self, message: &Message) -> Option<String> {
        match *message {
            Message::Attached { port, io_type } if is_motor(io_type) => self.0.insert(port).then(|| format!("motor on port {}", port_name(port))),
            Message::Attached { port, .. } | Message::Detached { port } => self.0.remove(&port).then(|| format!("no motor on port {} any more", port_name(port))),
            _ => None,
        }
    }

    /// The ports to drive: those with a motor, or port A if the hub has
    /// said nothing yet.
    pub fn ports(&self) -> Vec<u8> {
        if self.0.is_empty() {
            vec![0]
        } else {
            self.0.iter().copied().collect()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertising() {
        // Company, button, system type, capabilities, last network, status, option.
        assert_eq!(system_type(&[0x97, 0x03, 0x00, 0x41, 0x07, 0x00, 0x43, 0x00]), Some(0x41));
        assert_eq!(hub_kind(0x41), Some("train hub"));
        assert_eq!(hub_kind(0x20), Some("Duplo train"));
        assert_eq!(hub_kind(0x42), None, "the remote is no hub");
        assert_eq!(system_type(&[0x4c, 0x00, 0x02, 0x15]), None, "another company");
        assert_eq!(system_type(&[0x97, 0x03, 0x00]), None);
    }

    #[test]
    fn commands() {
        assert_eq!(power(0, 50), [8, 0, 0x81, 0, 0x11, 0x51, 0, 50]);
        assert_eq!(power(1, -100), [8, 0, 0x81, 1, 0x11, 0x51, 0, 0x9c]);
        assert_eq!(power(0, 120)[7], 100);
        assert_eq!(power(0, -128)[7], 0x9c);
        assert_eq!(brake(0)[7], 127);
        assert_eq!(port_name(0), "A");
        assert_eq!(port_name(1), "B");
        assert_eq!(port_name(0x32), "0x32");
    }

    #[test]
    fn messages() {
        assert_eq!(parse(&[6, 0, 0x01, 0x06, 0x06, 87]), Some(Message::Battery(87)));
        assert_eq!(parse(&[15, 0, 0x04, 0x00, 0x01, 0x02, 0x00, 0, 0, 0, 0x10, 0, 0, 0, 0x10]), Some(Message::Attached { port: 0, io_type: 2 }));
        assert_eq!(parse(&[5, 0, 0x04, 0x01, 0x00]), Some(Message::Detached { port: 1 }));
        assert_eq!(parse(&[5, 0, 0x05, 0x81, 0x06]), Some(Message::Error { command: 0x81, code: 6 }));
        assert_eq!(parse(&[5, 0, 0x82, 0x00, 0x0a]), Some(Message::Other));
        // Two length bytes: 0x80 | 6, 0 = 6.
        assert_eq!(parse(&[0x87, 0x00, 0, 0x01, 0x06, 0x06, 40]), Some(Message::Battery(40)));
        assert_eq!(parse(&[9, 0, 0x01]), None, "shorter than it says");
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[2, 0]), None);
    }

    #[test]
    fn motors() {
        let mut motors = Motors::default();
        assert_eq!(motors.ports(), vec![0]);
        assert_eq!(motors.update(&Message::Attached { port: 1, io_type: 0x0002 }).as_deref(), Some("motor on port B"));
        assert_eq!(motors.update(&Message::Attached { port: 1, io_type: 0x0002 }), None);
        // Lights and the hub's own sensors are no motors.
        assert_eq!(motors.update(&Message::Attached { port: 0, io_type: 0x0008 }), None);
        assert_eq!(motors.update(&Message::Attached { port: 0x32, io_type: 0x0017 }), None);
        assert_eq!(motors.ports(), vec![1]);
        assert_eq!(motors.update(&Message::Detached { port: 1 }).as_deref(), Some("no motor on port B any more"));
        assert!(motors.is_empty());
    }
}
