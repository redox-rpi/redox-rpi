//! SDP, the service discovery protocol (redox-rpi #1497 step 5): a small
//! server with our A2DP Source record, and a client that reads a device's
//! records for `bt info <number>`.
//!
//! SDP runs on L2CAP PSM 0x0001, needs no encryption, and is big-endian.
//! The server answers inside [`crate::l2cap::acl_in`], frame by frame.

use std::cell::RefCell;
use std::time::Duration;

use crate::classic::Classic;
use crate::l2cap::{self, PSM_SDP};

const ERROR_RESPONSE: u8 = 0x01;
const SERVICE_SEARCH_REQUEST: u8 = 0x02;
const SERVICE_SEARCH_RESPONSE: u8 = 0x03;
const SERVICE_ATTRIBUTE_REQUEST: u8 = 0x04;
const SERVICE_ATTRIBUTE_RESPONSE: u8 = 0x05;
const SEARCH_ATTRIBUTE_REQUEST: u8 = 0x06;
const SEARCH_ATTRIBUTE_RESPONSE: u8 = 0x07;

const INVALID_HANDLE: u16 = 0x0002;
const INVALID_SYNTAX: u16 = 0x0003;
const INVALID_CONTINUATION: u16 = 0x0005;

/// Attribute IDs.
pub const RECORD_HANDLE: u16 = 0x0000;
pub const CLASS_IDS: u16 = 0x0001;
pub const PROTOCOLS: u16 = 0x0004;
pub const BROWSE_GROUPS: u16 = 0x0005;
pub const LANGUAGES: u16 = 0x0006;
pub const PROFILES: u16 = 0x0009;
pub const SERVICE_NAME: u16 = 0x0100;
pub const SUPPORTED_FEATURES: u16 = 0x0311;

/// UUIDs (16-bit forms).
const L2CAP: u16 = 0x0100;
const AVDTP: u16 = 0x0019;
const RFCOMM: u16 = 0x0003;
const AUDIO_SOURCE: u16 = 0x110a;
const ADVANCED_AUDIO: u16 = 0x110d;
const PUBLIC_BROWSE_ROOT: u16 = 0x1002;
/// Our record's handle.
pub const OUR_HANDLE: u32 = 0x0001_0000;

/// The Bluetooth base UUID, 00000000-0000-1000-8000-00805F9B34FB.
const BASE: u128 = 0x0000_0000_0000_1000_8000_0080_5f9b_34fb;
/// Nesting deeper than this is refused.
const MAX_DEPTH: usize = 8;

pub fn uuid16(short: u16) -> u128 {
    BASE | (short as u128) << 96
}

fn short(uuid: u128) -> Option<u16> {
    (uuid & !(0xffff_u128 << 96) == BASE).then_some((uuid >> 96) as u16)
}

/// A data element.
#[derive(Clone, Debug, PartialEq)]
pub enum Element {
    Nil,
    /// The value and its size in bytes (1, 2, 4, 8 or 16; 16 is kept as 8).
    Uint(u64, u8),
    Int(i64, u8),
    Uuid(u128),
    Text(Vec<u8>),
    Bool(bool),
    Seq(Vec<Element>),
    Alt(Vec<Element>),
    Url(Vec<u8>),
}

use Element::*;

fn u16_be(v: u16) -> Element {
    Uint(v.into(), 2)
}

fn header(kind: u8, len: usize, out: &mut Vec<u8>) {
    if len <= 0xff {
        out.extend_from_slice(&[kind << 3 | 5, len as u8]);
    } else if len <= 0xffff {
        out.push(kind << 3 | 6);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(kind << 3 | 7);
        out.extend_from_slice(&(len as u32).to_be_bytes());
    }
}

fn number(kind: u8, raw: u64, size: u8, out: &mut Vec<u8>) {
    let size = [1, 2, 4, 8].into_iter().find(|s| *s >= size).unwrap_or(8);
    out.push(kind << 3 | size_index(size));
    out.extend_from_slice(&raw.to_be_bytes()[8 - size as usize..]);
}

fn size_index(bytes: u8) -> u8 {
    match bytes {
        1 => 0,
        2 => 1,
        4 => 2,
        _ => 3,
    }
}

impl Element {
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Nil => out.push(0),
            Uint(v, size) => number(1, *v, *size, out),
            Int(i, size) => number(2, *i as u64, *size, out),
            Uuid(uuid) => match short(*uuid) {
                Some(s) => {
                    out.push(3 << 3 | 1);
                    out.extend_from_slice(&s.to_be_bytes());
                }
                None => {
                    out.push(3 << 3 | 4);
                    out.extend_from_slice(&uuid.to_be_bytes());
                }
            },
            Text(t) => {
                header(4, t.len(), out);
                out.extend_from_slice(t);
            }
            Bool(b) => out.extend_from_slice(&[5 << 3, u8::from(*b)]),
            Seq(items) | Alt(items) => {
                let mut inner = Vec::new();
                items.iter().for_each(|item| item.encode(&mut inner));
                header(if matches!(self, Seq(_)) { 6 } else { 7 }, inner.len(), out);
                out.extend_from_slice(&inner);
            }
            Url(u) => {
                header(8, u.len(), out);
                out.extend_from_slice(u);
            }
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }

    /// One element from the start of `data`, and its length.
    pub fn decode(data: &[u8]) -> Option<(Element, usize)> {
        decode(data, 0)
    }

    fn items(&self) -> &[Element] {
        match self {
            Seq(items) | Alt(items) => items,
            _ => &[],
        }
    }

    fn uint(&self) -> Option<u64> {
        match self {
            Uint(v, _) => Some(*v),
            _ => None,
        }
    }

    fn uuid(&self) -> Option<u128> {
        match self {
            Uuid(u) => Some(*u),
            _ => None,
        }
    }

    /// Every UUID in it, at any depth.
    fn uuids(&self, out: &mut Vec<u128>) {
        match self {
            Uuid(u) => out.push(*u),
            Seq(items) | Alt(items) => items.iter().for_each(|item| item.uuids(out)),
            _ => {}
        }
    }
}

fn decode(data: &[u8], depth: usize) -> Option<(Element, usize)> {
    let (&d, rest) = data.split_first()?;
    let (kind, index) = (d >> 3, d & 7);
    let (len, at): (usize, usize) = match index {
        0..=4 if kind == 0 => (0, 1),
        0..=4 => (1usize << index, 1),
        5 => (*rest.first()? as usize, 2),
        6 => (u16::from_be_bytes(rest.get(..2)?.try_into().ok()?) as usize, 3),
        _ => (u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize, 5),
    };
    let body = data.get(at..at.checked_add(len)?)?;
    let number = |b: &[u8]| b.iter().fold(0u128, |v, x| v << 8 | *x as u128);
    let element = match kind {
        0 => Nil,
        // A 16-byte number keeps its low 8 bytes.
        1 => Uint(number(&body[body.len().saturating_sub(8)..]) as u64, len as u8),
        2 => {
            let v = number(&body[body.len().saturating_sub(8)..]) as u64;
            let shift = 64 - 8 * len.min(8) as u32;
            Int(((v << shift) as i64) >> shift, len as u8)
        }
        3 => match len {
            2 | 4 => Uuid(BASE | number(body) << 96),
            16 => Uuid(number(body)),
            _ => return None,
        },
        4 => Text(body.to_vec()),
        5 => Bool(*body.first()? != 0),
        6 | 7 if depth < MAX_DEPTH => {
            let mut items = Vec::new();
            let mut rest = body;
            while !rest.is_empty() {
                let (item, used) = decode(rest, depth + 1)?;
                items.push(item);
                rest = &rest[used..];
            }
            if kind == 6 { Seq(items) } else { Alt(items) }
        }
        8 => Url(body.to_vec()),
        _ => return None,
    };
    Some((element, at + len))
}

/// A record: attributes by ID, in order.
pub type Record = Vec<(u16, Element)>;

/// Our A2DP Source record (A2DP 1.4, AVDTP 1.3, a player).
pub fn our_record() -> Record {
    vec![
        (RECORD_HANDLE, Uint(OUR_HANDLE.into(), 4)),
        (CLASS_IDS, Seq(vec![Uuid(uuid16(AUDIO_SOURCE))])),
        (PROTOCOLS, Seq(vec![Seq(vec![Uuid(uuid16(L2CAP)), u16_be(AVDTP)]), Seq(vec![Uuid(uuid16(AVDTP)), u16_be(0x0103)])])),
        (BROWSE_GROUPS, Seq(vec![Uuid(uuid16(PUBLIC_BROWSE_ROOT))])),
        // English, UTF-8, names from 0x0100.
        (LANGUAGES, Seq(vec![u16_be(0x656e), u16_be(0x006a), u16_be(0x0100)])),
        (PROFILES, Seq(vec![Seq(vec![Uuid(uuid16(ADVANCED_AUDIO)), u16_be(0x0104)])])),
        (SERVICE_NAME, Text(b"Audio Source".to_vec())),
        (SUPPORTED_FEATURES, u16_be(0x0001)),
    ]
}

fn records() -> Vec<Record> {
    vec![our_record()]
}

fn handle_of(record: &Record) -> u32 {
    record.iter().find(|(id, _)| *id == RECORD_HANDLE).and_then(|(_, e)| e.uint()).unwrap_or(0) as u32
}

/// Whether every UUID of the pattern is somewhere in the record.
fn matches(record: &Record, pattern: &[u128]) -> bool {
    let mut all = Vec::new();
    record.iter().for_each(|(_, e)| e.uuids(&mut all));
    pattern.iter().all(|u| all.contains(u))
}

/// The attributes the ID list asks for (IDs and ranges).
fn selected(record: &Record, ids: &[Element]) -> Element {
    let wanted = |id: u16| {
        ids.iter().any(|e| match e {
            Uint(v, 2) => *v as u16 == id,
            Uint(v, 4) => ((*v >> 16) as u16..=*v as u16).contains(&id),
            _ => false,
        })
    };
    Seq(record.iter().filter(|(id, _)| wanted(*id)).flat_map(|(id, e)| [u16_be(*id), e.clone()]).collect())
}

fn pdu(id: u8, transaction: u16, params: &[u8]) -> Vec<u8> {
    let mut out = vec![id];
    out.extend_from_slice(&transaction.to_be_bytes());
    out.extend_from_slice(&(params.len() as u16).to_be_bytes());
    out.extend_from_slice(params);
    out
}

fn error(transaction: u16, code: u16) -> Vec<u8> {
    pdu(ERROR_RESPONSE, transaction, &code.to_be_bytes())
}

/// A piece of `all` from the continuation offset, with the next offset.
fn piece(all: &[u8], continuation: &[u8], max: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    let offset = match continuation {
        [] => 0,
        [a, b] => u16::from_be_bytes([*a, *b]) as usize,
        _ => return None,
    };
    if offset > all.len() || (offset == all.len() && offset != 0) {
        return None;
    }
    let end = (offset + max.max(1)).min(all.len());
    let next = if end < all.len() { [&[2][..], &(end as u16).to_be_bytes()].concat() } else { vec![0] };
    Some((all[offset..end].to_vec(), next))
}

/// The answer to one request PDU; `mtu` is what the other side takes.
pub fn answer(request: &[u8], mtu: u16) -> Vec<u8> {
    if request.len() < 5 {
        return error(0, INVALID_SYNTAX);
    }
    let (id, transaction, params) = (request[0], u16::from_be_bytes([request[1], request[2]]), &request[5..]);
    if u16::from_be_bytes([request[3], request[4]]) as usize != params.len() {
        return error(transaction, INVALID_SYNTAX);
    }
    let all = records();
    let element = |at: usize| Element::decode(params.get(at..)?);
    let uuids = |e: &Element| e.items().iter().map(Element::uuid).collect::<Option<Vec<u128>>>().filter(|p| (1..=12).contains(&p.len()));
    // Header 5, byte count 2, continuation 3.
    let room = (mtu as usize).saturating_sub(10);
    let result = (|| {
        match id {
            SERVICE_SEARCH_REQUEST => {
                let (pattern, at) = element(0)?;
                let pattern = uuids(&pattern)?;
                let max = u16::from_be_bytes(params.get(at..at + 2)?.try_into().ok()?);
                let handles: Vec<u32> = all.iter().filter(|r| matches(r, &pattern)).map(handle_of).take(max as usize).collect();
                let mut out = Vec::new();
                out.extend_from_slice(&(handles.len() as u16).to_be_bytes());
                out.extend_from_slice(&(handles.len() as u16).to_be_bytes());
                handles.iter().for_each(|h| out.extend_from_slice(&h.to_be_bytes()));
                out.push(0);
                Some(pdu(SERVICE_SEARCH_RESPONSE, transaction, &out))
            }
            SERVICE_ATTRIBUTE_REQUEST | SEARCH_ATTRIBUTE_REQUEST => {
                let (bytes, max, at) = if id == SERVICE_ATTRIBUTE_REQUEST {
                    let handle = u32::from_be_bytes(params.get(..4)?.try_into().ok()?);
                    let Some(record) = all.iter().find(|r| handle_of(r) == handle) else { return Some(error(transaction, INVALID_HANDLE)) };
                    let max = u16::from_be_bytes(params.get(4..6)?.try_into().ok()?);
                    let (ids, used) = element(6)?;
                    (selected(record, ids.items()).bytes(), max, 6 + used)
                } else {
                    let (pattern, used) = element(0)?;
                    let pattern = uuids(&pattern)?;
                    let max = u16::from_be_bytes(params.get(used..used + 2)?.try_into().ok()?);
                    let (ids, used2) = element(used + 2)?;
                    let found = all.iter().filter(|r| matches(r, &pattern)).map(|r| selected(r, ids.items())).collect();
                    (Seq(found).bytes(), max, used + 2 + used2)
                };
                let continuation = params.get(at + 1..at + 1 + *params.get(at)? as usize)?;
                let Some((part, next)) = piece(&bytes, continuation, (max as usize).min(room)) else {
                    return Some(error(transaction, INVALID_CONTINUATION));
                };
                let mut out = (part.len() as u16).to_be_bytes().to_vec();
                out.extend_from_slice(&part);
                out.extend_from_slice(&next);
                let response = if id == SERVICE_ATTRIBUTE_REQUEST { SERVICE_ATTRIBUTE_RESPONSE } else { SEARCH_ATTRIBUTE_RESPONSE };
                Some(pdu(response, transaction, &out))
            }
            _ => None,
        }
    })();
    result.unwrap_or_else(|| error(transaction, INVALID_SYNTAX))
}

/// Reads all records of a connected device.
pub async fn read(classic: &RefCell<Classic>, address: [u8; 6]) -> Result<Vec<Record>, String> {
    let local = l2cap::open(classic, address, PSM_SDP).await?;
    let result = async {
        // Every record has L2CAP in its protocols; all attributes.
        let pattern = Seq(vec![Uuid(uuid16(L2CAP))]).bytes();
        let ids = Seq(vec![Uint(0x0000_ffff, 4)]).bytes();
        let max = (l2cap::MTU - 10).to_be_bytes();
        let mut continuation = vec![0];
        let mut bytes = Vec::new();
        for transaction in 1..=64u16 {
            let params = [&pattern[..], &max, &ids, &continuation].concat();
            l2cap::send(classic, local, &pdu(SEARCH_ATTRIBUTE_REQUEST, transaction, &params))?;
            let reply = l2cap::receive(classic, local, Duration::from_secs(5)).await?;
            match reply.as_slice() {
                [SEARCH_ATTRIBUTE_RESPONSE, t0, t1, _, _, c0, c1, rest @ ..] if u16::from_be_bytes([*t0, *t1]) == transaction => {
                    let count = u16::from_be_bytes([*c0, *c1]) as usize;
                    let part = rest.get(..count).ok_or("a short SDP answer")?;
                    bytes.extend_from_slice(part);
                    let state = &rest[count..];
                    let len = *state.first().ok_or("an SDP answer without continuation")? as usize;
                    continuation = state.get(..1 + len).ok_or("a short SDP continuation")?.to_vec();
                    if len == 0 {
                        let (all, _) = Element::decode(&bytes).ok_or("the SDP records cannot be read")?;
                        return Ok(all.items().iter().map(|r| record_of(r.items())).collect());
                    }
                }
                [ERROR_RESPONSE, _, _, _, _, e0, e1, ..] => return Err(format!("the device refused the SDP request ({:04x})", u16::from_be_bytes([*e0, *e1]))),
                _ => return Err("an SDP answer of another kind".into()),
            }
        }
        Err("too many SDP answers".to_string())
    }
    .await;
    let _ = l2cap::close(classic, local).await;
    result
}

fn record_of(items: &[Element]) -> Record {
    items.chunks_exact(2).filter_map(|pair| Some((pair[0].uint()? as u16, pair[1].clone()))).collect()
}

/// A service class or profile, for the user.
fn class_name(uuid: u128) -> String {
    let name = match short(uuid) {
        Some(0x1101) => "Serial Port",
        Some(0x1108) => "Headset",
        Some(0x110a) => "Audio Source",
        Some(0x110b) => "Audio Sink",
        Some(0x110c) => "AV Remote Control Target",
        Some(0x110d) => "A2DP",
        Some(0x110e) => "AV Remote Control",
        Some(0x110f) => "AV Remote Control Controller",
        Some(0x1112) => "Headset Audio Gateway",
        Some(0x111e) => "Handsfree",
        Some(0x111f) => "Handsfree Audio Gateway",
        Some(0x1124) => "HID",
        Some(0x1131) => "Headset (HS)",
        Some(0x1200) => "PnP Information",
        Some(0x1203) => "Generic Audio",
        Some(s) => return format!("0x{s:04x}"),
        None => return "a 128-bit UUID".into(),
    };
    match short(uuid) {
        Some(s) => format!("{name} (0x{s:04x})"),
        None => name.into(),
    }
}

/// One line for a record: classes, profiles, protocols, features. Texts
/// that the device chose (names) are left out.
pub fn describe(record: &Record) -> String {
    let get = |id: u16| record.iter().find(|(i, _)| *i == id).map(|(_, e)| e);
    let mut parts = Vec::new();
    if let Some(classes) = get(CLASS_IDS) {
        parts.push(classes.items().iter().filter_map(Element::uuid).map(class_name).collect::<Vec<_>>().join(", "));
    }
    if let Some(profiles) = get(PROFILES) {
        let list: Vec<String> = profiles
            .items()
            .iter()
            .filter_map(|p| {
                let (uuid, version) = (p.items().first()?.uuid()?, p.items().get(1)?.uint()?);
                Some(format!("{} {}.{}", class_name(uuid), version >> 8, version & 0xff))
            })
            .collect();
        parts.push(format!("profile {}", list.join(", ")));
    }
    if let Some(protocols) = get(PROTOCOLS) {
        let list: Vec<String> = protocols
            .items()
            .iter()
            .filter_map(|p| {
                let items = p.items();
                let uuid = items.first()?.uuid()?;
                let value = items.get(1).and_then(Element::uint);
                Some(match (short(uuid), value) {
                    (Some(L2CAP), Some(psm)) => format!("L2CAP psm 0x{psm:04x}"),
                    (Some(L2CAP), None) => "L2CAP".into(),
                    (Some(AVDTP), Some(v)) => format!("AVDTP {}.{}", v >> 8, v & 0xff),
                    (Some(RFCOMM), Some(channel)) => format!("RFCOMM channel {channel}"),
                    (Some(s), _) => format!("0x{s:04x}"),
                    (None, _) => "a 128-bit protocol".into(),
                })
            })
            .collect();
        parts.push(list.join(", "));
    }
    if let Some(features) = get(SUPPORTED_FEATURES).and_then(Element::uint) {
        parts.push(format!("features 0x{features:04x}"));
    }
    if parts.is_empty() {
        parts.push("no service class".into());
    }
    parts.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_go_both_ways() {
        let record = Seq(our_record().into_iter().flat_map(|(id, e)| [u16_be(id), e]).collect());
        let bytes = record.bytes();
        assert_eq!(Element::decode(&bytes), Some((record, bytes.len())));
        // A UUID in 16 bits; a 128-bit one stays whole.
        assert_eq!(Uuid(uuid16(0x110a)).bytes(), [0x19, 0x11, 0x0a]);
        let long = 0x1234_5678_0000_0000_0000_0000_0000_0001u128;
        assert_eq!(Element::decode(&Uuid(long).bytes()).unwrap().0, Uuid(long));
        assert_eq!(Element::decode(&[0x0a, 0, 0, 1, 0]).unwrap().0, Uint(256, 4));
        assert_eq!(Element::decode(&[0x10, 0xff]).unwrap().0, Int(-1, 1));
        // Too short, too deep.
        assert_eq!(Element::decode(&[0x35, 3, 0x09, 0]), None);
        assert_eq!(Element::decode(&[0x35, 2, 0x35, 0, 0]).map(|(_, n)| n), Some(4));
        let mut deep = vec![0x35, 0];
        for _ in 0..12 {
            deep = [&[0x35, deep.len() as u8][..], &deep].concat();
        }
        assert_eq!(Element::decode(&deep), None);
    }

    fn ask(id: u8, params: &[u8], mtu: u16) -> Vec<u8> {
        answer(&pdu(id, 7, params), mtu)
    }

    #[test]
    fn the_server_finds_our_record() {
        let pattern = Seq(vec![Uuid(uuid16(AUDIO_SOURCE))]).bytes();
        let all = Seq(vec![Uint(0x0000_ffff, 4)]).bytes();
        // Search: one handle.
        let reply = ask(SERVICE_SEARCH_REQUEST, &[&pattern[..], &[0, 10], &[0]].concat(), 672);
        assert_eq!(reply, [&[SERVICE_SEARCH_RESPONSE, 0, 7, 0, 9, 0, 1, 0, 1][..], &OUR_HANDLE.to_be_bytes(), &[0]].concat());
        // Search and attributes, in pieces of 16 bytes, joined again.
        let mut bytes = Vec::new();
        let mut continuation = vec![0];
        loop {
            let reply = ask(SEARCH_ATTRIBUTE_REQUEST, &[&pattern[..], &[0, 16], &all, &continuation].concat(), 672);
            assert_eq!(reply[0], SEARCH_ATTRIBUTE_RESPONSE);
            let count = u16::from_be_bytes([reply[5], reply[6]]) as usize;
            assert!(count <= 16);
            bytes.extend_from_slice(&reply[7..7 + count]);
            continuation = reply[7 + count..].to_vec();
            if continuation == [0] {
                break;
            }
        }
        let (lists, _) = Element::decode(&bytes).unwrap();
        let record = record_of(lists.items()[0].items());
        assert_eq!(record, our_record());
        assert_eq!(describe(&record), "Audio Source (0x110a); profile A2DP (0x110d) 1.4; L2CAP psm 0x0019, AVDTP 1.3; features 0x0001");
        // One attribute by handle; an ID range.
        let ids = Seq(vec![u16_be(PROFILES)]).bytes();
        let reply = ask(SERVICE_ATTRIBUTE_REQUEST, &[&OUR_HANDLE.to_be_bytes()[..], &[0xff, 0xff], &ids, &[0]].concat(), 672);
        let expected = Seq(vec![u16_be(PROFILES), our_record()[5].1.clone()]).bytes();
        assert_eq!(&reply[7..7 + expected.len()], &expected[..]);
        // Nothing for another class; errors for nonsense.
        let other = Seq(vec![Uuid(uuid16(0x1124))]).bytes();
        assert_eq!(ask(SERVICE_SEARCH_REQUEST, &[&other[..], &[0, 10], &[0]].concat(), 672)[5..9], [0, 0, 0, 0]);
        assert_eq!(ask(SERVICE_ATTRIBUTE_REQUEST, &[&[0, 0, 0, 9][..], &[0, 99], &ids, &[0]].concat(), 672)[..1], [ERROR_RESPONSE]);
        assert_eq!(ask(SEARCH_ATTRIBUTE_REQUEST, &[&pattern[..], &[0, 16], &all, &[2, 0x7f, 0]].concat(), 672)[5..7], INVALID_CONTINUATION.to_be_bytes());
        assert_eq!(answer(&[0x06, 0, 1, 0, 9, 0x35], 672)[5..7], INVALID_SYNTAX.to_be_bytes());
        assert_eq!(ask(0x42, &[], 672)[0], ERROR_RESPONSE);
    }
}
