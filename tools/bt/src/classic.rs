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

/// A classic link, by the device's address.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Link {
    pub handle: u16,
    /// The status of Authentication Complete, once it came.
    pub authenticated: Option<u8>,
    /// The status of Encryption Change, once it came, and whether it is on.
    pub encryption: Option<(u8, bool)>,
}

/// A pairing that runs now (#1497 step 3), as the events tell it.
#[derive(Debug, Default)]
pub struct Pairing {
    pub address: [u8; 6],
    /// The other side's IO capability.
    pub their_io: Option<u8>,
    /// The number to compare, until the user has answered.
    pub compare: Option<u32>,
    /// Status of Simple Pairing Complete.
    pub done: Option<u8>,
    /// The new link key and its type.
    pub key: Option<([u8; 16], u8)>,
}

/// The classic side: its packets and its way out.
pub struct Classic {
    pub router: Router,
    packets: VecDeque<Vec<u8>>,
    out: std::rc::Rc<Out>,
    /// What the setup did, for btd's status.
    pub setup: String,
    /// Link keys of the paired classic devices, by address. Never printed.
    pub keys: BTreeMap<[u8; 6], [u8; 16]>,
    pub links: BTreeMap<[u8; 6], Link>,
    /// Connections that failed, with the status, until someone looks.
    pub failed: BTreeMap<[u8; 6], u8>,
    pub pairing: Option<Pairing>,
    /// Commands whose answers nobody waits for.
    ignored: BTreeMap<u16, usize>,
    /// L2CAP on the classic links (step 4).
    pub l2cap: crate::l2cap::L2cap,
    /// ACL packets the chip takes now (from Read Buffer Size), and the ones
    /// it has not finished, by link.
    pub credits: Option<u16>,
    inflight: BTreeMap<u16, u16>,
    /// The media channel of a stream to headphones and btaudio's packets
    /// for it (step 7).
    pub media: Option<(u16, std::sync::Arc<crate::avdtp::Media>)>,
    /// Paired devices disconnected on request: their connections are
    /// refused until `connect` (#1497 step 9).
    pub held: std::collections::BTreeSet<[u8; 6]>,
}

impl Classic {
    pub fn new(out: std::rc::Rc<Out>) -> Self {
        Self {
            router: Router::default(),
            packets: VecDeque::new(),
            out,
            setup: "not yet".into(),
            keys: BTreeMap::new(),
            links: BTreeMap::new(),
            failed: BTreeMap::new(),
            pairing: None,
            ignored: BTreeMap::new(),
            l2cap: crate::l2cap::L2cap::serving_sdp(),
            credits: None,
            inflight: BTreeMap::new(),
            media: None,
            held: Default::default(),
        }
    }

    /// Sends queued ACL packets while the chip has buffers for them.
    fn pump(&mut self) {
        crate::avdtp::pump(self);
        while self.credits.is_some_and(|n| n > 0) {
            let Some((handle, packet)) = self.l2cap.out.pop_front() else { break };
            if !self.links.values().any(|link| link.handle == handle) {
                continue;
            }
            if self.out.send(packet).is_err() {
                break;
            }
            self.credits = self.credits.map(|n| n - 1);
            *self.inflight.entry(handle).or_default() += 1;
        }
    }

    /// Whether the link to this device is up and encrypted.
    pub fn encrypted(&self, address: &[u8; 6]) -> bool {
        self.links.get(address).is_some_and(|link| link.encryption == Some((0, true)))
    }

    /// Takes a packet from the adapter; returns TrouBLE's part, and whether
    /// this module got something.
    pub fn take(&mut self, p: Vec<u8>) -> (Option<Vec<u8>>, bool) {
        let routed = self.router.route(p);
        let got = routed.classic.is_some();
        if let Some(classic) = routed.classic {
            // Data goes to L2CAP at once: a burst of pieces (an echo, an
            // SDP answer) is longer than the queue, and a lost start makes
            // the whole frame lost. L2CAP limits what it keeps itself.
            if classic.first() == Some(&PACKET_ACL) {
                crate::l2cap::acl_in(self, &classic);
                return (routed.le, got);
            }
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
        let mut c = classic.borrow_mut();
        c.router.note(READ_BUFFER_SIZE, &ret);
        // Classic's own count only if LE has buffers of its own; with shared
        // buffers TrouBLE counts the same ones, so classic takes one.
        let separate = c.router.le_buffers.is_some_and(|(len, _)| len != 0);
        c.credits = c.router.acl_buffers.map(|(_, count)| if separate { count } else { 1 });
    }
    let setup = done.join(",");
    classic.borrow_mut().setup = setup.clone();
    setup
}

const CREATE_CONNECTION: u16 = 0x0405;
const DISCONNECT: u16 = 0x0406;
const ACCEPT_CONNECTION_REQUEST: u16 = 0x0409;
const REJECT_CONNECTION_REQUEST: u16 = 0x040a;
const LINK_KEY_REQUEST_REPLY: u16 = 0x040b;
const LINK_KEY_REQUEST_NEGATIVE_REPLY: u16 = 0x040c;
const AUTHENTICATION_REQUESTED: u16 = 0x0411;
const SET_CONNECTION_ENCRYPTION: u16 = 0x0413;
const REJECT_SYNCHRONOUS_CONNECTION_REQUEST: u16 = 0x042a;
const IO_CAPABILITY_REQUEST_REPLY: u16 = 0x042b;
const USER_CONFIRMATION_REQUEST_REPLY: u16 = 0x042c;
const USER_CONFIRMATION_REQUEST_NEGATIVE_REPLY: u16 = 0x042d;
const IO_CAPABILITY_REQUEST_NEGATIVE_REPLY: u16 = 0x0434;

const CONNECTION_REQUEST: u8 = 0x04;
const AUTHENTICATION_COMPLETE: u8 = 0x06;
const REMOTE_NAME_REQUEST_COMPLETE: u8 = 0x07;
const LINK_KEY_REQUEST: u8 = 0x17;
const LINK_KEY_NOTIFICATION: u8 = 0x18;
const IO_CAPABILITY_REQUEST: u8 = 0x31;
const IO_CAPABILITY_RESPONSE: u8 = 0x32;
const USER_CONFIRMATION_REQUEST: u8 = 0x33;
const SIMPLE_PAIRING_COMPLETE: u8 = 0x36;

/// Our IO capability: a display and a yes/no answer (`bt pair` asks).
const DISPLAY_YES_NO: u8 = 0x01;
const NO_INPUT_NO_OUTPUT: u8 = 0x03;
/// MITM protection, dedicated bonding.
const AUTH_DEDICATED_MITM: u8 = 0x03;
/// Pairing Not Allowed; Unacceptable BD_ADDR; Remote User Terminated.
const PAIRING_NOT_ALLOWED: u8 = 0x18;
const UNACCEPTABLE_ADDRESS: u8 = 0x0f;
const USER_ENDED: u8 = 0x13;
/// How long paging a device may take (the chip's own page timeout is 5.12 s).
const PAGE: Duration = Duration::from_secs(8);
/// How long the other side may take for each step of a pairing; the user
/// may have to compare numbers.
const PAIR_STEP: Duration = Duration::from_secs(60);
const SECURE: Duration = Duration::from_secs(10);

/// Sends a command whose answer nobody waits for.
fn tell(classic: &RefCell<Classic>, opcode: u16, params: &[u8]) {
    let out = {
        let mut c = classic.borrow_mut();
        c.router.expect(opcode);
        *c.ignored.entry(opcode).or_default() += 1;
        c.out.clone()
    };
    let mut packet = vec![PACKET_COMMAND];
    packet.extend_from_slice(&opcode.to_le_bytes());
    packet.push(params.len() as u8);
    packet.extend_from_slice(params);
    // A lost reply ends the step it belongs to with a timeout.
    let _ = out.send(packet);
}

fn address_at(p: &[u8], at: usize) -> Option<[u8; 6]> {
    p.get(at..at + 6).map(|a| a.try_into().unwrap())
}

impl Classic {
    /// Whether `serve` takes this packet: everything but the answers that
    /// `command` and the inquiry wait for.
    fn serves(&self, p: &[u8]) -> bool {
        match p {
            [PACKET_EVENT, COMMAND_COMPLETE, _, _, o0, o1, ..] | [PACKET_EVENT, COMMAND_STATUS, _, _, _, o0, o1, ..] => {
                self.ignored.contains_key(&u16::from_le_bytes([*o0, *o1]))
            }
            [PACKET_EVENT, code, ..] => {
                !matches!(*code, INQUIRY_COMPLETE | INQUIRY_RESULT | INQUIRY_RESULT_WITH_RSSI | EXTENDED_INQUIRY_RESULT | REMOTE_NAME_REQUEST_COMPLETE)
            }
            // Data of classic links: nobody reads it before step 4.
            _ => true,
        }
    }

    fn pairing_with(&mut self, address: &[u8; 6]) -> Option<&mut Pairing> {
        self.pairing.as_mut().filter(|pairing| pairing.address == *address)
    }

    fn link_by_handle(&mut self, handle: u16) -> Option<&mut Link> {
        self.links.values_mut().find(|link| link.handle == handle)
    }
}

/// Answers the chip for the classic links, for as long as the session
/// runs: connection requests from paired devices, their link keys, and the
/// steps of a pairing that runs. Never ends.
pub async fn serve(classic: &RefCell<Classic>) {
    loop {
        let p = poll_fn(|_| {
            let mut c = classic.borrow_mut();
            c.pump();
            let at = c.packets.iter().position(|p| c.serves(p));
            match at.and_then(|at| c.packets.remove(at)) {
                Some(p) => Poll::Ready(p),
                None => Poll::Pending,
            }
        })
        .await;
        handle(classic, &p);
    }
}

fn handle(classic: &RefCell<Classic>, p: &[u8]) {
    if p.first() == Some(&PACKET_ACL) {
        return crate::l2cap::acl_in(&mut classic.borrow_mut(), p);
    }
    let [PACKET_EVENT, code, _, e @ ..] = p else { return };
    let mut c = classic.borrow_mut();
    match *code {
        NUMBER_OF_COMPLETED_PACKETS => {
            let n = e.first().copied().unwrap_or(0) as usize;
            for entry in e.get(1..1 + n * 4).unwrap_or(&[]).chunks_exact(4) {
                let (handle, done) = (u16::from_le_bytes([entry[0], entry[1]]) & 0x0fff, u16::from_le_bytes([entry[2], entry[3]]));
                let inflight = c.inflight.entry(handle).or_default();
                let done = done.min(*inflight);
                *inflight -= done;
                c.credits = c.credits.map(|n| n + done);
            }
        }
        COMMAND_COMPLETE | COMMAND_STATUS => {
            let at = if *code == COMMAND_COMPLETE { 1 } else { 2 };
            if let Some(o) = e.get(at..at + 2) {
                let opcode = u16::from_le_bytes([o[0], o[1]]);
                if let Some(due) = c.ignored.get_mut(&opcode) {
                    *due -= 1;
                    if *due == 0 {
                        c.ignored.remove(&opcode);
                    }
                }
            }
        }
        CONNECTION_COMPLETE => {
            // Status, handle, address, link type 1 (ACL), encryption.
            let (Some(&status), Some(handle), Some(address), Some(1)) = (e.first(), handle_at(e, 1), address_at(e, 3), e.get(9)) else { return };
            if status == 0 {
                c.links.insert(address, Link { handle, ..Link::default() });
                c.failed.remove(&address);
            } else {
                c.failed.insert(address, status);
            }
        }
        CONNECTION_REQUEST => {
            let (Some(address), Some(&kind)) = (address_at(e, 0), e.get(9)) else { return };
            let known = (c.keys.contains_key(&address) && !c.held.contains(&address)) || c.pairing_with(&address).is_some();
            drop(c);
            match (kind, known) {
                // Stay peripheral: headphones that come back expect it.
                (1, true) => tell(classic, ACCEPT_CONNECTION_REQUEST, &[&address[..], &[0x01]].concat()),
                (1, false) => tell(classic, REJECT_CONNECTION_REQUEST, &[&address[..], &[UNACCEPTABLE_ADDRESS]].concat()),
                _ => tell(classic, REJECT_SYNCHRONOUS_CONNECTION_REQUEST, &[&address[..], &[UNACCEPTABLE_ADDRESS]].concat()),
            }
        }
        DISCONNECTION_COMPLETE => {
            if let (Some(0), Some(handle)) = (e.first(), handle_at(e, 1)) {
                c.links.retain(|_, link| link.handle != handle);
                // The chip drops what it had not sent of this link.
                let lost = c.inflight.remove(&handle).unwrap_or(0);
                c.credits = c.credits.map(|n| n + lost);
                c.l2cap.link_lost(handle);
            }
        }
        AUTHENTICATION_COMPLETE => {
            if let (Some(&status), Some(handle)) = (e.first(), handle_at(e, 1)) {
                if let Some(link) = c.link_by_handle(handle) {
                    link.authenticated = Some(status);
                }
            }
        }
        ENCRYPTION_CHANGE => {
            if let (Some(&status), Some(handle), Some(&on)) = (e.first(), handle_at(e, 1), e.get(3)) {
                if let Some(link) = c.link_by_handle(handle) {
                    link.encryption = Some((status, on != 0));
                }
            }
        }
        LINK_KEY_REQUEST => {
            let Some(address) = address_at(e, 0) else { return };
            // A pairing makes a new key; a paired device gets its own.
            let key = if c.pairing_with(&address).is_some() { None } else { c.keys.get(&address).copied() };
            drop(c);
            match key {
                Some(key) => tell(classic, LINK_KEY_REQUEST_REPLY, &[&address[..], &key[..]].concat()),
                None => tell(classic, LINK_KEY_REQUEST_NEGATIVE_REPLY, &address),
            }
        }
        IO_CAPABILITY_REQUEST => {
            let Some(address) = address_at(e, 0) else { return };
            // Only the pairing that the user started; a paired device that
            // lost its key does not get a new one this way.
            let pairing = c.pairing_with(&address).is_some();
            drop(c);
            if pairing {
                tell(classic, IO_CAPABILITY_REQUEST_REPLY, &[&address[..], &[DISPLAY_YES_NO, 0, AUTH_DEDICATED_MITM]].concat());
            } else {
                tell(classic, IO_CAPABILITY_REQUEST_NEGATIVE_REPLY, &[&address[..], &[PAIRING_NOT_ALLOWED]].concat());
            }
        }
        IO_CAPABILITY_RESPONSE => {
            if let (Some(address), Some(&io)) = (address_at(e, 0), e.get(6)) {
                if let Some(pairing) = c.pairing_with(&address) {
                    pairing.their_io = Some(io);
                }
            }
        }
        USER_CONFIRMATION_REQUEST => {
            let (Some(address), Some(v)) = (address_at(e, 0), e.get(6..10)) else { return };
            let value = u32::from_le_bytes(v.try_into().unwrap());
            let just_works = match c.pairing_with(&address) {
                // Nothing to compare on a device without a display: Just Works.
                Some(pairing) if pairing.their_io == Some(NO_INPUT_NO_OUTPUT) => true,
                Some(pairing) => {
                    pairing.compare = Some(value);
                    return;
                }
                None => false,
            };
            drop(c);
            let opcode = if just_works { USER_CONFIRMATION_REQUEST_REPLY } else { USER_CONFIRMATION_REQUEST_NEGATIVE_REPLY };
            tell(classic, opcode, &address);
        }
        SIMPLE_PAIRING_COMPLETE => {
            if let (Some(&status), Some(address)) = (e.first(), address_at(e, 1)) {
                if let Some(pairing) = c.pairing_with(&address) {
                    pairing.done = Some(status);
                }
            }
        }
        LINK_KEY_NOTIFICATION => {
            if let (Some(address), Some(key), Some(&kind)) = (address_at(e, 0), e.get(6..22), e.get(22)) {
                if let Some(pairing) = c.pairing_with(&address) {
                    pairing.key = Some((key.try_into().unwrap(), kind));
                }
            }
        }
        _ => {}
    }
}

/// Waits until `what` gives something, at most `time`.
async fn until<T>(classic: &RefCell<Classic>, time: Duration, what: impl Fn(&mut Classic) -> Option<T>) -> Option<T> {
    let wait = poll_fn(|_| match what(&mut classic.borrow_mut()) {
        Some(value) => Poll::Ready(value),
        None => Poll::Pending,
    });
    with_timeout(embassy_time::Duration::from_millis(time.as_millis() as u64), wait).await.ok()
}

fn status_text(what: &str, status: u8) -> String {
    match status {
        0x04 | 0x08 => format!("{what}: the device does not answer"),
        0x05 => format!("{what}: the device refused the key"),
        0x06 => format!("{what}: the device has no key"),
        0x13 | 0x16 => format!("{what}: the connection was ended"),
        0x18 => format!("{what}: the device does not allow pairing"),
        _ => format!("{what} failed (status {status:02x})"),
    }
}

/// A link to the device: the one that is up, or a new one (the device
/// must be connectable).
pub async fn connect(classic: &RefCell<Classic>, address: [u8; 6], scan_mode: u8) -> Result<u16, String> {
    if let Some(link) = classic.borrow().links.get(&address) {
        return Ok(link.handle);
    }
    classic.borrow_mut().failed.remove(&address);
    // DM1, DH1, DM3, DH3, DM5, DH5; clock offset unknown; role switch allowed.
    let params = [&address[..], &[0x18, 0xcc, scan_mode, 0, 0, 0, 1]].concat();
    let status = command(classic, CREATE_CONNECTION, &params).await.map_err(|err| err.to_string())?;
    if status.first() != Some(&0) {
        return Err(status_text("connecting", status.first().copied().unwrap_or(0xff)));
    }
    let done = until(classic, PAGE, |c| match (c.links.get(&address), c.failed.remove(&address)) {
        (Some(link), _) => Some(Ok(link.handle)),
        (None, Some(status)) => Some(Err(status)),
        (None, None) => None,
    });
    match done.await {
        Some(Ok(handle)) => Ok(handle),
        Some(Err(status)) => Err(status_text("connecting", status)),
        None => Err("connecting: the device does not answer".into()),
    }
}

/// Authentication with the stored key (or a pairing, while one runs), then
/// encryption.
pub async fn secure(classic: &RefCell<Classic>, address: [u8; 6], time: Duration) -> Result<(), String> {
    let handle = classic.borrow().links.get(&address).map(|link| link.handle).ok_or("the device ended the connection")?;
    let gone = |c: &Classic| !c.links.get(&address).is_some_and(|link| link.handle == handle);
    if classic.borrow().links[&address].authenticated != Some(0) {
        if let Some(link) = classic.borrow_mut().links.get_mut(&address) {
            link.authenticated = None;
        }
        let status = command(classic, AUTHENTICATION_REQUESTED, &handle.to_le_bytes()).await.map_err(|err| err.to_string())?;
        if status.first() != Some(&0) {
            return Err(status_text("authentication", status.first().copied().unwrap_or(0xff)));
        }
        let done = until(classic, time, |c| if gone(c) { Some(Err(USER_ENDED)) } else { c.links[&address].authenticated.map(|s| if s == 0 { Ok(()) } else { Err(s) }) });
        match done.await {
            Some(Ok(())) => {}
            Some(Err(status)) => return Err(status_text("authentication", status)),
            None => return Err("authentication: the device gave no answer in time".into()),
        }
    }
    if classic.borrow().encrypted(&address) {
        return Ok(());
    }
    let status = command(classic, SET_CONNECTION_ENCRYPTION, &[&handle.to_le_bytes()[..], &[1]].concat()).await.map_err(|err| err.to_string())?;
    if status.first() != Some(&0) {
        return Err(status_text("encryption", status.first().copied().unwrap_or(0xff)));
    }
    let done = until(classic, SECURE, |c| if gone(c) { Some(Err(USER_ENDED)) } else { c.links[&address].encryption.map(|(s, on)| if s == 0 && on { Ok(()) } else { Err(s) }) });
    match done.await {
        Some(Ok(())) => Ok(()),
        Some(Err(status)) => Err(status_text("encryption", status)),
        None => Err("encryption: the device gave no answer in time".into()),
    }
}

/// Ends the link to the device, if there is one.
pub fn disconnect(classic: &RefCell<Classic>, address: &[u8; 6]) {
    let handle = classic.borrow().links.get(address).map(|link| link.handle);
    if let Some(handle) = handle {
        tell(classic, DISCONNECT, &[&handle.to_le_bytes()[..], &[USER_ENDED]].concat());
    }
}

/// What a classic pairing gives: the link key, and whether the user
/// compared numbers (an authenticated key, types 5 and 8).
pub struct Paired {
    pub key: [u8; 16],
    pub compared: bool,
}

/// Pairs with the device: connects, authenticates with Secure Simple
/// Pairing and encrypts. `compare` shows the number and returns the user's
/// answer; it runs only if the device has a display.
pub async fn pair<F: std::future::Future<Output = bool>>(
    classic: &RefCell<Classic>,
    address: [u8; 6],
    scan_mode: u8,
    compare: impl Fn(u32) -> F,
) -> Result<Paired, String> {
    classic.borrow_mut().pairing = Some(Pairing { address, ..Pairing::default() });
    let result = async {
        connect(classic, address, scan_mode).await?;
        let asked = async {
            let value = until(classic, PAIR_STEP, |c| c.pairing.as_mut().and_then(|p| p.compare.take())).await.ok_or("no number to compare")?;
            let yes = compare(value).await;
            let opcode = if yes { USER_CONFIRMATION_REQUEST_REPLY } else { USER_CONFIRMATION_REQUEST_NEGATIVE_REPLY };
            tell(classic, opcode, &address);
            std::future::pending::<Result<(), String>>().await
        };
        match embassy_futures::select::select(secure(classic, address, PAIR_STEP), asked).await {
            embassy_futures::select::Either::First(result) => result?,
            embassy_futures::select::Either::Second(result) => result?,
        }
        let c = classic.borrow();
        let pairing = c.pairing.as_ref().ok_or("no pairing")?;
        if let Some(status) = pairing.done.filter(|s| *s != 0) {
            return Err(status_text("pairing", status));
        }
        let (key, kind) = pairing.key.ok_or("the device gave no key")?;
        Ok(Paired { key, compared: matches!(kind, 0x05 | 0x08) })
    }
    .await;
    classic.borrow_mut().pairing = None;
    if result.is_err() {
        disconnect(classic, &address);
    }
    result
}

/// A device that answered an inquiry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// As sent: least significant byte first.
    pub address: [u8; 6],
    pub class: u32,
    pub rssi: Option<i8>,
    pub name: Option<String>,
    /// Page scan repetition mode, for connecting.
    pub scan_mode: u8,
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
            .filter_map(|i| {
                let scan_mode = *p.get(1 + n * 6 + i)?;
                Some(Found { address: address_at(1 + i * 6)?, class: class_at(1 + n * 9 + i * 3)?, scan_mode, ..Found::default() })
            })
            .collect(),
        // n addresses, n modes, n reserved, n classes, n clock offsets, n RSSI.
        INQUIRY_RESULT_WITH_RSSI => (0..n)
            .filter_map(|i| {
                let rssi = *p.get(1 + n * 13 + i)? as i8;
                let scan_mode = *p.get(1 + n * 6 + i)?;
                Some(Found { address: address_at(1 + i * 6)?, class: class_at(1 + n * 8 + i * 3)?, rssi: Some(rssi), name: None, scan_mode })
            })
            .collect(),
        // One device: address, mode, reserved, class, clock offset, RSSI, 240 bytes EIR.
        EXTENDED_INQUIRY_RESULT => {
            let Some(address) = address_at(1) else { return Vec::new() };
            let Some(class) = class_at(9) else { return Vec::new() };
            let rssi = p.get(14).map(|&r| r as i8);
            let scan_mode = p.get(7).copied().unwrap_or(1);
            vec![Found { address, class, rssi, name: eir_name(p.get(15..).unwrap_or(&[])), scan_mode }]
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
                entry.scan_mode = device.scan_mode;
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
            entry.scan_mode = device.scan_mode;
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

    /// A Classic whose commands go into a file, and what it wrote.
    fn written() -> (RefCell<Classic>, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("bt-classic-{}-{:?}", std::process::id(), std::thread::current().id()));
        let file = File::create(&path).unwrap();
        (RefCell::new(Classic::new(std::rc::Rc::new(Out::new(file)))), path)
    }

    fn ev(code: u8, params: &[u8]) -> Vec<u8> {
        [&[PACKET_EVENT, code, params.len() as u8][..], params].concat()
    }

    fn commands(path: &std::path::Path) -> Vec<(u16, Vec<u8>)> {
        let bytes = std::fs::read(path).unwrap();
        let mut out = Vec::new();
        let mut rest = &bytes[..];
        while let [PACKET_COMMAND, o0, o1, len, tail @ ..] = rest {
            out.push((u16::from_le_bytes([*o0, *o1]), tail[..*len as usize].to_vec()));
            rest = &tail[*len as usize..];
        }
        out
    }

    #[test]
    fn answers_for_paired_devices_only() {
        let (classic, path) = written();
        let (known, other) = ([1, 2, 3, 4, 5, 6], [9, 9, 9, 9, 9, 9]);
        classic.borrow_mut().keys.insert(known, [0x5a; 16]);
        for address in [known, other] {
            handle(&classic, &ev(LINK_KEY_REQUEST, &address));
            handle(&classic, &ev(IO_CAPABILITY_REQUEST, &address));
            handle(&classic, &ev(CONNECTION_REQUEST, &[&address[..], &[0x18, 0x04, 0x24, 1]].concat()));
            handle(&classic, &ev(USER_CONFIRMATION_REQUEST, &[&address[..], &[1, 2, 3, 0]].concat()));
        }
        let sent = commands(&path);
        assert_eq!(sent[0], (LINK_KEY_REQUEST_REPLY, [&known[..], &[0x5a; 16]].concat()));
        // A paired device that lost its key gets no new one by itself.
        assert_eq!(sent[1], (IO_CAPABILITY_REQUEST_NEGATIVE_REPLY, [&known[..], &[PAIRING_NOT_ALLOWED]].concat()));
        assert_eq!(sent[2], (ACCEPT_CONNECTION_REQUEST, [&known[..], &[1]].concat()));
        assert_eq!(sent[3], (USER_CONFIRMATION_REQUEST_NEGATIVE_REPLY, known.to_vec()));
        assert_eq!(sent[4], (LINK_KEY_REQUEST_NEGATIVE_REPLY, other.to_vec()));
        assert_eq!(sent[6], (REJECT_CONNECTION_REQUEST, [&other[..], &[UNACCEPTABLE_ADDRESS]].concat()));
        // Their answers are taken by serve, not by TrouBLE.
        let answer = ev(COMMAND_COMPLETE, &[1, 0x0b, 0x04, 0]);
        assert_eq!(classic.borrow_mut().take(answer.clone()), (None, true));
        assert!(classic.borrow().serves(&answer));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_pairing_step_by_step() {
        let (classic, path) = written();
        let headphones = [6, 5, 4, 3, 2, 1];
        classic.borrow_mut().pairing = Some(Pairing { address: headphones, ..Pairing::default() });
        handle(&classic, &ev(CONNECTION_COMPLETE, &[&[0, 0x0b, 0][..], &headphones, &[1, 0]].concat()));
        assert_eq!(classic.borrow().links[&headphones].handle, 0x0b);
        handle(&classic, &ev(LINK_KEY_REQUEST, &headphones));
        handle(&classic, &ev(IO_CAPABILITY_REQUEST, &headphones));
        handle(&classic, &ev(IO_CAPABILITY_RESPONSE, &[&headphones[..], &[NO_INPUT_NO_OUTPUT, 0, 2]].concat()));
        handle(&classic, &ev(USER_CONFIRMATION_REQUEST, &[&headphones[..], &[1, 2, 3, 0]].concat()));
        handle(&classic, &ev(SIMPLE_PAIRING_COMPLETE, &[&[0][..], &headphones].concat()));
        handle(&classic, &ev(LINK_KEY_NOTIFICATION, &[&headphones[..], &[0x77; 16], &[7]].concat()));
        handle(&classic, &ev(AUTHENTICATION_COMPLETE, &[0, 0x0b, 0]));
        handle(&classic, &ev(ENCRYPTION_CHANGE, &[0, 0x0b, 0, 1]));
        let sent: Vec<u16> = commands(&path).into_iter().map(|(op, _)| op).collect();
        assert_eq!(sent, [LINK_KEY_REQUEST_NEGATIVE_REPLY, IO_CAPABILITY_REQUEST_REPLY, USER_CONFIRMATION_REQUEST_REPLY]);
        let c = classic.borrow();
        let pairing = c.pairing.as_ref().unwrap();
        assert_eq!((pairing.their_io, pairing.compare, pairing.done, pairing.key), (Some(NO_INPUT_NO_OUTPUT), None, Some(0), Some(([0x77; 16], 7))));
        assert!(c.encrypted(&headphones) && c.links[&headphones].authenticated == Some(0));
        drop(c);
        // A device with a display: the user compares the number.
        classic.borrow_mut().pairing.as_mut().unwrap().their_io = Some(DISPLAY_YES_NO);
        handle(&classic, &ev(USER_CONFIRMATION_REQUEST, &[&headphones[..], &[0x40, 0xe2, 0x01, 0]].concat()));
        assert_eq!(classic.borrow().pairing.as_ref().unwrap().compare, Some(123_456));
        handle(&classic, &ev(DISCONNECTION_COMPLETE, &[0, 0x0b, 0, 0x13]));
        assert!(classic.borrow().links.is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
