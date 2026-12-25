//! L2CAP on classic links (redox-rpi #1497 step 4): the signaling channel,
//! connection-oriented channels in basic mode with their MTU, and ACL
//! fragments split and joined. A channel other than SDP's needs an
//! encrypted link first.
//!
//! The state lives in [`Classic`]; [`crate::classic::serve`] feeds it the
//! ACL data and sends the queued fragments as the chip has buffers free
//! (Number Of Completed Packets). Nothing here prints data or addresses.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::poll_fn;
use std::task::Poll;
use std::time::Duration;

use embassy_time::with_timeout;

use crate::classic::Classic;
use crate::hci::PACKET_ACL;

pub const SIGNALING: u16 = 0x0001;
pub const PSM_SDP: u16 = 0x0001;
const FIRST_CID: u16 = 0x0040;
/// What we take in one frame.
pub const MTU: u16 = 1021;
/// What the other side takes if it says nothing.
const DEFAULT_MTU: u16 = 672;
/// A frame longer than this is dropped while it is joined.
const MAX_FRAME: usize = 4 + 4096;
/// Frames kept for a channel nobody reads.
const MAX_QUEUED: usize = 64;
const ANSWER: Duration = Duration::from_secs(10);
const CLOSE: Duration = Duration::from_secs(2);

const COMMAND_REJECT: u8 = 0x01;
const CONNECTION_REQUEST: u8 = 0x02;
const CONNECTION_RESPONSE: u8 = 0x03;
const CONFIGURE_REQUEST: u8 = 0x04;
const CONFIGURE_RESPONSE: u8 = 0x05;
const DISCONNECTION_REQUEST: u8 = 0x06;
const DISCONNECTION_RESPONSE: u8 = 0x07;
const ECHO_REQUEST: u8 = 0x08;
const ECHO_RESPONSE: u8 = 0x09;
const INFORMATION_REQUEST: u8 = 0x0a;
const INFORMATION_RESPONSE: u8 = 0x0b;

/// Connection results.
const PENDING: u16 = 0x0001;
const PSM_NOT_SUPPORTED: u16 = 0x0002;
const SECURITY_BLOCK: u16 = 0x0003;
/// Command Reject reasons.
const NOT_UNDERSTOOD: u16 = 0x0000;
const INVALID_CID: u16 = 0x0002;
const OPTION_MTU: u8 = 0x01;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Connecting,
    /// Whether our configuration and theirs are agreed.
    Config { ours: bool, theirs: bool },
    Open,
    Closing,
}

#[derive(Debug)]
pub struct Channel {
    pub handle: u16,
    pub psm: u16,
    pub local: u16,
    pub remote: u16,
    pub phase: Phase,
    /// The longest frame the other side takes.
    pub their_mtu: u16,
    pub received: VecDeque<Vec<u8>>,
    /// Why it failed, for whoever waits.
    pub failed: Option<String>,
    /// Opened by the other side: we serve it (SDP).
    pub incoming: bool,
}

#[derive(Debug, Default)]
pub struct L2cap {
    pub channels: BTreeMap<u16, Channel>,
    /// PSMs the other side may open: SDP's (step 5).
    pub listen: BTreeSet<u16>,
    /// Fragments joined so far, by link.
    partial: BTreeMap<u16, Vec<u8>>,
    next_id: u8,
    next_cid: u16,
    /// Echo responses by identifier.
    echoes: BTreeMap<u8, Vec<u8>>,
    /// Requests we sent, by identifier: the channel they are for.
    waiting: BTreeMap<u8, u16>,
    /// ACL packets to send, with their link.
    pub out: VecDeque<(u16, Vec<u8>)>,
}

impl L2cap {
    /// Offers SDP to the other side, and the HID channels a paired game
    /// controller opens when it wakes (#1551; encrypted links only, as for
    /// every PSM but SDP).
    pub fn serving_sdp() -> Self {
        Self { listen: [PSM_SDP, crate::hid::PSM_CONTROL, crate::hid::PSM_INTERRUPT].into(), ..Self::default() }
    }

    fn id(&mut self) -> u8 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }

    fn cid(&mut self) -> u16 {
        loop {
            self.next_cid = self.next_cid.checked_add(1).filter(|c| *c >= FIRST_CID).unwrap_or(FIRST_CID);
            if !self.channels.contains_key(&self.next_cid) {
                return self.next_cid;
            }
        }
    }

    /// Queues a frame on `cid`, split into ACL packets of at most `acl_len`.
    fn queue(&mut self, handle: u16, cid: u16, payload: &[u8], acl_len: usize) {
        let mut frame = Vec::with_capacity(4 + payload.len());
        frame.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        frame.extend_from_slice(&cid.to_le_bytes());
        frame.extend_from_slice(payload);
        for (i, piece) in frame.chunks(acl_len.max(1)).enumerate() {
            // Packet boundary: first automatically flushable, then continuing.
            let flags: u16 = if i == 0 { 0b10 } else { 0b01 };
            let mut packet = vec![PACKET_ACL];
            packet.extend_from_slice(&(handle | flags << 12).to_le_bytes());
            packet.extend_from_slice(&(piece.len() as u16).to_le_bytes());
            packet.extend_from_slice(piece);
            self.out.push_back((handle, packet));
        }
    }

    fn signal(&mut self, handle: u16, code: u8, id: u8, data: &[u8], acl_len: usize) {
        let mut command = vec![code, id];
        command.extend_from_slice(&(data.len() as u16).to_le_bytes());
        command.extend_from_slice(data);
        self.queue(handle, SIGNALING, &command, acl_len);
    }

    fn configure(&mut self, local: u16, acl_len: usize) {
        let Some(channel) = self.channels.get(&local) else { return };
        let (handle, remote) = (channel.handle, channel.remote);
        let id = self.id();
        self.waiting.insert(id, local);
        let mut data = remote.to_le_bytes().to_vec();
        data.extend_from_slice(&[0, 0, OPTION_MTU, 2]);
        data.extend_from_slice(&MTU.to_le_bytes());
        self.signal(handle, CONFIGURE_REQUEST, id, &data, acl_len);
    }

    fn fail(&mut self, local: u16, why: String) {
        if let Some(channel) = self.channels.get_mut(&local) {
            channel.failed = Some(why);
        }
    }

    /// The link went away: its channels and fragments with it.
    pub fn link_lost(&mut self, handle: u16) {
        self.partial.remove(&handle);
        self.out.retain(|(h, _)| *h != handle);
        for channel in self.channels.values_mut().filter(|c| c.handle == handle) {
            channel.failed.get_or_insert_with(|| "the connection ended".into());
        }
        // The ones that somebody waits to open stay, with the reason.
        self.channels.retain(|_, c| c.handle != handle || matches!(c.phase, Phase::Connecting | Phase::Config { .. }));
    }
}

fn u16_at(p: &[u8], at: usize) -> Option<u16> {
    p.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

/// The ACL packet length the chip takes.
fn acl_len(c: &Classic) -> usize {
    c.router.acl_buffers.map_or(27, |(len, _)| len as usize).max(27)
}

/// An ACL packet of a classic link, from the chip.
pub fn acl_in(c: &mut Classic, p: &[u8]) {
    let (Some(head), Some(len)) = (u16_at(p, 1), u16_at(p, 3)) else { return };
    let (handle, flags) = (head & 0x0fff, (head >> 12) & 0b11);
    let Some(data) = p.get(5..5 + len as usize) else { return };
    let partial = &mut c.l2cap.partial;
    if flags == 0b01 {
        match partial.get_mut(&handle) {
            Some(frame) => frame.extend_from_slice(data),
            // A piece without its start.
            None => return,
        }
    } else {
        partial.insert(handle, data.to_vec());
    }
    let frame = &partial[&handle];
    if frame.len() > MAX_FRAME {
        partial.remove(&handle);
        return;
    }
    let Some(want) = u16_at(frame, 0).map(|l| 4 + l as usize) else { return };
    if frame.len() < want {
        return;
    }
    let frame = partial.remove(&handle).unwrap();
    let cid = u16_at(&frame, 2).unwrap();
    let payload = &frame[4..want];
    if cid == SIGNALING {
        let mut rest = payload;
        while let [code, id, l0, l1, tail @ ..] = rest {
            let len = u16::from_le_bytes([*l0, *l1]) as usize;
            let Some(data) = tail.get(..len) else { break };
            signaling(c, handle, *code, *id, data);
            rest = &tail[len..];
        }
    } else if let Some(channel) = c.l2cap.channels.get_mut(&cid).filter(|ch| ch.handle == handle && ch.phase == Phase::Open) {
        // Our SDP server answers at once.
        if channel.incoming && channel.psm == PSM_SDP {
            let (remote, mtu) = (channel.remote, channel.their_mtu.min(MTU));
            let answer = crate::sdp::answer(payload, mtu);
            let acl = acl_len(c);
            c.l2cap.queue(handle, remote, &answer, acl);
            return;
        }
        if channel.received.len() >= MAX_QUEUED {
            channel.received.pop_front();
        }
        channel.received.push_back(payload.to_vec());
    }
}

fn encrypted_handle(c: &Classic, handle: u16) -> bool {
    c.links.values().any(|link| link.handle == handle && link.encryption == Some((0, true)))
}

fn signaling(c: &mut Classic, handle: u16, code: u8, id: u8, data: &[u8]) {
    let acl = acl_len(c);
    let secure = encrypted_handle(c, handle);
    let l = &mut c.l2cap;
    let reject = |l: &mut L2cap, reason: u16, extra: &[u8]| {
        let data = [&reason.to_le_bytes()[..], extra].concat();
        l.signal(handle, COMMAND_REJECT, id, &data, acl);
    };
    match code {
        CONNECTION_REQUEST => {
            let (Some(psm), Some(source)) = (u16_at(data, 0), u16_at(data, 2)) else { return };
            let result = if !l.listen.contains(&psm) {
                PSM_NOT_SUPPORTED
            } else if psm != PSM_SDP && !secure {
                SECURITY_BLOCK
            } else {
                0
            };
            let local = if result == 0 { l.cid() } else { 0 };
            let answer = [local.to_le_bytes(), source.to_le_bytes(), result.to_le_bytes(), [0, 0]].concat();
            l.signal(handle, CONNECTION_RESPONSE, id, &answer, acl);
            if result == 0 {
                let channel = Channel {
                    handle,
                    psm,
                    local,
                    remote: source,
                    phase: Phase::Config { ours: false, theirs: false },
                    their_mtu: DEFAULT_MTU,
                    received: VecDeque::new(),
                    failed: None,
                    incoming: true,
                };
                l.channels.insert(local, channel);
                l.configure(local, acl);
            }
        }
        CONNECTION_RESPONSE => {
            let (Some(remote), Some(local), Some(result)) = (u16_at(data, 0), u16_at(data, 2), u16_at(data, 4)) else { return };
            l.waiting.remove(&id);
            let Some(channel) = l.channels.get_mut(&local).filter(|ch| ch.phase == Phase::Connecting) else { return };
            match result {
                0 => {
                    channel.remote = remote;
                    channel.phase = Phase::Config { ours: false, theirs: false };
                    l.configure(local, acl);
                }
                PENDING => {}
                PSM_NOT_SUPPORTED => l.fail(local, "the device does not offer this channel".into()),
                SECURITY_BLOCK => l.fail(local, "the device wants more security for this channel".into()),
                other => l.fail(local, format!("the device refused the channel (result {other:04x})")),
            }
        }
        CONFIGURE_REQUEST => {
            let Some(local) = u16_at(data, 0) else { return };
            let Some(channel) = l.channels.get_mut(&local).filter(|ch| ch.handle == handle) else {
                return reject(l, INVALID_CID, &[&local.to_le_bytes()[..], &[0, 0]].concat());
            };
            let mut unknown = Vec::new();
            let mut options = data.get(4..).unwrap_or(&[]);
            while let [kind, len, rest @ ..] = options {
                let Some(value) = rest.get(..*len as usize) else { break };
                match (kind & 0x7f, value) {
                    (OPTION_MTU, [m0, m1]) => channel.their_mtu = u16::from_le_bytes([*m0, *m1]),
                    // Flush timeout, quality of service: taken as they are.
                    (0x02 | 0x03, _) => {}
                    // Options that are not hints must be understood.
                    _ if kind & 0x80 == 0 => unknown.extend_from_slice(&options[..2 + value.len()]),
                    _ => {}
                }
                options = &rest[value.len()..];
            }
            let result: u16 = if unknown.is_empty() { 0 } else { 0x0003 };
            let answer = [&channel.remote.to_le_bytes()[..], &[0, 0], &result.to_le_bytes(), &unknown].concat();
            if result == 0 {
                if let Phase::Config { theirs, .. } = &mut channel.phase {
                    *theirs = true;
                }
                open_if_agreed(channel);
            }
            l.signal(handle, CONFIGURE_RESPONSE, id, &answer, acl);
        }
        CONFIGURE_RESPONSE => {
            let (Some(local), Some(result)) = (u16_at(data, 0), u16_at(data, 4)) else { return };
            l.waiting.remove(&id);
            let Some(channel) = l.channels.get_mut(&local) else { return };
            if result != 0 {
                return l.fail(local, format!("the device does not take our configuration (result {result:04x})"));
            }
            if let Phase::Config { ours, .. } = &mut channel.phase {
                *ours = true;
            }
            open_if_agreed(channel);
        }
        DISCONNECTION_REQUEST => {
            let (Some(local), Some(remote)) = (u16_at(data, 0), u16_at(data, 2)) else { return };
            if l.channels.get(&local).is_some_and(|ch| ch.handle == handle && ch.remote == remote) {
                l.channels.remove(&local);
                l.signal(handle, DISCONNECTION_RESPONSE, id, &data[..4], acl);
            } else {
                reject(l, INVALID_CID, &data[..4]);
            }
        }
        DISCONNECTION_RESPONSE => {
            l.waiting.remove(&id);
            if let Some(local) = u16_at(data, 2) {
                l.channels.remove(&local);
            }
        }
        ECHO_REQUEST => l.signal(handle, ECHO_RESPONSE, id, data, acl),
        ECHO_RESPONSE => {
            l.echoes.insert(id, data.to_vec());
        }
        INFORMATION_REQUEST => {
            let Some(kind) = u16_at(data, 0) else { return };
            let answer = match kind {
                // Extended features: fixed channels.
                2 => [&[2, 0, 0, 0][..], &0x80u32.to_le_bytes()].concat(),
                // Fixed channels: signaling only.
                3 => [&[3, 0, 0, 0][..], &2u64.to_le_bytes()].concat(),
                _ => [&kind.to_le_bytes()[..], &[1, 0]].concat(),
            };
            l.signal(handle, INFORMATION_RESPONSE, id, &answer, acl);
        }
        INFORMATION_RESPONSE => {}
        COMMAND_REJECT => {
            if let Some(local) = l.waiting.remove(&id) {
                // A rejected disconnection: the channel is gone over there.
                if l.channels.get(&local).is_some_and(|ch| ch.phase == Phase::Closing) {
                    l.channels.remove(&local);
                } else {
                    l.fail(local, "the device rejected the request".into());
                }
            }
        }
        _ => reject(l, NOT_UNDERSTOOD, &[]),
    }
}

fn open_if_agreed(channel: &mut Channel) {
    if channel.phase == (Phase::Config { ours: true, theirs: true }) {
        channel.phase = Phase::Open;
    }
}

async fn until<T>(classic: &RefCell<Classic>, time: Duration, what: impl Fn(&mut Classic) -> Option<T>) -> Option<T> {
    let wait = poll_fn(|_| match what(&mut classic.borrow_mut()) {
        Some(value) => Poll::Ready(value),
        None => Poll::Pending,
    });
    with_timeout(embassy_time::Duration::from_millis(time.as_millis() as u64), wait).await.ok()
}

/// Why a channel to this PSM may not be opened now.
pub fn refused(c: &Classic, address: &[u8; 6], psm: u16) -> Option<&'static str> {
    if !c.links.contains_key(address) {
        Some("the device is not connected")
    } else if psm != PSM_SDP && !c.encrypted(address) {
        Some("the connection is not encrypted")
    } else {
        None
    }
}

/// Opens a channel to `psm`; returns its local channel id.
pub async fn open(classic: &RefCell<Classic>, address: [u8; 6], psm: u16) -> Result<u16, String> {
    let local = {
        let mut c = classic.borrow_mut();
        if let Some(why) = refused(&c, &address, psm) {
            return Err(why.into());
        }
        let handle = c.links[&address].handle;
        let acl = acl_len(&c);
        let l = &mut c.l2cap;
        let local = l.cid();
        let id = l.id();
        let channel = Channel { handle, psm, local, remote: 0, phase: Phase::Connecting, their_mtu: DEFAULT_MTU, received: VecDeque::new(), failed: None, incoming: false };
        l.channels.insert(local, channel);
        l.waiting.insert(id, local);
        l.signal(handle, CONNECTION_REQUEST, id, &[psm.to_le_bytes(), local.to_le_bytes()].concat(), acl);
        local
    };
    let done = until(classic, ANSWER, |c| match c.l2cap.channels.get(&local) {
        None => Some(Err("the connection ended".to_string())),
        Some(ch) if ch.failed.is_some() => Some(Err(ch.failed.clone().unwrap())),
        Some(ch) if ch.phase == Phase::Open => Some(Ok(())),
        Some(_) => None,
    })
    .await;
    let result = done.unwrap_or_else(|| Err("the device gave no answer in time".into()));
    if result.is_err() {
        // Ended properly if the other side has it, else dropped.
        let connected = classic.borrow().l2cap.channels.get(&local).is_some_and(|ch| ch.remote != 0);
        if connected {
            let _ = close(classic, local).await;
        }
        classic.borrow_mut().l2cap.channels.remove(&local);
    }
    result.map(|()| local)
}

/// Closes a channel; it is gone afterwards in any case.
pub async fn close(classic: &RefCell<Classic>, local: u16) -> Result<(), String> {
    {
        let mut c = classic.borrow_mut();
        let acl = acl_len(&c);
        let l = &mut c.l2cap;
        let Some(channel) = l.channels.get_mut(&local) else { return Ok(()) };
        channel.phase = Phase::Closing;
        let (handle, remote) = (channel.handle, channel.remote);
        if !c.links.values().any(|link| link.handle == handle) {
            c.l2cap.channels.remove(&local);
            return Ok(());
        }
        let l = &mut c.l2cap;
        let id = l.id();
        l.waiting.insert(id, local);
        l.signal(handle, DISCONNECTION_REQUEST, id, &[remote.to_le_bytes(), local.to_le_bytes()].concat(), acl);
    }
    let done = until(classic, CLOSE, |c| (!c.l2cap.channels.contains_key(&local)).then_some(())).await;
    classic.borrow_mut().l2cap.channels.remove(&local);
    done.ok_or_else(|| "the device did not answer the close".into())
}

/// Sends one frame on an open channel.
pub fn send(classic: &RefCell<Classic>, local: u16, data: &[u8]) -> Result<(), String> {
    send_on(&mut classic.borrow_mut(), local, data)
}

/// [`send`], for code that holds the classic state already.
pub fn send_on(c: &mut Classic, local: u16, data: &[u8]) -> Result<(), String> {
    let acl = acl_len(c);
    let channel = c.l2cap.channels.get(&local).filter(|ch| ch.phase == Phase::Open).ok_or("the channel is not open")?;
    if data.len() > channel.their_mtu as usize {
        return Err(format!("{} bytes, but the device takes {} at most", data.len(), channel.their_mtu));
    }
    let (handle, remote) = (channel.handle, channel.remote);
    c.l2cap.queue(handle, remote, data, acl);
    Ok(())
}

/// The next frame that came on the channel.
pub async fn receive(classic: &RefCell<Classic>, local: u16, time: Duration) -> Result<Vec<u8>, String> {
    let got = until(classic, time, |c| match c.l2cap.channels.get_mut(&local) {
        None => Some(Err("the channel is closed".to_string())),
        Some(ch) => ch.received.pop_front().map(Ok),
    });
    got.await.unwrap_or_else(|| Err("nothing came in time".into()))
}

/// The other side's longest frame on the channel.
pub fn their_mtu(classic: &RefCell<Classic>, local: u16) -> u16 {
    classic.borrow().l2cap.channels.get(&local).map_or(DEFAULT_MTU, |ch| ch.their_mtu)
}

/// An echo request on the signaling channel; returns the answer.
pub async fn echo(classic: &RefCell<Classic>, address: [u8; 6], data: &[u8]) -> Result<Vec<u8>, String> {
    let id = {
        let mut c = classic.borrow_mut();
        let handle = c.links.get(&address).ok_or("the device is not connected")?.handle;
        let acl = acl_len(&c);
        let id = c.l2cap.id();
        c.l2cap.signal(handle, ECHO_REQUEST, id, data, acl);
        id
    };
    until(classic, ANSWER, |c| c.l2cap.echoes.remove(&id)).await.ok_or_else(|| "no echo in time".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classic::{Link, Out};
    use std::fs::File;
    use std::rc::Rc;

    fn classic() -> Classic {
        let path = std::env::temp_dir().join(format!("bt-l2cap-{}-{:?}", std::process::id(), std::thread::current().id()));
        let mut c = Classic::new(Rc::new(Out::new(File::create(&path).unwrap())));
        c.router.acl_buffers = Some((27, 8));
        c.links.insert([1; 6], Link { handle: 0x0b, authenticated: Some(0), encryption: Some((0, true)) });
        c
    }

    /// ACL packets as the chip would bring them: in pieces of `size`.
    fn from_chip(cid: u16, payload: &[u8], size: usize) -> Vec<Vec<u8>> {
        let mut l = L2cap::default();
        l.queue(0x0b, cid, payload, size);
        l.out.into_iter().map(|(_, p)| p).collect()
    }

    fn signals(l: &mut L2cap) -> Vec<(u8, u8, Vec<u8>)> {
        let mut c = classic();
        let packets: Vec<Vec<u8>> = l.out.drain(..).map(|(_, p)| p).collect();
        let mut out = Vec::new();
        for p in packets {
            let (handle, len) = (u16_at(&p, 1).unwrap() & 0xfff, u16_at(&p, 3).unwrap() as usize);
            let partial = c.l2cap.partial.entry(handle).or_default();
            partial.extend_from_slice(&p[5..5 + len]);
            if partial.len() >= 4 && partial.len() == 4 + u16_at(partial, 0).unwrap() as usize {
                let frame = c.l2cap.partial.remove(&handle).unwrap();
                assert_eq!(u16_at(&frame, 2), Some(SIGNALING));
                out.push((frame[4], frame[5], frame[8..].to_vec()));
            }
        }
        out
    }

    #[test]
    fn split_and_joined() {
        let mut c = classic();
        let payload: Vec<u8> = (0..300u16).map(|i| i as u8).collect();
        c.l2cap.channels.insert(0x40, Channel { handle: 0x0b, psm: 0x19, local: 0x40, remote: 0x55, phase: Phase::Open, their_mtu: 672, received: VecDeque::new(), failed: None, incoming: false });
        let packets = from_chip(0x40, &payload, 27);
        assert_eq!(packets.len(), (304usize).div_ceil(27));
        assert_eq!(u16_at(&packets[0], 1).unwrap() >> 12, 0b10);
        assert_eq!(u16_at(&packets[1], 1).unwrap() >> 12, 0b01);
        // A lone continuation is dropped; the frame comes whole.
        acl_in(&mut c, &packets[1]);
        packets.iter().for_each(|p| acl_in(&mut c, p));
        assert_eq!(c.l2cap.channels[&0x40].received, [payload]);
        assert!(c.l2cap.partial.is_empty());
    }

    #[test]
    fn a_channel_opens_and_closes() {
        let mut c = classic();
        c.l2cap.channels.insert(0x40, Channel { handle: 0x0b, psm: 0x19, local: 0x40, remote: 0, phase: Phase::Connecting, their_mtu: DEFAULT_MTU, received: VecDeque::new(), failed: None, incoming: false });
        // They take it, ask for their MTU and take ours.
        signaling(&mut c, 0x0b, CONNECTION_RESPONSE, 1, &[0x55, 0, 0x40, 0, 0, 0, 0, 0]);
        signaling(&mut c, 0x0b, CONFIGURE_REQUEST, 7, &[0x40, 0, 0, 0, OPTION_MTU, 2, 0x00, 0x04]);
        assert_eq!(c.l2cap.channels[&0x40].phase, Phase::Config { ours: false, theirs: true });
        signaling(&mut c, 0x0b, CONFIGURE_RESPONSE, 2, &[0x40, 0, 0, 0, 0, 0]);
        let ch = &c.l2cap.channels[&0x40];
        assert_eq!((ch.phase, ch.remote, ch.their_mtu), (Phase::Open, 0x55, 1024));
        let sent = signals(&mut c.l2cap);
        assert_eq!(sent[0].0, CONFIGURE_REQUEST);
        assert_eq!(sent[0].2, [0x55, 0, 0, 0, OPTION_MTU, 2, MTU as u8, (MTU >> 8) as u8]);
        assert_eq!((sent[1].0, sent[1].1, &sent[1].2[..]), (CONFIGURE_RESPONSE, 7, &[0x55, 0, 0, 0, 0, 0][..]));
        // They close it.
        signaling(&mut c, 0x0b, DISCONNECTION_REQUEST, 9, &[0x40, 0, 0x55, 0]);
        assert!(c.l2cap.channels.is_empty());
        assert_eq!(signals(&mut c.l2cap)[0], (DISCONNECTION_RESPONSE, 9, vec![0x40, 0, 0x55, 0]));
    }

    #[test]
    fn what_they_ask_for() {
        let mut c = classic();
        // Only SDP is offered; unknown commands are rejected.
        signaling(&mut c, 0x0b, CONNECTION_REQUEST, 3, &[0x19, 0, 0x61, 0]);
        signaling(&mut c, 0x0b, ECHO_REQUEST, 4, b"hi");
        signaling(&mut c, 0x0b, INFORMATION_REQUEST, 5, &[2, 0]);
        signaling(&mut c, 0x0b, 0x7f, 6, &[]);
        signaling(&mut c, 0x0b, CONFIGURE_REQUEST, 8, &[0x99, 0, 0, 0]);
        let sent = signals(&mut c.l2cap);
        assert_eq!(sent[0], (CONNECTION_RESPONSE, 3, vec![0, 0, 0x61, 0, 2, 0, 0, 0]));
        assert_eq!(sent[1], (ECHO_RESPONSE, 4, b"hi".to_vec()));
        assert_eq!(sent[2], (INFORMATION_RESPONSE, 5, vec![2, 0, 0, 0, 0x80, 0, 0, 0]));
        assert_eq!(sent[3], (COMMAND_REJECT, 6, vec![0, 0]));
        assert_eq!(sent[4], (COMMAND_REJECT, 8, vec![2, 0, 0x99, 0, 0, 0]));
        // A listened PSM needs encryption, except SDP.
        c.l2cap.listen.extend([0x19, PSM_SDP]);
        c.links.get_mut(&[1; 6]).unwrap().encryption = None;
        signaling(&mut c, 0x0b, CONNECTION_REQUEST, 10, &[0x19, 0, 0x62, 0]);
        signaling(&mut c, 0x0b, CONNECTION_REQUEST, 11, &[0x01, 0, 0x63, 0]);
        let sent = signals(&mut c.l2cap);
        assert_eq!(&sent[0].2[4..6], &SECURITY_BLOCK.to_le_bytes());
        assert_eq!((sent[1].0, &sent[1].2[2..6]), (CONNECTION_RESPONSE, &[0x63, 0, 0, 0][..]));
        assert_eq!(sent[2].0, CONFIGURE_REQUEST);
        assert_eq!(refused(&c, &[1; 6], 0x19), Some("the connection is not encrypted"));
        assert_eq!(refused(&c, &[1; 6], PSM_SDP), None);
        assert_eq!(refused(&c, &[2; 6], PSM_SDP), Some("the device is not connected"));
    }

    #[test]
    fn a_lost_link_takes_its_channels() {
        let mut c = classic();
        c.l2cap.channels.insert(0x40, Channel { handle: 0x0b, psm: 0x19, local: 0x40, remote: 0x55, phase: Phase::Open, their_mtu: 672, received: VecDeque::new(), failed: None, incoming: false });
        c.l2cap.channels.insert(0x41, Channel { handle: 0x0b, psm: 0x19, local: 0x41, remote: 0, phase: Phase::Connecting, their_mtu: 672, received: VecDeque::new(), failed: None, incoming: false });
        c.l2cap.queue(0x0b, 0x55, b"x", 27);
        c.l2cap.link_lost(0x0b);
        assert!(c.l2cap.out.is_empty());
        // The one somebody waits for stays, with the reason, until it is taken.
        assert_eq!(c.l2cap.channels.len(), 1);
        assert_eq!(c.l2cap.channels[&0x41].failed.as_deref(), Some("the connection ended"));
    }
}
