//! Classic Bluetooth (BR/EDR) next to TrouBLE, the LE host (redox-rpi #1497
//! step 2b).
//!
//! TrouBLE knows LE only, and both share one adapter. So the packets from
//! the adapter are split below TrouBLE ([`crate::host`] reads them through a
//! [`Router`]):
//! - classic events, ACL data of classic links (by handle), SCO, and the
//!   answers to commands this module sent come here;
//! - Number Of Completed Packets is split by handle;
//! - Disconnection Complete, Encryption Change, Encryption Key Refresh and
//!   Read Remote Version Complete go where their handle belongs;
//! - everything else goes to TrouBLE, as before.
//!
//! Both write through [`Out`], which sends only whole packets, so a command
//! of one never lands inside a packet of the other. `Out` also adds the
//! classic events to TrouBLE's Set Event Mask.
//!
//! ACL buffers: the router notes Read Buffer Size and LE Read Buffer Size as
//! TrouBLE asks them. An LE size of 0 means LE shares the ACL buffers; then
//! classic data (from step 4 on) must take its credits from TrouBLE's count.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::future::poll_fn;
use std::io::{self, ErrorKind, Write};
use std::task::Poll;
use std::thread;
use std::time::{Duration, Instant};

use embassy_time::with_timeout;

use crate::hci::{error, PACKET_ACL, PACKET_COMMAND, PACKET_EVENT, PACKET_SCO};

pub const INQUIRY: u16 = 0x0401;
const SET_EVENT_MASK: u16 = 0x0c01;
const WRITE_SCAN_ENABLE: u16 = 0x0c1a;
const WRITE_CLASS_OF_DEVICE: u16 = 0x0c24;
const WRITE_INQUIRY_MODE: u16 = 0x0c45;
const WRITE_SIMPLE_PAIRING_MODE: u16 = 0x0c56;
const READ_BUFFER_SIZE: u16 = 0x1005;
const LE_READ_BUFFER_SIZE: u16 = 0x2002;

const INQUIRY_COMPLETE: u8 = 0x01;
const INQUIRY_RESULT: u8 = 0x02;
const CONNECTION_COMPLETE: u8 = 0x03;
const DISCONNECTION_COMPLETE: u8 = 0x05;
const ENCRYPTION_CHANGE: u8 = 0x08;
const READ_REMOTE_VERSION_COMPLETE: u8 = 0x0c;
const COMMAND_COMPLETE: u8 = 0x0e;
const COMMAND_STATUS: u8 = 0x0f;
const NUMBER_OF_COMPLETED_PACKETS: u8 = 0x13;
const INQUIRY_RESULT_WITH_RSSI: u8 = 0x22;
const EXTENDED_INQUIRY_RESULT: u8 = 0x2f;
const ENCRYPTION_KEY_REFRESH: u8 = 0x30;

/// Events that only classic links and inquiry have.
const CLASSIC_EVENTS: &[u8] = &[
    0x01, 0x02, 0x03, 0x04, 0x06, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x14, 0x16, 0x17, 0x18, 0x1b, 0x1c, 0x1d, 0x20, 0x22, 0x23, 0x2c,
    0x2d, 0x2f, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x38, 0x3d,
];
/// Events that belong to the link of the handle in their bytes 1 and 2.
const LINK_EVENTS: &[u8] = &[DISCONNECTION_COMPLETE, ENCRYPTION_CHANGE, READ_REMOTE_VERSION_COMPLETE, ENCRYPTION_KEY_REFRESH];
/// Linux's default event mask (page 1): the classic events and LE Meta.
/// ORed into TrouBLE's.
const CLASSIC_MASK: [u8; 8] = [0xff, 0xff, 0xfb, 0xff, 0x07, 0xf8, 0xbf, 0x3d];
/// Class of device: Computer, Desktop (Assigned Numbers, 2.8).
pub const CLASS: u32 = 0x00_01_04;
/// The General Inquiry Access Code.
const GIAC: [u8; 3] = [0x33, 0x8b, 0x9e];
/// How long a command of this module waits for its answer.
const ANSWER: Duration = Duration::from_secs(2);

fn handle_at(p: &[u8], at: usize) -> Option<u16> {
    p.get(at..at + 2).map(|h| u16::from_le_bytes([h[0], h[1]]) & 0x0fff)
}

/// Where the packets from the adapter go, and what it learns on the way.
#[derive(Default, Debug)]
pub struct Router {
    /// Handles of classic ACL links.
    pub links: BTreeSet<u16>,
    /// Commands sent here, by opcode, with how many answers are due.
    expected: BTreeMap<u16, usize>,
    /// ACL buffers: length and count, from Read Buffer Size.
    pub acl_buffers: Option<(u16, u16)>,
    /// LE buffers from LE Read Buffer Size; a length of 0: shared with ACL.
    pub le_buffers: Option<(u16, u8)>,
}

/// One packet, split: the part for TrouBLE and the part for this module.
#[derive(Debug, Default, PartialEq)]
pub struct Routed {
    pub le: Option<Vec<u8>>,
    pub classic: Option<Vec<u8>>,
}

impl Routed {
    fn le(p: Vec<u8>) -> Self {
        Self { le: Some(p), classic: None }
    }
    fn classic(p: Vec<u8>) -> Self {
        Self { le: None, classic: Some(p) }
    }
}

impl Router {
    pub fn expect(&mut self, opcode: u16) {
        *self.expected.entry(opcode).or_default() += 1;
    }

    /// The answer to `opcode` is ours, if one is due.
    fn answered(&mut self, opcode: u16) -> bool {
        match self.expected.get_mut(&opcode) {
            Some(due) => {
                *due -= 1;
                if *due == 0 {
                    self.expected.remove(&opcode);
                }
                true
            }
            None => false,
        }
    }

    /// Notes what TrouBLE's answers say about the buffers.
    fn note(&mut self, opcode: u16, ret: &[u8]) {
        match (opcode, ret) {
            (READ_BUFFER_SIZE, [0, l0, l1, _, n0, n1, ..]) => self.acl_buffers = Some((u16::from_le_bytes([*l0, *l1]), u16::from_le_bytes([*n0, *n1]))),
            (LE_READ_BUFFER_SIZE, [0, l0, l1, n, ..]) => self.le_buffers = Some((u16::from_le_bytes([*l0, *l1]), *n)),
            _ => {}
        }
    }

    /// Splits a whole packet from the adapter.
    pub fn route(&mut self, p: Vec<u8>) -> Routed {
        match p.first() {
            Some(&PACKET_ACL) => {
                if handle_at(&p, 1).is_some_and(|h| self.links.contains(&h)) {
                    Routed::classic(p)
                } else {
                    Routed::le(p)
                }
            }
            Some(&PACKET_SCO) => Routed::classic(p),
            Some(&PACKET_EVENT) if p.len() >= 3 => self.event(p),
            _ => Routed::le(p),
        }
    }

    fn event(&mut self, p: Vec<u8>) -> Routed {
        let code = p[1];
        match code {
            COMMAND_COMPLETE if p.len() >= 6 => {
                let opcode = u16::from_le_bytes([p[4], p[5]]);
                if self.answered(opcode) {
                    return Routed::classic(p);
                }
                self.note(opcode, &p[6..]);
                Routed::le(p)
            }
            COMMAND_STATUS if p.len() >= 7 => {
                if self.answered(u16::from_le_bytes([p[5], p[6]])) {
                    Routed::classic(p)
                } else {
                    Routed::le(p)
                }
            }
            NUMBER_OF_COMPLETED_PACKETS => self.completed(p),
            CONNECTION_COMPLETE => {
                // Status 0, link type 1 (ACL).
                if let ([0, ..], Some(handle), Some(1)) = (&p[3..], handle_at(&p, 4), p.get(12)) {
                    self.links.insert(handle);
                }
                Routed::classic(p)
            }
            code if LINK_EVENTS.contains(&code) => {
                let Some(handle) = handle_at(&p, 4).filter(|h| self.links.contains(h)) else {
                    return Routed::le(p);
                };
                if code == DISCONNECTION_COMPLETE && p.get(3) == Some(&0) {
                    self.links.remove(&handle);
                }
                Routed::classic(p)
            }
            code if CLASSIC_EVENTS.contains(&code) => Routed::classic(p),
            _ => Routed::le(p),
        }
    }

    /// Number Of Completed Packets, split into one for each side.
    fn completed(&self, p: Vec<u8>) -> Routed {
        let n = p.get(3).copied().unwrap_or(0) as usize;
        let entries = p.get(4..4 + n * 4).unwrap_or(&[]);
        let (classic, le): (Vec<&[u8]>, Vec<&[u8]>) =
            entries.chunks_exact(4).partition(|e| self.links.contains(&(u16::from_le_bytes([e[0], e[1]]) & 0x0fff)));
        let build = |part: Vec<&[u8]>| {
            (!part.is_empty()).then(|| {
                let mut out = vec![PACKET_EVENT, NUMBER_OF_COMPLETED_PACKETS, (1 + part.len() * 4) as u8, part.len() as u8];
                part.iter().for_each(|e| out.extend_from_slice(e));
                out
            })
        };
        if classic.is_empty() {
            return Routed::le(p);
        }
        Routed { le: build(le), classic: build(classic) }
    }
}

/// The length of the outgoing packet at the start of `buf`, if its header
/// is there.
fn outgoing_len(buf: &[u8]) -> Option<usize> {
    match *buf.first()? {
        PACKET_COMMAND | PACKET_SCO => buf.get(3).map(|&len| 4 + len as usize),
        PACKET_ACL => buf.get(3..5).map(|l| 5 + u16::from_le_bytes([l[0], l[1]]) as usize),
        // Not a packet start: passed on byte by byte.
        _ => Some(1),
    }
}

/// The adapter's `data` for writing: whole packets only.
pub struct Out {
    port: File,
    partial: RefCell<Vec<u8>>,
}

impl Out {
    pub fn new(port: File) -> Self {
        Self { port, partial: RefCell::default() }
    }

    /// Bytes as TrouBLE writes them, in pieces.
    pub fn feed(&self, bytes: &[u8]) -> io::Result<()> {
        let mut partial = self.partial.borrow_mut();
        partial.extend_from_slice(bytes);
        while let Some(len) = outgoing_len(&partial).filter(|&len| partial.len() >= len) {
            let packet: Vec<u8> = partial.drain(..len).collect();
            self.send(packet)?;
        }
        Ok(())
    }

    /// One whole packet.
    pub fn send(&self, mut packet: Vec<u8>) -> io::Result<()> {
        if let [PACKET_COMMAND, o0, o1, 8, mask @ ..] = &mut packet[..] {
            if u16::from_le_bytes([*o0, *o1]) == SET_EVENT_MASK {
                mask.iter_mut().zip(CLASSIC_MASK).for_each(|(m, c)| *m |= c);
            }
        }
        // The adapter takes a packet at once; a TCP test transport may be
        // full for a moment.
        let until = Instant::now() + Duration::from_secs(1);
        let mut rest = &packet[..];
        while !rest.is_empty() {
            match (&self.port).write(rest) {
                Ok(n) => rest = &rest[n..],
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) && Instant::now() < until => {
                    thread::sleep(Duration::from_millis(1))
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

/// The classic side: its packets and its way out.
pub struct Classic {
    pub router: Router,
    packets: VecDeque<Vec<u8>>,
    out: std::rc::Rc<Out>,
    /// What the setup did, for btd's status.
    pub setup: String,
}

impl Classic {
    pub fn new(out: std::rc::Rc<Out>) -> Self {
        Self { router: Router::default(), packets: VecDeque::new(), out, setup: "not yet".into() }
    }

    /// Takes a packet from the adapter; returns TrouBLE's part, and whether
    /// this module got something.
    pub fn take(&mut self, p: Vec<u8>) -> (Option<Vec<u8>>, bool) {
        let routed = self.router.route(p);
        let got = routed.classic.is_some();
        if let Some(classic) = routed.classic {
            // Nobody reads data of classic links before step 4.
            if self.packets.len() >= 64 {
                self.packets.pop_front();
            }
            self.packets.push_back(classic);
        }
        (routed.le, got)
    }

    /// The first packet that `want` takes.
    fn pick(&mut self, want: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
        let at = self.packets.iter().position(|p| want(p))?;
        self.packets.remove(at)
    }
}

fn is_answer(p: &[u8], opcode: u16) -> bool {
    let op = opcode.to_le_bytes();
    match p {
        [PACKET_EVENT, COMMAND_COMPLETE, _, _, o0, o1, ..] => [*o0, *o1] == op,
        [PACKET_EVENT, COMMAND_STATUS, _, _, _, o0, o1, ..] => [*o0, *o1] == op,
        _ => false,
    }
}

/// Sends a command and waits for its answer: the return parameters of a
/// Command Complete (status first), or the status of a Command Status.
pub async fn command(classic: &RefCell<Classic>, opcode: u16, params: &[u8]) -> io::Result<Vec<u8>> {
    let mut packet = vec![PACKET_COMMAND];
    packet.extend_from_slice(&opcode.to_le_bytes());
    packet.push(params.len() as u8);
    packet.extend_from_slice(params);
    let out = {
        let mut c = classic.borrow_mut();
        c.router.expect(opcode);
        c.out.clone()
    };
    out.send(packet)?;
    let answer = poll_fn(|_| match classic.borrow_mut().pick(|p| is_answer(p, opcode)) {
        Some(p) => Poll::Ready(p),
        None => Poll::Pending,
    });
    match with_timeout(embassy_time::Duration::from_millis(ANSWER.as_millis() as u64), answer).await {
        Ok(p) if p[1] == COMMAND_COMPLETE => Ok(p[6..].to_vec()),
        Ok(p) => Ok(vec![p[3]]),
        Err(_) => {
            classic.borrow_mut().router.answered(opcode);
            Err(error(format!("no answer to HCI command {opcode:04x}")))
        }
    }
}

/// Classic on: results with names (EIR), Secure Simple Pairing, the class
/// of device, page scan (others may connect). Once, after TrouBLE has set
/// the chip up (its Reset would undo this): when it has asked the LE
/// buffers, or after 5 s.
pub async fn setup(classic: &RefCell<Classic>) -> String {
    let asked = poll_fn(|_| if classic.borrow().router.le_buffers.is_some() { Poll::Ready(()) } else { Poll::Pending });
    let _ = with_timeout(embassy_time::Duration::from_secs(5), asked).await;
    let class = CLASS.to_le_bytes();
    let steps: [(u16, &[u8], &str); 4] = [
        (WRITE_INQUIRY_MODE, &[2], "eir"),
        (WRITE_SIMPLE_PAIRING_MODE, &[1], "ssp"),
        (WRITE_CLASS_OF_DEVICE, &class[..3], "class"),
        (WRITE_SCAN_ENABLE, &[2], "page_scan"),
    ];
    let mut done = Vec::new();
    for (opcode, params, name) in steps {
        match command(classic, opcode, params).await {
            Ok(ret) if ret.first() == Some(&0) => done.push(name.to_string()),
            Ok(ret) => done.push(format!("{name}:refused-{:02x}", ret.first().copied().unwrap_or(0xff))),
            Err(_) => done.push(format!("{name}:no-answer")),
        }
    }
    // TrouBLE asks only the LE buffers.
    if let Ok(ret) = command(classic, READ_BUFFER_SIZE, &[]).await {
        classic.borrow_mut().router.note(READ_BUFFER_SIZE, &ret);
    }
    let setup = done.join(",");
    classic.borrow_mut().setup = setup.clone();
    setup
}

/// A device that answered an inquiry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// As sent: least significant byte first.
    pub address: [u8; 6],
    pub class: u32,
    pub rssi: Option<i8>,
    pub name: Option<String>,
}

/// The devices in an inquiry result event's parameters.
pub fn found(code: u8, p: &[u8]) -> Vec<Found> {
    let n = p.first().copied().unwrap_or(0) as usize;
    let class_at = |at: usize| p.get(at..at + 3).map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0]));
    let address_at = |at: usize| p.get(at..at + 6).map(|a| <[u8; 6]>::try_from(a).unwrap());
    match code {
        // n addresses, n page scan repetition modes, 2n reserved, n
        // classes, n clock offsets.
        INQUIRY_RESULT => (0..n)
            .filter_map(|i| Some(Found { address: address_at(1 + i * 6)?, class: class_at(1 + n * 9 + i * 3)?, ..Found::default() }))
            .collect(),
        // n addresses, n modes, n reserved, n classes, n clock offsets, n RSSI.
        INQUIRY_RESULT_WITH_RSSI => (0..n)
            .filter_map(|i| {
                let rssi = *p.get(1 + n * 13 + i)? as i8;
                Some(Found { address: address_at(1 + i * 6)?, class: class_at(1 + n * 8 + i * 3)?, rssi: Some(rssi), name: None })
            })
            .collect(),
        // One device: address, mode, reserved, class, clock offset, RSSI, 240 bytes EIR.
        EXTENDED_INQUIRY_RESULT => {
            let Some(address) = address_at(1) else { return Vec::new() };
            let Some(class) = class_at(9) else { return Vec::new() };
            let rssi = p.get(14).map(|&r| r as i8);
            vec![Found { address, class, rssi, name: eir_name(p.get(15..).unwrap_or(&[])) }]
        }
        _ => Vec::new(),
    }
}

/// The complete or shortened name in extended inquiry response data.
pub fn eir_name(mut eir: &[u8]) -> Option<String> {
    let mut short = None;
    while let [len, rest @ ..] = eir {
        let len = *len as usize;
        if len == 0 || rest.len() < len {
            break;
        }
        let (field, next) = rest.split_at(len);
        match field[0] {
            0x09 => return Some(String::from_utf8_lossy(&field[1..]).into_owned()),
            0x08 => short = Some(String::from_utf8_lossy(&field[1..]).into_owned()),
            _ => {}
        }
        eir = next;
    }
    short
}

/// An inquiry of about `seconds`: the devices that answered, by address.
pub async fn inquiry(classic: &RefCell<Classic>, seconds: u64) -> io::Result<BTreeMap<[u8; 6], Found>> {
    // The length is in units of 1.28 s.
    let units = (seconds * 100).div_ceil(128).clamp(1, 0x30) as u8;
    let status = command(classic, INQUIRY, &[GIAC[0], GIAC[1], GIAC[2], units, 0]).await?;
    if status.first() != Some(&0) {
        return Err(error(format!("inquiry refused (status {:02x})", status.first().copied().unwrap_or(0xff))));
    }
    let mut seen = BTreeMap::new();
    let wanted = |p: &[u8]| p.first() == Some(&PACKET_EVENT) && matches!(p.get(1), Some(&(INQUIRY_COMPLETE | INQUIRY_RESULT | INQUIRY_RESULT_WITH_RSSI | EXTENDED_INQUIRY_RESULT)));
    let all = async {
        loop {
            let p = poll_fn(|_| match classic.borrow_mut().pick(wanted) {
                Some(p) => Poll::Ready(p),
                None => Poll::Pending,
            })
            .await;
            if p[1] == INQUIRY_COMPLETE {
                return;
            }
            for device in found(p[1], &p[3..]) {
                let entry: &mut Found = seen.entry(device.address).or_default();
                entry.address = device.address;
                entry.class = device.class;
                entry.rssi = device.rssi.or(entry.rssi);
                entry.name = device.name.or(entry.name.take());
            }
        }
    };
    let limit = u64::from(units) * 1280 + 3000;
    let _ = with_timeout(embassy_time::Duration::from_millis(limit), all).await;
    Ok(seen)
}

/// An inquiry straight on the adapter, without TrouBLE: for `bt` and for
/// btd while no device is paired (no session runs then).
pub fn inquiry_direct(hci: &mut crate::hci::Hci, seconds: u64) -> io::Result<BTreeMap<[u8; 6], Found>> {
    let units = (seconds * 100).div_ceil(128).clamp(1, 0x30) as u8;
    hci.command(INQUIRY, &[GIAC[0], GIAC[1], GIAC[2], units, 0])?;
    let mut seen: BTreeMap<[u8; 6], Found> = BTreeMap::new();
    let deadline = Instant::now() + Duration::from_millis(u64::from(units) * 1280 + 3000);
    while let Some((code, p)) = hci.event(deadline)? {
        if code == INQUIRY_COMPLETE {
            break;
        }
        for device in found(code, &p) {
            let entry = seen.entry(device.address).or_default();
            entry.address = device.address;
            entry.class = device.class;
            entry.rssi = device.rssi.or(entry.rssi);
            entry.name = device.name.or(entry.name.take());
        }
    }
    Ok(seen)
}

/// A device as `bt` prints it: `bredr <address> class <class> [rssi <n>] [<name>]`.
pub fn line(device: &Found) -> String {
    let address: Vec<String> = device.address.iter().rev().map(|b| format!("{b:02X}")).collect();
    let mut line = format!("bredr {} class {:06x}", address.join(":"), device.class);
    if let Some(rssi) = device.rssi {
        line += &format!(" rssi {rssi}");
    }
    if let Some(name) = &device.name {
        let name: String = name.chars().map(|c| if c.is_control() { '.' } else { c }).collect();
        line += &format!(" {name}");
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(code: u8, params: &[u8]) -> Vec<u8> {
        let mut p = vec![PACKET_EVENT, code, params.len() as u8];
        p.extend_from_slice(params);
        p
    }

    #[test]
    fn routes() {
        let mut r = Router::default();
        // LE advertising report and an LE command answer go to TrouBLE.
        assert!(r.route(event(0x3e, &[2, 1])).le.is_some());
        assert!(r.route(event(COMMAND_COMPLETE, &[1, 0x0c, 0x20, 0])).le.is_some());
        // Our command's answer comes here, once.
        r.expect(INQUIRY);
        assert!(r.route(event(COMMAND_STATUS, &[0, 1, 0x01, 0x04])).classic.is_some());
        assert!(r.route(event(COMMAND_STATUS, &[0, 1, 0x01, 0x04])).le.is_some());
        // Inquiry results are classic.
        assert!(r.route(event(INQUIRY_RESULT, &[0])).classic.is_some());
        // A classic ACL link, its data, its disconnection.
        let mut cc = vec![0, 0x0b, 0x00];
        cc.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        cc.extend_from_slice(&[1, 0]);
        assert!(r.route(event(CONNECTION_COMPLETE, &cc)).classic.is_some());
        assert!(r.links.contains(&0x0b));
        assert!(r.route(vec![PACKET_ACL, 0x0b, 0x20, 1, 0, 9]).classic.is_some());
        assert!(r.route(vec![PACKET_ACL, 0x40, 0x20, 1, 0, 9]).le.is_some());
        assert!(r.route(event(ENCRYPTION_CHANGE, &[0, 0x40, 0, 1])).le.is_some());
        assert!(r.route(event(ENCRYPTION_CHANGE, &[0, 0x0b, 0, 1])).classic.is_some());
        // Completed packets split by handle.
        let split = r.route(event(NUMBER_OF_COMPLETED_PACKETS, &[2, 0x0b, 0, 3, 0, 0x40, 0, 1, 0]));
        assert_eq!(split.le, Some(event(NUMBER_OF_COMPLETED_PACKETS, &[1, 0x40, 0, 1, 0])));
        assert_eq!(split.classic, Some(event(NUMBER_OF_COMPLETED_PACKETS, &[1, 0x0b, 0, 3, 0])));
        let le_only = event(NUMBER_OF_COMPLETED_PACKETS, &[1, 0x40, 0, 1, 0]);
        assert_eq!(r.route(le_only.clone()).le, Some(le_only));
        assert!(r.route(event(DISCONNECTION_COMPLETE, &[0, 0x0b, 0, 0x13])).classic.is_some());
        assert!(!r.links.contains(&0x0b));
        // An SCO link's Connection Complete adds no ACL handle.
        let mut sco = cc.clone();
        sco[1] = 0x0c;
        sco[9] = 0;
        r.route(event(CONNECTION_COMPLETE, &sco));
        assert!(!r.links.contains(&0x0c));
    }

    #[test]
    fn buffers() {
        let mut r = Router::default();
        r.route(event(COMMAND_COMPLETE, &[1, 0x05, 0x10, 0, 0xfd, 0x03, 64, 8, 0, 1, 0]));
        r.route(event(COMMAND_COMPLETE, &[1, 0x02, 0x20, 0, 0, 0, 0]));
        assert_eq!(r.acl_buffers, Some((1021, 8)));
        assert_eq!(r.le_buffers, Some((0, 0)));
    }

    #[test]
    fn whole_packets_and_the_mask() {
        assert_eq!(outgoing_len(&[PACKET_COMMAND, 1, 0x0c, 8]), Some(12));
        assert_eq!(outgoing_len(&[PACKET_ACL, 0x40, 0, 0x10, 0]), Some(21));
        assert_eq!(outgoing_len(&[PACKET_ACL, 0x40]), None);
    }

    #[test]
    fn inquiry_results() {
        // One device, plain result.
        let mut p = vec![1, 1, 2, 3, 4, 5, 6, 1, 0, 0, 0x0c, 0x01, 0x0a, 0, 0];
        assert_eq!(found(INQUIRY_RESULT, &p)[0].class, 0x0a010c);
        // With RSSI.
        p = vec![1, 1, 2, 3, 4, 5, 6, 1, 0, 0x04, 0x01, 0x00, 0, 0, 0xc4];
        let d = &found(INQUIRY_RESULT_WITH_RSSI, &p)[0];
        assert_eq!((d.class, d.rssi), (0x000104, Some(-60)));
        // Extended, with a name.
        p = vec![1, 1, 2, 3, 4, 5, 6, 1, 0, 0x04, 0x01, 0x00, 0, 0, 0xc4, 5, 0x09, b'a', b'b', b'c', b'd', 0];
        let d = &found(EXTENDED_INQUIRY_RESULT, &p)[0];
        assert_eq!(d.name.as_deref(), Some("abcd"));
        assert_eq!(line(d), "bredr 06:05:04:03:02:01 class 000104 rssi -60 abcd");
        assert_eq!(eir_name(&[3, 0x08, b'x', b'y', 0]), Some("xy".into()));
    }
}
