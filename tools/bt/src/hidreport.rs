//! HID report descriptors (HID 1.11, 6.2.2) and gamepad reports. No
//! hardware here, so it is tested on the build host
//! (`rustc --edition 2021 --test hidreport.rs`).
//!
//! `items` lists every input value of a descriptor with its report ID,
//! usage and the usage of the top-level application collection around it,
//! which tells a mouse (Mouse, Pointer) from a joystick or a gamepad.
//! `Pad` turns a gamepad's reports into the controller events of
//! orbclient, which SDL's Redox joystick driver reads.
//!
//! A copy of dwc2d's hidreport.rs (base patches 0159, 0224), with what
//! Bluetooth controllers need (#1551): Button page usages up to 16 for
//! quirks, the Xbox Bluetooth layout (Simulation page triggers, Consumer
//! AC Back), quirks for a whole vendor, DualShock 4 and 8BitDo. The USB
//! drivers can take it back unchanged.

pub const PAGE_GENERIC_DESKTOP: u16 = 0x01;
pub const PAGE_BUTTON: u16 = 0x09;
pub const USAGE_JOYSTICK: u16 = 0x04;
pub const USAGE_GAMEPAD: u16 = 0x05;
pub const USAGE_X: u16 = 0x30;
pub const USAGE_Y: u16 = 0x31;
pub const USAGE_RZ: u16 = 0x35;
pub const USAGE_WHEEL: u16 = 0x38;
pub const USAGE_HAT: u16 = 0x39;

// orbclient's controller axes are the generic desktop usages X to RZ; its
// buttons are 1 to 11 (A, B, X, Y, LB, RB, BACK, START, LS, RS, GUIDE) and
// the D-pad 0x90 to 0x93 (orbclient::CONTROLLER_*).
pub const DPAD_UP: u16 = 0x90;
pub const DPAD_DOWN: u16 = 0x91;
pub const DPAD_RIGHT: u16 = 0x92;
pub const DPAD_LEFT: u16 = 0x93;
const LAST_BUTTON: u16 = 11;
/// Button page usages kept for quirks: controllers number up to 16.
const MAX_BUTTON_USAGE: u16 = 16;
pub const PAGE_SIMULATION: u16 = 0x02;
pub const PAGE_CONSUMER: u16 = 0x0C;
const USAGE_ACCELERATOR: u16 = 0xC4;
const USAGE_BRAKE: u16 = 0xC5;
const USAGE_AC_BACK: u16 = 0x0224;
// orbclient's buttons by name.
const A: u16 = 1;
const B: u16 = 2;
const X: u16 = 3;
const Y: u16 = 4;
const LB: u16 = 5;
const RB: u16 = 6;
const BACK: u16 = 7;
const START: u16 = 8;
const LS: u16 = 9;
const RS: u16 = 10;
const GUIDE: u16 = 11;

/// Xbox controllers over Bluetooth number their buttons with gaps (Linux
/// and SDL read them the same way; xpadneo's descriptors): A B - X Y - LB
/// RB - - Back Start Guide LS RS. 8BitDo pads copy it.
const XBOX_BLUETOOTH_BUTTONS: &[(u16, u16)] =
    &[(1, A), (2, B), (4, X), (5, Y), (7, LB), (8, RB), (11, BACK), (12, START), (13, GUIDE), (14, LS), (15, RS)];
/// Stick values closer to the middle than this read 0: cheap pads rest one
/// step off (0x7F of 0..255 is -129).
const DEAD_ZONE: i32 = 2048;

/// A pad whose descriptor does not say which value is which.
pub struct Quirk {
    pub vendor: u16,
    /// None: every product of the vendor.
    pub product: Option<u16>,
    pub name: &'static str,
    /// (Nth X..RZ value of the descriptor, counted from 0; orbclient axis).
    /// Values not listed are dropped.
    axes: &'static [(usize, u16)],
    /// (Button page usage; orbclient button). Buttons not listed are dropped.
    buttons: &'static [(u16, u16)],
}

/// Known pads. 0079:0011, the DragonRise SNES-style pad: SDL's
/// gamecontrollerdb maps it `x:b0 a:b1 b:b2 y:b3 leftshoulder:b4
/// rightshoulder:b5 back:b8 start:b9`, the cross on the 4th and 5th axis;
/// Pi row 416 found the same (its X button came as A, Start as RS, the
/// cross on RX/RY).
pub const QUIRKS: &[Quirk] = &[Quirk {
    vendor: 0x0079,
    product: Some(0x0011),
    name: "DragonRise SNES-style pad",
    axes: &[(3, USAGE_X), (4, USAGE_Y)],
    buttons: &[(1, X), (2, A), (3, B), (4, Y), (5, LB), (6, RB), (7, LS), (8, RS), (9, BACK), (10, START)],
}, Quirk {
    // Square Cross Circle Triangle L1 R1 L2 R2 Share Options L3 R3 PS
    // (hid-tools' PS4ControllerBluetooth); sticks on X Y and Z RZ, the
    // analog L2 R2 on RX RY.
    vendor: 0x054C,
    product: Some(0x05C4),
    name: "DualShock 4",
    axes: &[(0, USAGE_X), (1, USAGE_Y), (2, 0x33), (3, 0x34), (4, 0x32), (5, USAGE_RZ)],
    buttons: &[(1, X), (2, A), (3, B), (4, Y), (5, LB), (6, RB), (9, BACK), (10, START), (11, LS), (12, RS), (13, GUIDE)],
}, Quirk {
    vendor: 0x054C,
    product: Some(0x09CC),
    name: "DualShock 4",
    axes: &[(0, USAGE_X), (1, USAGE_Y), (2, 0x33), (3, 0x34), (4, 0x32), (5, USAGE_RZ)],
    buttons: &[(1, X), (2, A), (3, B), (4, Y), (5, LB), (6, RB), (9, BACK), (10, START), (11, LS), (12, RS), (13, GUIDE)],
}, Quirk {
    // 8BitDo in D-input mode over Bluetooth: buttons as SDL's 8BitDo
    // driver reads them, the Xbox gaps. Sticks as the descriptor says.
    // Not seen on a device yet (#1551 person test).
    vendor: 0x2DC8,
    product: None,
    name: "8BitDo",
    axes: &[],
    buttons: XBOX_BLUETOOTH_BUTTONS,
}];

/// One value in a report: its bits and range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// Bit offset after the report ID byte, if any.
    pub offset: usize,
    pub size: usize,
    pub min: i32,
    pub max: i32,
}

impl Field {
    pub fn get(&self, data: &[u8]) -> Option<i32> {
        if self.size == 0 || self.size > 32 || self.offset + self.size > data.len() * 8 {
            return None;
        }
        let mut raw = 0u64;
        for bit in 0..self.size {
            let at = self.offset + bit;
            if data[at / 8] & (1 << (at % 8)) != 0 {
                raw |= 1 << bit;
            }
        }
        Some(if self.min < 0 && raw & (1 << (self.size - 1)) != 0 {
            (raw as i64 - (1i64 << self.size)) as i32
        } else {
            raw as i32
        })
    }

    /// `value` on a scale from `lo` to `hi`.
    fn scale(&self, value: i32, lo: i32, hi: i32) -> i32 {
        let span = i64::from(self.max) - i64::from(self.min);
        if span <= 0 {
            return lo;
        }
        let at = (i64::from(value) - i64::from(self.min)).clamp(0, span);
        (i64::from(lo) + at * (i64::from(hi) - i64::from(lo)) / span) as i32
    }
}

/// An input value of a report descriptor.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub report_id: Option<u8>,
    pub page: u16,
    pub usage: u16,
    pub field: Field,
    pub relative: bool,
    /// The generic desktop usage of the top-level application collection
    /// around it (Mouse, Joystick, Gamepad, ...), if any.
    pub application: Option<u16>,
}

/// The input values of a report descriptor, or `None` when it is cut off.
pub fn items(desc: &[u8]) -> Option<Vec<Item>> {
    #[derive(Clone, Copy, Default)]
    struct Globals {
        page: u16,
        min: i32,
        max: i32,
        max_unsigned: u32,
        size: usize,
        count: usize,
        id: Option<u8>,
    }
    let mut g = Globals::default();
    let mut stack = Vec::new();
    let mut usages: Vec<(u16, u16)> = Vec::new();
    let mut usage_range: (Option<u32>, Option<u32>) = (None, None);
    let mut depth = 0usize;
    let mut application = None;
    // Bits so far per report ID.
    let mut offsets: Vec<(Option<u8>, usize)> = Vec::new();
    let mut items = Vec::new();

    let mut pos = 0;
    while pos < desc.len() {
        let prefix = desc[pos];
        if prefix == 0xFE {
            // Long item: data size in the next byte.
            pos += 3 + usize::from(*desc.get(pos + 1)?);
            continue;
        }
        let len = [0, 1, 2, 4][usize::from(prefix & 3)];
        let data = desc.get(pos + 1..pos + 1 + len)?;
        pos += 1 + len;
        let mut bytes = [0; 4];
        bytes[..len].copy_from_slice(data);
        let unsigned = u32::from_le_bytes(bytes);
        let signed = match len {
            1 => i32::from(data[0] as i8),
            2 => i32::from(i16::from_le_bytes([data[0], data[1]])),
            4 => unsigned as i32,
            _ => 0,
        };
        match (prefix >> 2) & 3 {
            // Main
            0 => {
                match prefix >> 4 {
                    // Input
                    0x8 => {
                        let constant = unsigned & 1 != 0;
                        let variable = unsigned & 2 != 0;
                        let relative = unsigned & 4 != 0;
                        let at = match offsets.iter_mut().find(|(id, _)| *id == g.id) {
                            Some((_, at)) => at,
                            None => {
                                offsets.push((g.id, 0));
                                &mut offsets.last_mut().unwrap().1
                            }
                        };
                        // A logical maximum below the minimum is meant
                        // unsigned (255 written as the byte 0xFF).
                        let max = if g.max < g.min { g.max_unsigned as i32 } else { g.max };
                        for i in 0..g.count {
                            if variable && !constant {
                                let usage = match usage_range {
                                    (Some(lo), Some(hi)) if lo + i as u32 <= hi => {
                                        let u = lo + i as u32;
                                        Some(((u >> 16) as u16, u as u16))
                                    }
                                    _ => usages.get(i).or(usages.last()).copied(),
                                };
                                if let Some((page, usage)) = usage {
                                    items.push(Item {
                                        report_id: g.id,
                                        page: if page == 0 { g.page } else { page },
                                        usage,
                                        field: Field { offset: *at, size: g.size, min: g.min, max },
                                        relative,
                                        application,
                                    });
                                }
                            }
                            *at += g.size;
                        }
                    }
                    // Collection: the usage before a top-level application
                    // collection says what the device is.
                    0xA => {
                        if depth == 0 && unsigned == 1 {
                            application = usages.first().and_then(|&(page, usage)| {
                                let page = if page == 0 { g.page } else { page };
                                (page == PAGE_GENERIC_DESKTOP).then_some(usage)
                            });
                        }
                        depth += 1;
                    }
                    // End Collection
                    0xC => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            application = None;
                        }
                    }
                    _ => {}
                }
                usages.clear();
                usage_range = (None, None);
            }
            // Global
            1 => match prefix >> 4 {
                0x0 => g.page = unsigned as u16,
                0x1 => g.min = signed,
                0x2 => (g.max, g.max_unsigned) = (signed, unsigned),
                0x7 => g.size = unsigned as usize,
                0x8 => g.id = Some(unsigned as u8),
                0x9 => g.count = unsigned as usize,
                0xA => stack.push(g),
                0xB => g = stack.pop()?,
                _ => {}
            },
            // Local
            2 => {
                // A 4-byte usage carries its page in the high half.
                let page = if len == 4 { (unsigned >> 16) as u16 } else { 0 };
                let full = if len == 4 { unsigned } else { (u32::from(g.page) << 16) | unsigned };
                match prefix >> 4 {
                    0x0 => usages.push((page, unsigned as u16)),
                    0x1 => usage_range.0 = Some(full),
                    0x2 => usage_range.1 = Some(full),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Some(items)
}

/// Whether an item belongs to a joystick or a gamepad, not to a pointer.
pub fn is_pad(item: &Item) -> bool {
    matches!(item.application, Some(USAGE_JOYSTICK | USAGE_GAMEPAD))
}

/// A controller event: `Axis(orbclient axis, value)` or `Button(orbclient
/// button, pressed)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadEvent {
    Axis(u16, i32),
    Button(u16, bool),
}

/// Where a joystick's or gamepad's values are in its reports.
#[derive(Clone, Debug)]
pub struct PadLayout {
    pub report_id: Option<u8>,
    /// (orbclient axis, field). A usage that comes again (cheap pads list
    /// X four times) takes the next free axis, as Linux does.
    axes: Vec<(u16, Field)>,
    /// Every X..RZ value in descriptor order, for `Quirk::axes`.
    axis_fields: Vec<Field>,
    /// (orbclient button, field) for Button page usages 1 to 11.
    buttons: Vec<(u16, Field)>,
    /// (Button page usage, field) for usages 1 to 16, for quirks.
    button_fields: Vec<(u16, Field)>,
    hat: Option<Field>,
    /// Every X and every Y value: pushed far enough, any of them presses
    /// the D-pad, since games such as Sopwith only read the D-pad and the
    /// cross of cheap pads is an axis pair. Only values that have moved
    /// count (`Pad`): a cheap pad's unused X bytes may rest at an end.
    cross_x: Vec<Field>,
    cross_y: Vec<Field>,
    /// The quirk applied, if any.
    pub quirk: Option<&'static str>,
}

impl PadLayout {
    /// The first joystick or gamepad report of a descriptor.
    pub fn parse(desc: &[u8]) -> Option<Self> {
        let items = items(desc)?;
        let id = items.iter().find(|i| is_pad(i))?.report_id;
        let mut triggers = Vec::new();
        let mut back = None;
        let mut layout = Self {
            report_id: id,
            axes: Vec::new(),
            axis_fields: Vec::new(),
            buttons: Vec::new(),
            button_fields: Vec::new(),
            hat: None,
            cross_x: Vec::new(),
            cross_y: Vec::new(),
            quirk: None,
        };
        for item in items.iter().filter(|i| i.report_id == id && is_pad(i)) {
            match (item.page, item.usage) {
                (PAGE_GENERIC_DESKTOP, usage @ USAGE_X..=USAGE_RZ) => {
                    layout.axis_fields.push(item.field);
                    if let Some(axis) = (usage..=USAGE_RZ).find(|a| !layout.axes.iter().any(|(b, _)| b == a)) {
                        layout.axes.push((axis, item.field));
                    }
                    match usage {
                        USAGE_X => layout.cross_x.push(item.field),
                        USAGE_Y => layout.cross_y.push(item.field),
                        _ => {}
                    }
                }
                (PAGE_GENERIC_DESKTOP, USAGE_HAT) => layout.hat = layout.hat.or(Some(item.field)),
                (PAGE_BUTTON, n @ 1..=MAX_BUTTON_USAGE) => {
                    layout.button_fields.push((n, item.field));
                    if n <= LAST_BUTTON {
                        layout.buttons.push((n, item.field));
                    }
                }
                (PAGE_SIMULATION, USAGE_BRAKE) => triggers.push((0x32, item.field)),
                (PAGE_SIMULATION, USAGE_ACCELERATOR) => triggers.push((USAGE_RZ, item.field)),
                (PAGE_CONSUMER, USAGE_AC_BACK) => back = Some(item.field),
                _ => {}
            }
        }
        // Triggers on the Simulation page (Brake, Accelerator) are the
        // Xbox controllers' Bluetooth descriptor: the right stick is then
        // Z and RZ, the triggers take their place, the buttons have gaps.
        if !triggers.is_empty() {
            for (axis, _) in layout.axes.iter_mut() {
                *axis = match *axis {
                    0x32 => 0x33,
                    USAGE_RZ => 0x34,
                    other => other,
                };
            }
            layout.axes.extend(triggers);
            layout.buttons = layout.xbox_buttons();
            layout.quirk = Some("Xbox Bluetooth layout");
        }
        // Back as a Consumer page bit (the Xbox One S over Bluetooth).
        if let Some(field) = back {
            layout.buttons.push((BACK, field));
        }
        (!layout.axes.is_empty() || !layout.buttons.is_empty() || layout.hat.is_some()).then_some(layout)
    }

    /// Apply the quirk for `vendor:product`, if there is one.
    pub fn with_quirks(mut self, vendor: u16, product: u16) -> Self {
        let Some(q) = QUIRKS.iter().find(|q| q.vendor == vendor && q.product.map_or(true, |p| p == product)) else {
            return self;
        };
        if !q.axes.is_empty() {
            self.axes = q.axes.iter().filter_map(|&(n, axis)| Some((axis, *self.axis_fields.get(n)?))).collect();
            self.cross_x = self.axes.iter().filter(|(a, _)| *a == USAGE_X).map(|(_, f)| *f).collect();
            self.cross_y = self.axes.iter().filter(|(a, _)| *a == USAGE_Y).map(|(_, f)| *f).collect();
        }
        self.buttons = self.mapped_buttons(q.buttons);
        self.quirk = Some(q.name);
        self
    }

    /// The buttons through a (usage, orbclient button) map.
    fn mapped_buttons(&self, map: &[(u16, u16)]) -> Vec<(u16, Field)> {
        self.button_fields
            .iter()
            .filter_map(|&(n, field)| map.iter().find(|(from, _)| *from == n).map(|&(_, to)| (to, field)))
            .collect()
    }

    fn xbox_buttons(&self) -> Vec<(u16, Field)> {
        self.mapped_buttons(XBOX_BLUETOOTH_BUTTONS)
    }

    pub fn describe(&self) -> String {
        format!(
            "gamepad, {} axis(es), {} button(s){}{}",
            self.axes.len(),
            self.buttons.len(),
            if self.hat.is_some() { ", hat" } else { "" },
            self.quirk.map(|q| format!(", mapped as {q}")).unwrap_or_default()
        )
    }
}

/// A gamepad's state: only changes become events.
pub struct Pad {
    pub layout: PadLayout,
    axes: Vec<Option<i32>>,
    buttons: u32,
    dpad: [bool; 4],
    /// Per cross value (X ones, then Y ones): its first reading, and
    /// whether it has moved from it since.
    cross: Vec<(Option<i32>, bool)>,
}

impl Pad {
    pub fn new(layout: PadLayout) -> Self {
        let axes = vec![None; layout.axes.len()];
        let cross = vec![(None, false); layout.cross_x.len() + layout.cross_y.len()];
        Pad { layout, axes, buttons: 0, dpad: [false; 4], cross }
    }

    /// Whether a button or the cross is held: the pad is then polled at
    /// the full rate, as a mouse with a button down.
    pub fn held(&self) -> bool {
        self.buttons != 0 || self.dpad.contains(&true)
    }

    /// The events that let go of everything held: for a controller that
    /// went away, so no button stays pressed and no stick stays pushed.
    pub fn release(&mut self) -> Vec<PadEvent> {
        let mut events = Vec::new();
        for (n, (axis, _)) in self.layout.axes.iter().enumerate() {
            if self.axes[n].is_some_and(|v| v != 0) {
                events.push(PadEvent::Axis(*axis, 0));
            }
            self.axes[n] = None;
        }
        for button in 1..=LAST_BUTTON {
            if self.buttons & 1 << button != 0 {
                events.push(PadEvent::Button(button, false));
            }
        }
        self.buttons = 0;
        for (n, button) in [DPAD_UP, DPAD_DOWN, DPAD_RIGHT, DPAD_LEFT].iter().copied().enumerate() {
            if self.dpad[n] {
                events.push(PadEvent::Button(button, false));
            }
        }
        self.dpad = [false; 4];
        events
    }

    /// The events for one report (with its report ID byte, if any).
    pub fn update(&mut self, report: &[u8]) -> Vec<PadEvent> {
        let mut events = Vec::new();
        let data = match self.layout.report_id {
            Some(id) if report.first() != Some(&id) => return events,
            Some(_) => &report[1..],
            None => report,
        };
        for (n, (axis, field)) in self.layout.axes.iter().enumerate() {
            let Some(raw) = field.get(data) else { continue };
            // SDL reads X, Y, RX, RY from -32768 to 32767 with Y and RY
            // negated (up is positive in orbclient), Z and RZ (triggers)
            // from 0 to 255.
            let value = match *axis {
                0x32 | 0x35 => field.scale(raw, 0, 255),
                0x31 | 0x34 => field.scale(raw, 32767, -32767),
                _ => field.scale(raw, -32767, 32767),
            };
            let value = if !matches!(*axis, 0x32 | 0x35) && value.abs() < DEAD_ZONE { 0 } else { value };
            if self.axes[n] != Some(value) {
                self.axes[n] = Some(value);
                events.push(PadEvent::Axis(*axis, value));
            }
        }
        let mut buttons = 0;
        for &(button, field) in &self.layout.buttons {
            if field.get(data).is_some_and(|v| v != 0) {
                buttons |= 1 << button;
            }
        }
        for button in 1..=LAST_BUTTON {
            let pressed = buttons & 1 << button != 0;
            if pressed != (self.buttons & 1 << button != 0) {
                events.push(PadEvent::Button(button, pressed));
            }
        }
        self.buttons = buttons;

        // The D-pad from the hat (0 up, then clockwise in eighths; outside
        // the range: centred) and from the X and Y values pushed past
        // half way from the middle.
        let mut dpad = [false; 4];
        if let Some(hat) = self.layout.hat {
            if let Some(v) = hat.get(data).filter(|v| (hat.min..=hat.max).contains(v)) {
                let eighth = (v - hat.min) * 8 / (hat.max - hat.min + 1).max(1);
                dpad[0] |= matches!(eighth, 7 | 0 | 1);
                dpad[2] |= matches!(eighth, 1..=3);
                dpad[1] |= matches!(eighth, 3..=5);
                dpad[3] |= matches!(eighth, 5..=7);
            }
        }
        let mut pushed = [(false, false); 2];
        let fields = self.layout.cross_x.iter().map(|f| (0, f)).chain(self.layout.cross_y.iter().map(|f| (1, f)));
        for ((side, f), (first, moved)) in fields.zip(self.cross.iter_mut()) {
            let Some(v) = f.get(data) else { continue };
            match *first {
                None => *first = Some(v),
                Some(was) if was != v => *moved = true,
                _ => {}
            }
            if *moved {
                let percent = f.scale(v, -100, 100);
                pushed[side].0 |= percent <= -50;
                pushed[side].1 |= percent >= 50;
            }
        }
        let [(left, right), (up, down)] = pushed;
        dpad[0] |= up;
        dpad[1] |= down;
        dpad[2] |= right;
        dpad[3] |= left;
        for (n, button) in [DPAD_UP, DPAD_DOWN, DPAD_RIGHT, DPAD_LEFT].iter().copied().enumerate() {
            if dpad[n] != self.dpad[n] {
                events.push(PadEvent::Button(button, dpad[n]));
            }
        }
        self.dpad = dpad;
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The DragonRise "Generic USB Joystick" (0079:0006, 0079:0011): five
    /// bytes of axes (X four times, then Y), a 4-bit value with an
    /// undefined usage, 10 buttons, 10 vendor bits.
    const DRAGONRISE: &[u8] = &[
        0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0xA1, 0x02, 0x75, 0x08, 0x95, 0x05, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x35,
        0x00, 0x46, 0xFF, 0x00, 0x09, 0x30, 0x09, 0x30, 0x09, 0x30, 0x09, 0x30, 0x09, 0x31, 0x81, 0x02, 0x75, 0x04,
        0x95, 0x01, 0x25, 0x07, 0x46, 0x3B, 0x01, 0x65, 0x14, 0x09, 0x00, 0x81, 0x42, 0x65, 0x00, 0x75, 0x01, 0x95,
        0x0A, 0x25, 0x01, 0x45, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x0A, 0x81, 0x02, 0x06, 0x00, 0xFF, 0x75, 0x01,
        0x95, 0x0A, 0x25, 0x01, 0x45, 0x01, 0x09, 0x01, 0x81, 0x02, 0xC0, 0xA1, 0x02, 0x75, 0x08, 0x95, 0x04, 0x46,
        0xFF, 0x00, 0x26, 0xFF, 0x00, 0x09, 0x02, 0x91, 0x02, 0xC0, 0xC0,
    ];

    /// A gamepad with a hat and two 8-bit sticks, report ID 1.
    const HAT_PAD: &[u8] = &[
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, // Gamepad, report 1
        0x09, 0x30, 0x09, 0x31, 0x09, 0x33, 0x09, 0x34, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x04, 0x81,
        0x02, // X Y RX RY, -127..127
        0x09, 0x39, 0x15, 0x00, 0x25, 0x07, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, // hat, null state
        0x05, 0x09, 0x19, 0x01, 0x29, 0x0C, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0C, 0x81, 0x02, // 12 buttons
        0xC0,
    ];

    /// QEMU's usb-mouse: a boot mouse in a Mouse application collection.
    const MOUSE: &[u8] = &[
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00,
        0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30,
        0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x03, 0x81, 0x06, 0xC0, 0xC0,
    ];

    #[test]
    fn applications() {
        let mouse = items(MOUSE).unwrap();
        assert!(mouse.iter().all(|i| i.application == Some(0x02) && !is_pad(i)));
        let pad = items(DRAGONRISE).unwrap();
        // Five axes, the undefined 4-bit value, 10 buttons, 10 vendor bits.
        assert_eq!(pad.len(), 5 + 1 + 10 + 10);
        assert!(pad.iter().all(|i| i.application == Some(USAGE_JOYSTICK) && is_pad(i)));
        assert!(PadLayout::parse(MOUSE).is_none());
    }

    #[test]
    fn dragonrise_layout() {
        let layout = PadLayout::parse(DRAGONRISE).unwrap();
        assert_eq!(layout.report_id, None);
        let axes: Vec<_> = layout.axes.iter().map(|(a, f)| (*a, f.offset)).collect();
        // X X X X Y: X, Y, Z, RX, then Y takes RY.
        assert_eq!(axes, vec![(0x30, 0), (0x31, 8), (0x32, 16), (0x33, 24), (0x34, 32)]);
        assert_eq!(layout.buttons.len(), 10);
        assert_eq!(layout.buttons[0], (1, Field { offset: 44, size: 1, min: 0, max: 1 }));
        assert!(layout.hat.is_none());
        assert_eq!(layout.cross_x.len(), 4);
        assert_eq!(layout.describe(), "gamepad, 5 axis(es), 10 button(s)");
    }

    /// The SNES-style pad (0079:0011) rests at 0x7F and moves the cross on
    /// bytes 3 and 4; buttons start at bit 4 of byte 5.
    #[test]
    fn dragonrise_cross_and_buttons() {
        let mut pad = Pad::new(PadLayout::parse(DRAGONRISE).unwrap());
        let rest = [0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x0F, 0x00, 0x00];
        let first = pad.update(&rest);
        assert!(first.iter().all(|e| matches!(e, PadEvent::Axis(..))));
        assert!(pad.update(&rest).is_empty());

        // Cross left (byte 3 = 0) and button 1.
        let events = pad.update(&[0x7F, 0x7F, 0x7F, 0x00, 0x7F, 0x1F, 0x00, 0x00]);
        assert_eq!(events, vec![PadEvent::Axis(0x33, -32767), PadEvent::Button(1, true), PadEvent::Button(DPAD_LEFT, true)]);

        // Cross down (byte 4 = 0xFF), left released, button 10 (bit 5 of
        // byte 6).
        let events = pad.update(&[0x7F, 0x7F, 0x7F, 0x7F, 0xFF, 0x0F, 0x20, 0x00]);
        assert_eq!(
            events,
            vec![
                PadEvent::Axis(0x33, 0),
                PadEvent::Axis(0x34, -32767),
                PadEvent::Button(1, false),
                PadEvent::Button(10, true),
                PadEvent::Button(DPAD_DOWN, true),
                PadEvent::Button(DPAD_LEFT, false),
            ]
        );
    }

    /// Row 416's suspicion: an unused X byte resting at an end must not
    /// hold LEFT down, and the real cross must still press it.
    #[test]
    fn resting_x_byte_does_not_hold_left() {
        let mut pad = Pad::new(PadLayout::parse(DRAGONRISE).unwrap());
        let rest = [0x01, 0x7F, 0x7F, 0x7F, 0x7F, 0x0F, 0x00, 0x00];
        assert!(!pad.update(&rest).contains(&PadEvent::Button(DPAD_LEFT, true)));
        let events = pad.update(&[0x01, 0x7F, 0x7F, 0x00, 0x7F, 0x0F, 0x00, 0x00]);
        assert!(events.contains(&PadEvent::Button(DPAD_LEFT, true)));
        let events = pad.update(&rest);
        assert!(events.contains(&PadEvent::Button(DPAD_LEFT, false)));
    }

    #[test]
    fn dragonrise_quirk() {
        let layout = PadLayout::parse(DRAGONRISE).unwrap().with_quirks(0x0079, 0x0011);
        assert_eq!(layout.describe(), "gamepad, 2 axis(es), 10 button(s), mapped as DragonRise SNES-style pad");
        let mut pad = Pad::new(layout);
        // At rest: the cross reads 0 (dead zone), nothing pressed.
        let rest = [0x01, 0x7F, 0x7F, 0x7F, 0x7F, 0x0F, 0x00, 0x00];
        assert_eq!(pad.update(&rest), vec![PadEvent::Axis(USAGE_X, 0), PadEvent::Axis(USAGE_Y, 0)]);
        // Cross left: the left stick X and the D-pad.
        let events = pad.update(&[0x01, 0x7F, 0x7F, 0x00, 0x7F, 0x0F, 0x00, 0x00]);
        assert_eq!(events, vec![PadEvent::Axis(USAGE_X, -32767), PadEvent::Button(DPAD_LEFT, true)]);
        // Cross up (byte 4 = 0): Y up is positive in orbclient.
        let events = pad.update(&[0x01, 0x7F, 0x7F, 0x7F, 0x00, 0x0F, 0x00, 0x00]);
        assert_eq!(
            events,
            vec![
                PadEvent::Axis(USAGE_X, 0),
                PadEvent::Axis(USAGE_Y, 32767),
                PadEvent::Button(DPAD_UP, true),
                PadEvent::Button(DPAD_LEFT, false),
            ]
        );
        pad.update(&rest);
        // HID button 1 (the pad's X) is X; button 2 (A) is A; 9 and 10
        // (Select, Start) are BACK and START.
        assert_eq!(pad.update(&[0x01, 0x7F, 0x7F, 0x7F, 0x7F, 0x1F, 0x00, 0x00]), vec![PadEvent::Button(X, true)]);
        assert_eq!(pad.update(&[0x01, 0x7F, 0x7F, 0x7F, 0x7F, 0x2F, 0x00, 0x00]), vec![PadEvent::Button(A, true), PadEvent::Button(X, false)]);
        assert_eq!(
            pad.update(&[0x01, 0x7F, 0x7F, 0x7F, 0x7F, 0x0F, 0x30, 0x00]),
            vec![PadEvent::Button(A, false), PadEvent::Button(BACK, true), PadEvent::Button(START, true)]
        );
        // Another pad: no quirk.
        assert!(PadLayout::parse(DRAGONRISE).unwrap().with_quirks(0x0079, 0x0006).quirk.is_none());
    }

    #[test]
    fn hat_pad() {
        let mut pad = Pad::new(PadLayout::parse(HAT_PAD).unwrap());
        assert_eq!(pad.layout.describe(), "gamepad, 4 axis(es), 11 button(s), hat");
        // Another report ID: ignored.
        assert!(pad.update(&[2, 0, 0, 0, 0, 0x08, 0, 0]).is_empty());
        // Centred, hat null (8).
        let events = pad.update(&[1, 0, 0, 0, 0, 0x08, 0, 0]);
        assert_eq!(events.len(), 4);
        // Hat right-down (3): right and down. Left stick fully up: up too.
        let events = pad.update(&[1, 0, 0x81, 0, 0, 0x03, 0, 0]);
        assert_eq!(
            events,
            vec![
                PadEvent::Axis(0x31, 32767),
                PadEvent::Button(DPAD_UP, true),
                PadEvent::Button(DPAD_DOWN, true),
                PadEvent::Button(DPAD_RIGHT, true),
            ]
        );
        // Button 12 is beyond GUIDE and ignored; button 8 is START.
        assert_eq!(pad.update(&[1, 0, 0x81, 0, 0, 0x03, 0x88, 0]), vec![PadEvent::Button(8, true)]);
    }

    #[test]
    fn cut_off_descriptor() {
        assert!(items(&DRAGONRISE[..3]).is_none());
    }
}
