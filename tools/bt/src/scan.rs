//! The LE scan.

use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

use crate::hci::*;

const STOP_CHECK: Duration = Duration::from_secs(1);

/// The name in advertising data: Complete (09) or Shortened (08) Local Name.
pub fn ad_name(mut data: &[u8]) -> Option<String> {
    while let [len, rest @ ..] = data {
        let len = *len as usize;
        if len == 0 || rest.len() < len {
            break;
        }
        if matches!(rest[0], 0x08 | 0x09) {
            return Some(printable(&rest[1..len]));
        }
        data = &rest[len..];
    }
    None
}

/// What a scan found.
pub struct Found {
    pub reports: usize,
    /// Address, then signal strength and name of the last report with one.
    pub devices: BTreeMap<String, (i8, Option<String>)>,
}

impl Found {
    /// As `bt scan` prints it: a line per device, then the counts.
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .devices
            .iter()
            .map(|(addr, (rssi, name))| format!("le {addr} rssi {rssi} {}", name.as_deref().unwrap_or("")))
            .collect();
        lines.push(format!("scan: {} reports", self.reports));
        lines.push(format!("scan: {} devices", self.devices.len()));
        lines
    }
}

/// Looks for LE devices for `seconds`. Ends early, with what it has, when
/// `stop` says so (asked every second).
pub fn le_scan(hci: &mut Hci, seconds: u64, stop: impl Fn() -> bool) -> io::Result<Found> {
    hci.command(SET_EVENT_MASK, &EVENT_MASK.to_le_bytes())?;
    // Older controllers want the host to say it does LE; newer ones may
    // not know the command.
    let _ = hci.command(WRITE_LE_HOST_SUPPORTED, &[1, 0]);
    // Active scan (scan requests bring the names), 60 ms interval, 30 ms
    // window, public address, all advertisers.
    hci.command(LE_SET_SCAN_PARAMETERS, &[1, 0x60, 0x00, 0x30, 0x00, 0, 0])?;
    hci.command(LE_SET_SCAN_ENABLE, &[1, 1])?;
    let mut found = Found { reports: 0, devices: BTreeMap::new() };
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline && !stop() {
        let Some((code, p)) = hci.event(deadline.min(Instant::now() + STOP_CHECK))? else {
            continue;
        };
        if code != EVENT_LE_META || p.first() != Some(&LE_ADVERTISING_REPORT) {
            continue;
        }
        // Reports one after the other: type, address type, address, data
        // length, data, RSSI.
        let mut rest = &p[2..];
        for _ in 0..p.get(1).copied().unwrap_or(0) {
            if rest.len() < 9 || rest.len() < 9 + rest[8] as usize + 1 {
                break;
            }
            found.reports += 1;
            let len = rest[8] as usize;
            let entry = found.devices.entry(address(&rest[2..8])).or_insert((0, None));
            entry.0 = rest[9 + len] as i8;
            if let Some(name) = ad_name(&rest[9..9 + len]) {
                entry.1 = Some(name);
            }
            rest = &rest[10 + len..];
        }
    }
    hci.command(LE_SET_SCAN_ENABLE, &[0, 0])?;
    Ok(found)
}
