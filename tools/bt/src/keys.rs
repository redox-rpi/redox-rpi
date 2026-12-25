//! Keys and mouse movement out of the reports of a device (redox-rpi #54).
//!
//! A Bluetooth LE keyboard sends reports as its report map describes them;
//! the fixed boot format is optional there, so it is not used. [`KeyMap`]
//! finds the key fields of a report map, [`Keyboard`] turns reports into
//! keys that go down and up, and repeats a held key. [`Mouse`] does the same
//! for movement, wheel and buttons. The map comes from a
//! device nearby: whatever it says, the work and the memory stay small.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// The usage page of keys, as in USB's HID usage tables.
const PAGE_KEYS: u32 = 0x07;
/// The usages of a mouse; its buttons are on a page of their own, from 1 on.
const X: u32 = 0x0001_0030;
const Y: u32 = 0x0001_0031;
const WHEEL: u32 = 0x0001_0038;
const PAGE_BUTTONS: u32 = 0x09;
/// The shift, control, alt and super keys.
const MODIFIERS: std::ops::RangeInclusive<u8> = 0xe0..=0xe7;
/// A report over Bluetooth LE has at most 512 bytes.
const MAX_BITS: usize = 512 * 8;
const MAX_DEPTH: usize = 8;

/// Key repeat as for USB keyboards (dwc2d).
pub const REPEAT_DELAY: Duration = Duration::from_millis(500);
pub const REPEAT_INTERVAL: Duration = Duration::from_millis(33);

/// A key has its own bit, or a slot holds the number of a pressed key.
#[derive(Debug)]
enum Field {
    Bit { report: u8, at: usize, key: u8 },
    Slot { report: u8, at: usize, size: usize, min: i64, keys: Vec<u32> },
    /// How far a mouse or its wheel was moved.
    Moved { report: u8, at: usize, size: usize, usage: u32 },
    /// The left, right or middle button of a mouse (0 to 2).
    Button { report: u8, at: usize, number: usize },
}

/// Where the keys are in the reports of a device.
#[derive(Debug, Default)]
pub struct KeyMap {
    fields: Vec<Field>,
}

#[derive(Clone, Copy, Default)]
struct Globals {
    page: u32,
    min: i64,
    size: usize,
    count: usize,
    report: u8,
}

/// The number of a key, if the usage is one.
fn key(usage: u32) -> Option<u8> {
    (usage >> 16 == PAGE_KEYS).then_some(usage & 0xffff).and_then(|key| u8::try_from(key).ok()).filter(|key| *key != 0)
}

fn bits(data: &[u8], at: usize, size: usize) -> Option<i64> {
    if at + size > data.len() * 8 {
        return None;
    }
    Some((0..size).fold(0, |value, bit| value | i64::from(data[(at + bit) / 8] >> ((at + bit) % 8) & 1) << bit))
}

impl KeyMap {
    /// Nothing for a map that is cut off or has reports that are too long.
    pub fn parse(map: &[u8]) -> Option<Self> {
        let (mut g, mut stack) = (Globals::default(), Vec::new());
        let (mut usages, mut range) = (Vec::<u32>::new(), (None, None));
        let mut used = BTreeMap::<u8, usize>::new();
        let mut fields = Vec::new();
        let mut rest = map;
        while let [item, tail @ ..] = rest {
            if *item == 0xfe {
                rest = tail.get(2 + usize::from(*tail.first()?)..)?;
                continue;
            }
            let len = [0, 1, 2, 4][usize::from(item & 3)];
            let data = tail.get(..len)?;
            rest = &tail[len..];
            let value = data.iter().rev().fold(0u32, |value, byte| value << 8 | u32::from(*byte));
            let signed = match len {
                1 => i64::from(value as u8 as i8),
                2 => i64::from(value as u16 as i16),
                _ => i64::from(value as i32),
            };
            // A short usage is completed with the page of its main item.
            let usage = if len == 4 { value } else { 0xffff_0000 | value };
            match item & 0xfc {
                0x04 => g.page = value & 0xffff,
                0x14 => g.min = signed,
                0x74 => g.size = value as usize,
                0x84 => g.report = value as u8,
                0x94 => g.count = value as usize,
                0xa4 if stack.len() < MAX_DEPTH => stack.push(g),
                0xa4 => return None,
                0xb4 => g = stack.pop()?,
                0x08 => usages.push(usage),
                0x18 => range.0 = Some(usage),
                0x28 => range.1 = Some(usage),
                // Input
                0x80 => {
                    let start = used.entry(g.report).or_default();
                    let at = *start;
                    *start = g.size.checked_mul(g.count).and_then(|bits| bits.checked_add(at)).filter(|end| *end <= MAX_BITS)?;
                    let full = |usage: u32| if usage >> 16 == 0xffff { g.page << 16 | usage & 0xffff } else { usage };
                    let usages: Vec<u32> = match (range.0.map(full), range.1.map(full)) {
                        // More than all keys there are is of no use.
                        (Some(first), Some(last)) => (first..=last).take(256).collect(),
                        _ => usages.iter().map(|usage| full(*usage)).collect(),
                    };
                    let (constant, variable) = (value & 1 != 0, value & 2 != 0);
                    if constant || g.size == 0 || g.size > 32 {
                    } else if variable {
                        for i in 0..g.count {
                            if let Some(key) = usages.get(i).or(usages.last()).and_then(|usage| key(*usage)) {
                                fields.push(Field::Bit { report: g.report, at: at + i * g.size, key });
                            }
                            let Some(usage) = usages.get(i) else { continue };
                            let (report, at) = (g.report, at + i * g.size);
                            // A tablet or a stick says where it is, not how far it went.
                            if value & 4 != 0 && matches!(*usage, X | Y | WHEEL) {
                                fields.push(Field::Moved { report, at, size: g.size, usage: *usage });
                            }
                            if let (PAGE_BUTTONS, number @ 1..=3) = (usage >> 16, usage & 0xffff) {
                                fields.push(Field::Button { report, at, number: number as usize - 1 });
                            }
                        }
                    } else if usages.iter().any(|usage| key(*usage).is_some()) {
                        for i in 0..g.count {
                            fields.push(Field::Slot { report: g.report, at: at + i * g.size, size: g.size, min: g.min, keys: usages.clone() });
                        }
                    }
                }
                _ => {}
            }
            // Output, feature, collection and its end use up the usages too.
            if matches!(item & 0xfc, 0x80 | 0x90 | 0xa0 | 0xb0 | 0xc0) {
                usages.clear();
                range = (None, None);
            }
        }
        // The buttons of a game controller are none of a mouse.
        let mice: BTreeSet<u8> = fields.iter().filter_map(|field| match field {
            Field::Moved { report, usage: X | Y, .. } => Some(*report),
            _ => None,
        }).collect();
        fields.retain(|field| !matches!(field, Field::Button { report, .. } | Field::Moved { report, .. } if !mice.contains(report)));
        Some(Self { fields })
    }

    /// Whether the report with this number has keys or is one of a mouse.
    pub fn has_input(&self, number: u8) -> bool {
        self.fields.iter().any(|field| match field {
            Field::Bit { report, .. } | Field::Slot { report, .. } | Field::Moved { report, .. } | Field::Button { report, .. } => *report == number,
        })
    }

    /// The keys that are down in a report. Nothing if the keyboard says that
    /// it cannot tell, because too many are down.
    fn down(&self, number: u8, data: &[u8]) -> Option<BTreeSet<u8>> {
        let mut down = BTreeSet::new();
        for field in &self.fields {
            match field {
                Field::Bit { report, at, key } if *report == number => {
                    if bits(data, *at, 1) == Some(1) {
                        down.insert(*key);
                    }
                }
                Field::Slot { report, at, size, min, keys } if *report == number => {
                    let usage = bits(data, *at, *size).and_then(|value| usize::try_from(value - min).ok()).and_then(|i| keys.get(i));
                    match usage.and_then(|usage| key(*usage)) {
                        // 1 to 3 are errors: too many keys, self-test, other.
                        Some(1..=3) => return None,
                        Some(key) => drop(down.insert(key)),
                        None => {}
                    }
                }
                _ => {}
            }
        }
        Some(down)
    }
}

/// What a device did with a key: its number and whether it is down.
pub type Change = (u8, bool);

/// The keys of one device. This is the only way from a report to a key, so
/// the second input rule is kept here: a device that was paired without a
/// passkey cannot type, whatever it sends and whatever its map says.
pub struct Keyboard {
    passkey: bool,
    /// The keys that are down, per report: a keyboard may have several.
    reports: BTreeMap<usize, BTreeSet<u8>>,
    down: BTreeSet<u8>,
    repeat: Option<(u8, Instant)>,
    /// Keys were ignored, and whether that was asked for already.
    ignored: Option<bool>,
}

impl Keyboard {
    /// `passkey`: the device was paired with one.
    pub fn new(passkey: bool) -> Self {
        Self { passkey, reports: BTreeMap::new(), down: BTreeSet::new(), repeat: None, ignored: None }
    }

    /// Takes a report. `source` tells the reports of a device apart.
    pub fn report(&mut self, map: &KeyMap, source: usize, number: u8, data: &[u8], now: Instant) -> Vec<Change> {
        let Some(down) = map.down(number, data) else { return Vec::new() };
        if !self.passkey {
            if !down.is_empty() {
                self.ignored.get_or_insert(false);
            }
            return Vec::new();
        }
        self.reports.insert(source, down);
        let down: BTreeSet<u8> = self.reports.values().flatten().copied().collect();
        let modifier = |key: &&u8| MODIFIERS.contains(*key);
        let up = |key: &u8| (*key, false);
        let (gone, new): (BTreeSet<u8>, BTreeSet<u8>) = (&self.down - &down, &down - &self.down);
        // Modifiers first: shift and a letter may come in one report.
        let mut changes: Vec<Change> = gone.iter().filter(modifier).map(up).collect();
        changes.extend(new.iter().filter(modifier).map(|key| (*key, true)));
        changes.extend(gone.iter().filter(|key| !modifier(key)).map(up));
        for key in new.iter().filter(|key| !modifier(key)) {
            changes.push((*key, true));
            self.repeat = Some((*key, now + REPEAT_DELAY));
        }
        if self.repeat.is_some_and(|(key, _)| !down.contains(&key)) {
            self.repeat = None;
        }
        self.down = down;
        changes
    }

    /// When the held key repeats next.
    pub fn due(&self) -> Option<Instant> {
        self.repeat.map(|(_, at)| at)
    }

    /// The held key, if it repeats now.
    pub fn repeat(&mut self, now: Instant) -> Option<Change> {
        let (key, at) = self.repeat.as_mut()?;
        if now < *at {
            return None;
        }
        *at = now + REPEAT_INTERVAL;
        Some((*key, true))
    }

    /// Lets go of all keys: the connection is gone.
    pub fn release(&mut self) -> Vec<Change> {
        self.reports.clear();
        self.repeat = None;
        std::mem::take(&mut self.down).into_iter().map(|key| (key, false)).collect()
    }

    /// Whether keys of a device without a passkey were ignored: yes only once.
    pub fn ignored(&mut self) -> bool {
        self.ignored.as_mut().is_some_and(|told| !std::mem::replace(told, true))
    }
}

/// What was done with a mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Moved { x: i32, y: i32 },
    Wheel(i32),
    /// Which buttons are down: left, right, middle.
    Buttons([bool; 3]),
}

/// The mouse in a device. It needs no passkey: it cannot type.
#[derive(Default)]
pub struct Mouse {
    /// The buttons that are down, per report.
    reports: BTreeMap<usize, [bool; 3]>,
    buttons: [bool; 3],
}

impl Mouse {
    /// Takes a report. `source` tells the reports of a device apart.
    pub fn report(&mut self, map: &KeyMap, source: usize, number: u8, data: &[u8]) -> Vec<Pointer> {
        let (mut x, mut y, mut wheel, mut buttons) = (0i32, 0i32, 0i32, None::<[bool; 3]>);
        for field in &map.fields {
            match field {
                Field::Moved { report, at, size, usage } if *report == number => {
                    let Some(value) = bits(data, *at, *size) else { continue };
                    // The highest bit is the sign.
                    let value = if value >> (size - 1) & 1 != 0 { value - (1 << size) } else { value };
                    let sum = match *usage { X => &mut x, Y => &mut y, _ => &mut wheel };
                    *sum = sum.saturating_add(value as i32);
                }
                Field::Button { report, at, number: button } if *report == number => {
                    buttons.get_or_insert_default()[*button] |= bits(data, *at, 1) == Some(1);
                }
                _ => {}
            }
        }
        let mut changes = Vec::new();
        if (x, y) != (0, 0) {
            changes.push(Pointer::Moved { x, y });
        }
        if wheel != 0 {
            changes.push(Pointer::Wheel(wheel));
        }
        if let Some(buttons) = buttons {
            self.reports.insert(source, buttons);
            changes.extend(self.press());
        }
        changes
    }

    fn press(&mut self) -> Option<Pointer> {
        let down = self.reports.values().fold([false; 3], |all, one| std::array::from_fn(|i| all[i] || one[i]));
        (std::mem::replace(&mut self.buttons, down) != down).then_some(Pointer::Buttons(down))
    }

    /// Lets go of all buttons: the connection is gone.
    pub fn release(&mut self) -> Option<Pointer> {
        self.reports.clear();
        self.press()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Modifier bits, a constant byte and six slots, as most keyboards.
    const COMMON: &[u8] = &[
        0x05, 1, 0x09, 6, 0xa1, 1, 0x85, 1, 0x05, 7, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, //
        0x95, 1, 0x75, 8, 0x81, 1, 0x95, 6, 0x75, 8, 0x15, 0, 0x26, 0xff, 0, 0x05, 7, 0x19, 0, 0x2a, 0xff, 0, 0x81, 0, 0xc0,
    ];
    /// A bit for every key from 4 to 0x67, no report number.
    const ALL_BITS: &[u8] = &[0x05, 1, 0x09, 6, 0xa1, 1, 0x05, 7, 0x19, 4, 0x29, 0x67, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 100, 0x81, 2, 0xc0];

    fn type_on(keyboard: &mut Keyboard, map: &KeyMap, data: &[u8]) -> Vec<Change> {
        keyboard.report(map, 0, 1, data, Instant::now())
    }

    #[test]
    fn keys_go_down_and_up() {
        let (map, mut k) = (KeyMap::parse(COMMON).unwrap(), Keyboard::new(true));
        assert!(map.has_input(1) && !map.has_input(0));
        assert_eq!(type_on(&mut k, &map, &[2, 0, 4, 0, 0, 0, 0, 0]), [(0xe1, true), (4, true)]);
        assert_eq!(type_on(&mut k, &map, &[2, 0, 4, 5, 0, 0, 0, 0]), [(5, true)]);
        // Too many keys: nothing changes.
        assert_eq!(type_on(&mut k, &map, &[2, 0, 1, 1, 1, 1, 1, 1]), []);
        assert_eq!(type_on(&mut k, &map, &[0, 0, 5, 0, 0, 0, 0, 0]), [(0xe1, false), (4, false)]);
        assert_eq!(k.release(), [(5, false)]);
        assert_eq!(k.release(), []);
        // Another report has no keys here.
        assert_eq!(k.report(&map, 0, 2, &[2, 0, 4, 0, 0, 0, 0, 0], Instant::now()), []);
        // A short report has only the keys that are in it.
        assert_eq!(type_on(&mut k, &map, &[2, 0]), [(0xe1, true)]);
        assert_eq!(type_on(&mut k, &map, &[]), [(0xe1, false)]);
    }

    #[test]
    fn a_bit_per_key() {
        let (map, mut k) = (KeyMap::parse(ALL_BITS).unwrap(), Keyboard::new(true));
        assert_eq!(k.report(&map, 0, 0, &[0b101, 0, 1], Instant::now()), [(4, true), (6, true), (20, true)]);
        assert_eq!(k.report(&map, 0, 0, &[0b100], Instant::now()), [(4, false), (20, false)]);
    }

    #[test]
    fn two_reports_of_one_keyboard() {
        let (one, all, mut k) = (KeyMap::parse(COMMON).unwrap(), KeyMap::parse(ALL_BITS).unwrap(), Keyboard::new(true));
        let now = Instant::now();
        assert_eq!(k.report(&one, 10, 1, &[0, 0, 4], now), [(4, true)]);
        assert_eq!(k.report(&all, 20, 0, &[0b11], now), [(5, true)]);
        // It is still down in the other one.
        assert_eq!(k.report(&one, 10, 1, &[0, 0, 0], now), []);
        assert_eq!(k.report(&all, 20, 0, &[0], now), [(4, false), (5, false)]);
    }

    #[test]
    fn a_held_key_repeats() {
        let (map, mut k, t) = (KeyMap::parse(COMMON).unwrap(), Keyboard::new(true), Instant::now());
        k.report(&map, 0, 1, &[2, 0, 0], t);
        assert_eq!(k.due(), None, "shift does not repeat");
        k.report(&map, 0, 1, &[2, 0, 4], t);
        assert_eq!(k.repeat(t + REPEAT_DELAY / 2), None);
        let at = t + REPEAT_DELAY;
        assert_eq!((k.repeat(at), k.repeat(at)), (Some((4, true)), None));
        assert_eq!(k.repeat(at + REPEAT_INTERVAL), Some((4, true)));
        // The last key repeats, and none after it was let go.
        k.report(&map, 0, 1, &[0, 0, 4, 5], at);
        assert_eq!(k.repeat(at + REPEAT_DELAY), Some((5, true)));
        k.report(&map, 0, 1, &[0, 0, 4], at);
        assert_eq!(k.due(), None);
        k.report(&map, 0, 1, &[0, 0, 4, 6], at);
        k.release();
        assert_eq!(k.due(), None);
    }

    #[test]
    fn without_a_passkey_no_report_types() {
        for map in [COMMON, ALL_BITS].map(|map| KeyMap::parse(map).unwrap()) {
            let mut k = Keyboard::new(false);
            assert!(!k.ignored());
            for number in 0..=2 {
                assert_eq!(k.report(&map, 0, number, &[0xff, 0, 4, 5], Instant::now()), []);
            }
            assert!(k.ignored() && !k.ignored());
            k.report(&map, 0, 0, &[0xff, 0, 4, 5], Instant::now());
            assert!(!k.ignored());
            assert_eq!((k.due(), k.repeat(Instant::now()), k.release()), (None, None, vec![]));
        }
    }

    /// Three buttons, X and Y of 12 bits and a wheel, in report 3.
    const MOUSE: &[u8] = &[
        0x05, 1, 0x09, 2, 0xa1, 1, 0x85, 3, 0x09, 1, 0xa1, 0, 0x05, 9, 0x19, 1, 0x29, 5, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 5, 0x81, 2, //
        0x75, 3, 0x95, 1, 0x81, 1, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x16, 1, 0xf8, 0x26, 0xff, 7, 0x75, 12, 0x95, 2, 0x81, 6, //
        0x09, 0x38, 0x15, 0x81, 0x25, 0x7f, 0x75, 8, 0x95, 1, 0x81, 6, 0xc0, 0xc0,
    ];

    #[test]
    fn a_mouse() {
        let (map, mut m) = (KeyMap::parse(MOUSE).unwrap(), Mouse::default());
        assert!(map.has_input(3) && !map.has_input(1));
        // X +5, Y -2: 0x005 and 0xffe.
        assert_eq!(m.report(&map, 0, 3, &[0, 0x05, 0xe0, 0xff, 0]), [Pointer::Moved { x: 5, y: -2 }]);
        assert_eq!(m.report(&map, 0, 3, &[0b101, 0, 0, 0, 0xff]), [Pointer::Wheel(-1), Pointer::Buttons([true, false, true])]);
        assert_eq!(m.report(&map, 0, 3, &[0b101, 0, 0, 0, 0]), []);
        assert_eq!(m.report(&map, 0, 1, &[0, 1, 1, 1, 1]), []);
        assert_eq!(m.report(&map, 0, 3, &[0b101, 0x01]), [], "a short report");
        assert_eq!((m.release(), m.release()), (Some(Pointer::Buttons([false; 3])), None));
        // A mouse does not type, and a keyboard does not move the pointer.
        assert_eq!(Keyboard::new(true).report(&map, 0, 3, &[0xff; 5], Instant::now()), []);
        assert_eq!(m.report(&KeyMap::parse(COMMON).unwrap(), 0, 1, &[0xff; 8]), []);
        for end in 0..MOUSE.len() {
            KeyMap::parse(&MOUSE[..end]);
        }
    }

    #[test]
    fn a_game_controller_is_no_mouse() {
        // Buttons, and two sticks that say where they are.
        let map = KeyMap::parse(&[0x05, 1, 0x09, 5, 0xa1, 1, 0x05, 9, 0x19, 1, 0x29, 8, 0x75, 1, 0x95, 8, 0x81, 2, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x75, 8, 0x95, 2, 0x81, 2, 0xc0]).unwrap();
        assert!(!map.has_input(0));
        assert_eq!(Mouse::default().report(&map, 0, 0, &[0xff; 3]), []);
    }

    #[test]
    fn volume_keys_are_not_passed_on() {
        // One number of 16 bits on the page of volume, play and so on.
        let map = KeyMap::parse(&[0x05, 0x0c, 0x09, 1, 0xa1, 1, 0x15, 0, 0x26, 0xff, 3, 0x19, 0, 0x2a, 0xff, 3, 0x75, 16, 0x95, 1, 0x81, 0, 0xc0]).unwrap();
        assert!(!map.has_input(0));
        for passkey in [false, true] {
            assert_eq!(Keyboard::new(passkey).report(&map, 0, 0, &[0xe9, 0], Instant::now()), []);
        }
    }

    #[test]
    fn strange_maps() {
        // Cut off at any place: no panic.
        for end in 0..COMMON.len() {
            KeyMap::parse(&COMMON[..end]);
        }
        assert!(KeyMap::parse(&[]).unwrap().fields.is_empty());
        // Four billion fields, of no bits and of one.
        let huge = |size| [0x05, 7, 0x19, 4, 0x29, 0x67, 0x75, size, 0x97, 0xff, 0xff, 0xff, 0xff, 0x81, 2];
        assert!(KeyMap::parse(&huge(0)).unwrap().fields.is_empty());
        assert!(KeyMap::parse(&huge(1)).is_none());
        assert!(KeyMap::parse(&[0xa4; 100]).is_none());
        assert!(KeyMap::parse(&[0xb4]).is_none());
        assert!(KeyMap::parse(&[0xfe, 200, 1]).is_none());
        // A range of all numbers there are, and one that runs backwards.
        for (first, last) in [(0u32, u32::MAX), (u32::MAX, 0)] {
            let map = [&[0x1b][..], &first.to_le_bytes(), &[0x2b], &last.to_le_bytes(), &[0x75, 8, 0x95, 6, 0x81, 0]].concat();
            assert!(KeyMap::parse(&map).is_some());
        }
        // A page of its own in each usage.
        let map = KeyMap::parse(&[0x1b, 0xe0, 0, 7, 0, 0x2b, 0xe7, 0, 7, 0, 0x75, 1, 0x95, 8, 0x81, 2]).unwrap();
        assert_eq!(map.down(0, &[1]), Some(BTreeSet::from([0xe0])));
    }
}
