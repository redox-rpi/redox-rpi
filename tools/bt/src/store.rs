//! The paired devices and their keys, in a file only root can read.
//!
//! One line per device after the version line:
//! `<address kind> <address> <key> <identity key or -> <passkey 0|1> <appearance> <class> <name>`,
//! numbers and names in hex. Nothing here implements `Debug` or prints a
//! line: the keys must not get into a log.
//!
//! Address kind 0 and 1 are LE (public, random) with the long term key;
//! [`BREDR`] is a classic device with its link key, its class of device,
//! and "passkey" 1 if the user compared the numbers (#1497 step 3). Version
//! 1 files (no class) are read, and written back as version 2.

use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::rules::{class_name, kind_name};

const VERSION: &str = "redox-rpi bluetooth 2";
const VERSION_1: &str = "redox-rpi bluetooth 1";
/// The address kind of a classic (BR/EDR) device.
pub const BREDR: u8 = 2;

#[derive(Clone, PartialEq)]
pub struct Device {
    pub kind: u8,
    pub address: [u8; 6],
    pub ltk: [u8; 16],
    pub irk: Option<[u8; 16]>,
    /// Paired with a passkey; without one it may not type.
    pub passkey: bool,
    pub appearance: u16,
    /// Class of device, for a classic one.
    pub class: u32,
    pub name: String,
}

impl Device {
    pub fn classic(&self) -> bool {
        self.kind == BREDR
    }
}

/// `/scheme/data` if the image has a data partition, else `/etc`.
pub fn default_path() -> PathBuf {
    let data = Path::new("/scheme/data");
    if data.is_dir() { data.join("bluetooth/devices") } else { "/etc/bluetooth/devices".into() }
}

fn bad(text: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, text)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

fn line(device: &Device) -> String {
    let irk = device.irk.map_or("-".into(), |irk| hex(&irk));
    let name = if device.name.is_empty() { "-".into() } else { hex(device.name.as_bytes()) };
    format!(
        "{} {} {} {irk} {} {:04x} {:06x} {name}\n",
        device.kind,
        hex(&device.address),
        hex(&device.ltk),
        u8::from(device.passkey),
        device.appearance,
        device.class
    )
}

fn parse(line: &str, version: u8) -> Option<Device> {
    let words: Vec<&str> = line.split(' ').collect();
    let (kind, address, ltk, irk, passkey, appearance, class, name) = match (version, &words[..]) {
        (1, [kind, address, ltk, irk, passkey, appearance, name]) => (*kind, *address, *ltk, *irk, *passkey, *appearance, "0", *name),
        (2, [kind, address, ltk, irk, passkey, appearance, class, name]) => (*kind, *address, *ltk, *irk, *passkey, *appearance, *class, *name),
        _ => return None,
    };
    Some(Device {
        kind: kind.parse().ok()?,
        address: unhex(address)?.try_into().ok()?,
        ltk: unhex(ltk)?.try_into().ok()?,
        irk: if irk == "-" { None } else { Some(unhex(irk)?.try_into().ok()?) },
        passkey: match passkey { "1" => true, "0" => false, _ => return None },
        appearance: u16::from_str_radix(appearance, 16).ok()?,
        class: u32::from_str_radix(class, 16).ok().filter(|class| *class <= 0xff_ffff)?,
        name: if name == "-" { String::new() } else { String::from_utf8(unhex(name)?).ok()? },
    })
}

/// The stored devices; none if there is no file. An error if others can
/// read the file, or if any line is wrong: a half-read list would be written
/// back without the rest.
pub fn load(path: &Path) -> io::Result<Vec<Device>> {
    let mut file = match File::open(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        file => file?,
    };
    if file.metadata()?.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::new(ErrorKind::PermissionDenied, "the key file is open to other users"));
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let mut lines = text.lines();
    let version = match lines.next() {
        Some(VERSION) => 2,
        Some(VERSION_1) => 1,
        _ => return Err(bad("the key file has another version")),
    };
    lines.map(|line| parse(line, version).ok_or_else(|| bad("the key file is damaged"))).collect()
}

/// Replaces the file: a new one, synced, then renamed over the old one.
pub fn save(path: &Path, devices: &[Device]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| bad("no directory"))?;
    if !dir.is_dir() {
        DirBuilder::new().mode(0o700).create(dir)?;
    }
    let new = path.with_extension("new");
    match fs::remove_file(&new) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let text = devices.iter().fold(format!("{VERSION}\n"), |text, device| text + &line(device));
    let mut file = File::options().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&new, path)
}

/// What is kept at most; the chip remembers about as many.
pub const MAX_DEVICES: usize = 8;

/// A line per device, without its address and keys.
pub fn lines(devices: &[Device], connected: impl Fn(&Device) -> bool) -> Vec<String> {
    let line = |(i, d): (usize, &Device)| {
        let (kind, how) = match (d.classic(), d.passkey) {
            (true, true) => (class_name(d.class), "classic, numbers compared"),
            (true, false) => (class_name(d.class), "classic"),
            (false, true) => (kind_name(d.appearance), "passkey"),
            (false, false) => (kind_name(d.appearance), "no passkey"),
        };
        let now = if connected(d) { ", connected" } else { "" };
        format!("{} {kind} {} ({how}{now})", i + 1, d.name)
    };
    devices.iter().enumerate().map(line).collect()
}

/// One line of `/scheme/bt/devices` (#1497 decision 4): number, `classic`
/// or `le`, `connected`, `disconnected` or `held` (disconnected on request),
/// `audio` if the sound plays there else `-`, the kind as one word, and the
/// name as the rest of the line. No address, no key.
pub fn api_line(number: usize, d: &Device, state: &str, audio: bool) -> String {
    let kind = if d.classic() { class_name(d.class) } else { kind_name(d.appearance) }.replace(' ', "-");
    let name: String = d.name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let transport = if d.classic() { "classic" } else { "le" };
    format!("{number} {transport} {state} {} {kind} {name}", if audio { "audio" } else { "-" })
}

/// The list without the device with this number.
pub fn without(devices: &[Device], number: usize) -> Result<Vec<Device>, String> {
    if !(1..=devices.len()).contains(&number) {
        return Err("there is no paired device with this number".into());
    }
    let mut devices = devices.to_vec();
    devices.remove(number - 1);
    Ok(devices)
}

/// Adds a device, in place of an older entry with the same address.
pub fn add(devices: &mut Vec<Device>, device: Device) {
    devices.retain(|old| (old.kind, old.address) != (device.kind, device.address));
    devices.push(device);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_lines() {
        let d = Device { kind: BREDR, address: [1; 6], ltk: [0; 16], irk: None, passkey: false, appearance: 0, class: 0x240418, name: "Test\nheadset".into() };
        assert_eq!(api_line(2, &d, "connected", true), "2 classic connected audio headphones Test headset");
        let k = Device { kind: 0, address: [2; 6], ltk: [0; 16], irk: None, passkey: true, appearance: 0x03c1, class: 0, name: "Kb".into() };
        assert!(api_line(1, &k, "held", false).starts_with("1 le held - "));
    }

    fn device(last: u8, name: &str) -> Device {
        Device { kind: 1, address: [1, 2, 3, 4, 5, last], ltk: [0xab; 16], irk: (last > 1).then_some([7; 16]), passkey: last == 1, appearance: 0x3c1, class: 0, name: name.into() }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bt-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn comes_back_the_same_and_private() {
        let dir = folder("same");
        let path = dir.join("devices");
        assert!(load(&path).unwrap().is_empty());
        let devices = vec![device(1, "Tast atur ä"), device(2, "")];
        save(&path, &devices).unwrap();
        assert!(load(&path).unwrap() == devices);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        // A leftover of an earlier try is no obstacle.
        fs::write(path.with_extension("new"), "x").unwrap();
        save(&path, &devices[..1]).unwrap();
        assert!(load(&path).unwrap() == devices[..1]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_an_open_or_damaged_file() {
        let dir = folder("bad");
        let path = dir.join("devices");
        save(&path, &[device(1, "a")]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        for wrong in [text.replace(" 1 03c1", " 2 03c1"), text[..text.len() - 6].into(), text.replace("bluetooth 2", "bluetooth 3"), text.replace(" 000000 ", " 1000000 "), String::new(), text.clone() + "\n"] {
            fs::write(&path, wrong).unwrap();
            assert!(load(&path).is_err());
        }
        fs::write(&path, &text).unwrap();
        assert!(load(&path).is_ok());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_version_1_and_classic_devices() {
        let dir = folder("v1");
        let path = dir.join("devices");
        save(&path, &[device(1, "a")]).unwrap();
        let text = fs::read_to_string(&path).unwrap().replace("bluetooth 2", "bluetooth 1").replace(" 000000 ", " ");
        fs::write(&path, text).unwrap();
        assert!(load(&path).unwrap() == [device(1, "a")]);
        let headphones = Device { kind: BREDR, class: 0x240418, appearance: 0, irk: None, passkey: false, ..device(9, "Kopfhörer") };
        save(&path, &[device(1, "a"), headphones.clone()]).unwrap();
        let back = load(&path).unwrap();
        assert!(back[1] == headphones && back[1].classic() && !back[0].classic());
        assert_eq!(lines(&back, |d| d.classic())[1], "2 headphones Kopfhörer (classic, connected)");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_list() {
        let devices = [device(1, "a"), device(2, "b")];
        assert_eq!(lines(&devices, |d| d.name == "b"), ["1 keyboard a (passkey)", "2 keyboard b (no passkey, connected)"]);
        assert!(without(&devices, 0).is_err() && without(&devices, 3).is_err());
        assert!(without(&devices, 1).unwrap() == devices[1..]);
    }

    #[test]
    fn a_device_is_stored_once() {
        let mut devices = vec![device(1, "old"), device(2, "other")];
        add(&mut devices, device(1, "new"));
        assert_eq!(devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["other", "new"]);
    }
}
