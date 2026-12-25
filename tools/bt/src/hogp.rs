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

/// How a controller's GATT client ended.
pub enum Ended {
    /// The report map has no gamepad: btd leaves the device alone.
    NoGamepad,
    /// The link went away.
    Gone,
    Failed(String),
}

/// How long the device may take to answer the questions before the reports.
const SETUP_TIMEOUT: embassy_time::Duration = embassy_time::Duration::from_secs(10);
/// Characteristics in the HID service: Xbox controllers have about ten.
const MAX_CHARACTERISTICS: usize = 24;

/// Runs a controller on an encrypted LE link until the link goes. `open`
/// gives the controller's sink once it is known to be a gamepad; `say`
/// takes the log lines.
pub async fn run<'r>(
    stack: &trouble_host::Stack<'r, crate::host::Chip<'r>, crate::host::Pool>,
    conn: &trouble_host::connection::Connection<'_, crate::host::Pool>,
    open: impl FnOnce() -> std::io::Result<Box<dyn crate::hid::Sink>>,
    say: &dyn Fn(String),
) -> Ended {
    use embassy_futures::select::{select, Either};
    use trouble_host::prelude::*;

    let client = match GattClient::<crate::host::Chip<'r>, crate::host::Pool, 10>::new(stack, conn).await {
        Ok(client) => client,
        Err(err) => return Ended::Failed(format!("cannot ask the device what it is: {err:?}")),
    };
    let work = async {
        // All notifications, from before the first CCCD is written.
        let mut listener = client.listen_all().map_err(|err| format!("cannot listen: {err:?}"))?;
        let setup = async {
            let services = client.services_by_uuid(&Uuid::new_short(HID_SERVICE)).await.map_err(|err| format!("no input service: {err:?}"))?;
            let service = services.first().ok_or("the device has no input service")?.clone();
            let map_char: Characteristic<[u8]> =
                client.characteristic_by_uuid(&service, &Uuid::new_short(REPORT_MAP)).await.map_err(|err| format!("no report map: {err:?}"))?;
            let mut map = vec![0; MAX_REPORT_MAP + 1];
            let len = client.read_characteristic(&map_char, &mut map).await.map_err(|err| format!("cannot read the report map: {err:?}"))?;
            map.truncate(len);
            // The PnP ID is optional; without it no quirk applies.
            let mut pnp = [0u8; 7];
            let pnp_len = async {
                let info = client.services_by_uuid(&Uuid::new_short(DEVICE_INFORMATION)).await.ok()?;
                let info = info.first()?.clone();
                let id: Characteristic<[u8]> = client.characteristic_by_uuid(&info, &Uuid::new_short(PNP_ID)).await.ok()?;
                client.read_characteristic(&id, &mut pnp).await.ok()
            }
            .await;
            // For a controller that maps wrongly: what it says it is.
            let hex: Vec<String> = map.iter().map(|b| format!("{b:02x}")).collect();
            say(format!(" report descriptor: {}", hex.join(" ")));
            let Some(controller) = controller(&map, pnp_len.map(|n| &pnp[..n.min(7)])) else {
                return Ok(None);
            };
            // Every input report that can notify: its value handle and ID.
            let chars = client.characteristics::<MAX_CHARACTERISTICS>(&service).await.map_err(|err| format!("cannot list the reports: {err:?}"))?;
            let mut inputs = std::collections::BTreeMap::new();
            for ch in chars.iter().filter(|c| c.uuid == Uuid::new_short(REPORT)) {
                let Some(cccd) = ch.cccd_handle else { continue };
                let Ok(reference) = client.descriptor_by_uuid::<[u8], [u8]>(ch, &Uuid::new_short(REPORT_REFERENCE)).await else { continue };
                let mut value = [0u8; 2];
                let n = client.read_descriptor(&reference, &mut value).await.map_err(|err| format!("cannot read a report reference: {err:?}"))?;
                let Some(id) = input_id(&value[..n]) else { continue };
                // Written again on every connect: some controllers forget it.
                client.write_handle(cccd, &[1, 0]).await.map_err(|err| format!("cannot turn on report {id}: {err:?}"))?;
                inputs.insert(ch.handle, id);
            }
            if inputs.is_empty() {
                return Err("the device has no input report".to_string());
            }
            Ok(Some((controller, inputs)))
        };
        let (controller, inputs) = match embassy_time::with_timeout(SETUP_TIMEOUT, setup).await {
            Err(_) => return Err("the device does not say what it is".to_string()),
            Ok(Err(err)) => return Err(err),
            Ok(Ok(None)) => return Ok(Ended::NoGamepad),
            Ok(Ok(Some(found))) => found,
        };
        let sink = open().map_err(|err| format!("cannot open the input producer: {err}"))?;
        say(format!(": {}, {} input report(s)", controller.describe(), inputs.len()));
        // Lets go of what is held however this ends, also when dropped.
        let mut active = Active { controller, sink };
        loop {
            let note = listener.next().await;
            if let Some(id) = inputs.get(&note.handle()) {
                active.frame(&frame(*id, note.as_ref()));
            }
        }
    };
    // The client's task takes the device's answers and notifications; it
    // ends when the link goes.
    match select(client.task(), work).await {
        Either::First(_) => Ended::Gone,
        Either::Second(Ok::<Ended, String>(ended)) => ended,
        Either::Second(Err(err)) => Ended::Failed(err),
    }
}

/// A controller and its sink while the link runs.
struct Active {
    controller: Controller,
    sink: Box<dyn crate::hid::Sink>,
}

impl Active {
    fn frame(&mut self, frame: &[u8]) {
        let events = self.controller.frame(frame);
        if !events.is_empty() {
            self.sink.send(&events);
        }
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        let events = self.controller.release();
        if !events.is_empty() {
            self.sink.send(&events);
        }
    }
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
