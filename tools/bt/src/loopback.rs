//! HCI local loopback (`bt loopback`): the chip sends every ACL packet
//! straight back, so the UART is checked in both directions at its rate
//! (redox-rpi #1497 step 1).

use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

use crate::hci::*;

/// How long without a packet back before the rest counts as lost.
const STALL: Duration = Duration::from_secs(5);
/// Packets sent ahead at most, whatever the chip's buffers allow.
const WINDOW: usize = 8;

/// What came back.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub packets: usize,
    pub size: usize,
    pub sent: usize,
    pub back: usize,
    pub wrong: usize,
    pub millis: u128,
}

impl Report {
    /// Bytes that came back as sent.
    pub fn good_bytes(&self) -> usize {
        (self.back - self.wrong) * self.size
    }

    /// Payload in each direction, in kbit/s.
    pub fn kbits(&self) -> u128 {
        (self.good_bytes() as u128 * 8) / self.millis.max(1)
    }
}

/// The payload of packet `seq`: a pattern that differs from packet to
/// packet, so a lost or doubled packet shows.
pub fn pattern(seq: usize, len: usize) -> Vec<u8> {
    let mut x = (seq as u32).wrapping_mul(0x9e37_79b9) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

/// ACL packet length and count from the answer to Read Buffer Size.
pub fn buffer_size(ret: &[u8]) -> Option<(usize, usize)> {
    match ret {
        [l0, l1, _, n0, n1, ..] => Some((u16::from_le_bytes([*l0, *l1]) as usize, u16::from_le_bytes([*n0, *n1]) as usize)),
        _ => None,
    }
}

/// The handle of an ACL link from a Connection Complete event's parameters.
pub fn acl_handle(params: &[u8]) -> Option<u16> {
    match params {
        [0, h0, h1, _, _, _, _, _, _, 1, ..] => Some(u16::from_le_bytes([*h0, *h1]) & 0x0fff),
        _ => None,
    }
}

/// Packets the chip has finished with, from Number Of Completed Packets.
pub fn completed(params: &[u8]) -> usize {
    let n = params.first().copied().unwrap_or(0) as usize;
    (0..n).filter_map(|i| params.get(1 + 4 * i + 2..1 + 4 * i + 4)).map(|c| u16::from_le_bytes([c[0], c[1]]) as usize).sum()
}

/// Sends `bytes` (rounded up to whole packets) through local loopback and
/// compares what comes back. The chip is reset afterwards.
pub fn run(hci: &mut Hci, bytes: usize) -> io::Result<Report> {
    let (len, count) = buffer_size(&hci.command(READ_BUFFER_SIZE, &[])?).ok_or_else(|| error("short Read Buffer Size answer".into()))?;
    let size = len.clamp(1, 1021);
    let mut credits = count.clamp(1, WINDOW);
    // The Pi 400's chip sends the Connection Complete events before the
    // Command Complete of Write Loopback Mode, the 3B+'s after it (Pi test
    // 1281): take both in either order.
    hci.send(WRITE_LOOPBACK_MODE, &[1])?;
    let op = WRITE_LOOPBACK_MODE.to_le_bytes();
    let deadline = Instant::now() + Duration::from_secs(2);
    let (mut handle, mut done) = (None, false);
    let handle = loop {
        match hci.event(deadline)? {
            Some((EVENT_CONNECTION_COMPLETE, p)) => handle = handle.or(acl_handle(&p)),
            Some((EVENT_COMMAND_COMPLETE, p)) if p.len() >= 4 && p[1..3] == op => {
                if p[3] != 0 {
                    return Err(error(format!("Write Loopback Mode refused (status {:02x})", p[3])));
                }
                done = true;
            }
            Some(_) => {}
            None => {
                hci.command(WRITE_LOOPBACK_MODE, &[0]).ok();
                return Err(error(if done { "no ACL link in loopback mode" } else { "no answer to Write Loopback Mode" }.into()));
            }
        }
        if let (Some(handle), true) = (handle, done) {
            break handle;
        }
    };
    let mut report = Report { packets: bytes.div_ceil(size), size, ..Report::default() };
    let mut expected = VecDeque::new();
    let started = Instant::now();
    let mut last = Instant::now();
    while report.back < report.packets {
        while credits > 0 && report.sent < report.packets {
            let data = pattern(report.sent, size);
            hci.send_acl(handle, &data)?;
            expected.push_back(data);
            report.sent += 1;
            credits -= 1;
        }
        match hci.packet(Instant::now() + Duration::from_millis(200))? {
            Some(p) if p[0] == PACKET_ACL => {
                if expected.pop_front().as_deref() != Some(&p[5..]) {
                    report.wrong += 1;
                }
                report.back += 1;
                // A packet that is back has left the chip's buffer.
                credits += 1;
                last = Instant::now();
            }
            // Number Of Completed Packets and the rest: the returns count.
            Some(_) => {}
            None if last.elapsed() > STALL => break,
            None => {}
        }
    }
    report.millis = started.elapsed().as_millis();
    hci.command(WRITE_LOOPBACK_MODE, &[0]).ok();
    hci.command(RESET, &[]).ok();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_differ() {
        assert_eq!(pattern(3, 100), pattern(3, 100));
        assert_ne!(pattern(3, 100), pattern(4, 100));
        assert_eq!(pattern(0, 1021).len(), 1021);
    }

    #[test]
    fn answers() {
        assert_eq!(buffer_size(&[0xfd, 0x03, 0x40, 0x08, 0x00, 0x01, 0x00]), Some((1021, 8)));
        assert_eq!(buffer_size(&[1]), None);
        // Connection Complete: status 0, handle 0x0b, address, ACL link.
        assert_eq!(acl_handle(&[0, 0x0b, 0, 1, 2, 3, 4, 5, 6, 1, 0]), Some(0x0b));
        assert_eq!(acl_handle(&[0, 0x0c, 0, 1, 2, 3, 4, 5, 6, 0, 0]), None);
        assert_eq!(acl_handle(&[2, 0x0b, 0, 1, 2, 3, 4, 5, 6, 1, 0]), None);
        assert_eq!(completed(&[2, 0x0b, 0, 3, 0, 0x0c, 0, 1, 0]), 4);
    }

    #[test]
    fn rate() {
        let r = Report { packets: 2, size: 1000, sent: 2, back: 2, wrong: 1, millis: 8 };
        assert_eq!(r.good_bytes(), 1000);
        assert_eq!(r.kbits(), 1000);
    }
}
