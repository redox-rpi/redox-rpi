//! Game controllers over Bluetooth LE: the HID over GATT profile (HoGP,
//! #1551 step 5). btd reads the report map and the PnP ID, turns on the
//! notifications of every input report and hands each one to the same
//! `hid::Controller` as a classic controller's interrupt channel, so the
//! events reach inputd the same way.

use crate::hid::Controller;

/// GATT services and characteristics (16-bit UUIDs).
pub const HID_SERVICE: u16 = 0x1812;
pub const DEVICE_INFORMATION: u16 = 0x180a;
pub const REPORT_MAP: u16 = 0x2a4b;
pub const REPORT: u16 = 0x2a4d;
pub const PNP_ID: u16 = 0x2a50;
pub const REPORT_REFERENCE: u16 = 0x2908;

/// The report type in a Report Reference descriptor.
const INPUT: u8 = 1;
/// What a classic interrupt channel puts before an input report.
const DATA_INPUT: u8 = 0xa1;
/// A report map longer than this is refused (the spec allows 512).
pub const MAX_REPORT_MAP: usize = 512;

/// An input report's ID from its Report Reference descriptor (ID, type),
/// or None if it is another kind of report.
pub fn input_id(reference: &[u8]) -> Option<u8> {
    match reference {
        [id, INPUT, ..] => Some(*id),
        _ => None,
    }
}

/// Vendor and product from the PnP ID characteristic: source (1 Bluetooth
/// SIG, 2 USB), vendor, product, version, little-endian. Only USB IDs mean
/// the same as in the quirk table.
pub fn pnp_id(value: &[u8]) -> Option<(u16, u16)> {
    match value {
        [2, v0, v1, p0, p1, ..] => Some((u16::from_le_bytes([*v0, *v1]), u16::from_le_bytes([*p0, *p1]))),
        _ => None,
    }
}

/// A notification of the input report with `id` as a classic interrupt
/// channel frame: the GATT value has no report ID, the descriptor's
/// reports do if it uses IDs.
pub fn frame(id: u8, value: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(value.len() + 2);
    frame.push(DATA_INPUT);
    if id != 0 {
        frame.push(id);
    }
    frame.extend_from_slice(value);
    frame
}

/// The controller for an LE device's report map, or None if the map has no
/// gamepad: keyboards and mice stay with the LE input path they have.
pub fn controller(map: &[u8], pnp: Option<&[u8]>) -> Option<Controller> {
    if map.len() > MAX_REPORT_MAP {
        return None;
    }
    Controller::from_map(map, pnp.and_then(pnp_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::tests::XBOX_SERIES;
    use crate::hidreport::PadEvent;

    #[test]
    fn references() {
        assert_eq!(input_id(&[1, 1]), Some(1));
        assert_eq!(input_id(&[0, 1]), Some(0));
        // Output and feature reports carry nothing for us.
        assert_eq!(input_id(&[3, 2]), None);
        assert_eq!(input_id(&[3, 3]), None);
        assert_eq!(input_id(&[1]), None);
    }

    #[test]
    fn pnp() {
        // Xbox Series: USB IDs 045e:0b13, version 0x0509.
        assert_eq!(pnp_id(&[2, 0x5e, 0x04, 0x13, 0x0b, 0x09, 0x05]), Some((0x045e, 0x0b13)));
        // A Bluetooth SIG company ID is not a USB vendor.
        assert_eq!(pnp_id(&[1, 0x5e, 0x04, 0x13, 0x0b, 0, 0]), None);
        assert_eq!(pnp_id(&[2, 0x5e]), None);
    }

    #[test]
    fn frames() {
        assert_eq!(frame(1, &[7, 8]), [0xa1, 1, 7, 8]);
        assert_eq!(frame(0, &[7, 8]), [0xa1, 7, 8]);
    }

    /// The Xbox Series controller over LE: its report map, its PnP ID and a
    /// notification of report 1 give the same events as over classic.
    #[test]
    fn xbox_series_over_le() {
        let pnp = [2, 0x5e, 0x04, 0x13, 0x0b, 0x09, 0x05];
        let mut c = controller(XBOX_SERIES, Some(&pnp)).expect("a gamepad");
        assert_eq!(c.describe(), "gamepad, 6 axis(es), 11 button(s), hat, mapped as Xbox Bluetooth layout");
        let rest = [0xeb, 0x7e, 0x5f, 0x80, 0xeb, 0x7f, 0x85, 0x80, 0, 0, 0, 0, 0, 0, 0x00, 0];
        assert_eq!(c.frame(&frame(1, &rest)).len(), 6);
        let mut a = rest;
        a[13] = 0x01;
        assert_eq!(c.frame(&frame(1, &a)), [PadEvent::Button(1, true)]);
        // Left trigger fully in: Brake, 10 bit, at bytes 8..10.
        let mut lt = a;
        lt[8] = 0xff;
        lt[9] = 0x03;
        assert_eq!(c.frame(&frame(1, &lt)), [PadEvent::Axis(0x32, 255)]);
        assert_eq!(c.release(), [PadEvent::Axis(0x32, 0), PadEvent::Button(1, false)]);
    }

    /// A keyboard's report map is no controller.
    #[test]
    fn keyboard_is_not_a_controller() {
        let keyboard = [
            0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x01, 0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
            0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x19, 0x00,
            0x29, 0x65, 0x81, 0x00, 0xc0,
        ];
        assert!(controller(&keyboard, None).is_none());
        assert!(controller(&[0; MAX_REPORT_MAP + 1], None).is_none());
    }
}
