//! The paired devices and their keys, in a file only root can read.
//!
//! One line per device after the version line:
//! `<address kind> <address> <key> <identity key or -> <passkey 0|1> <appearance> <name> <older>`,
//! numbers and names in hex. `<older>` is `-`, or for the pairing of Bluetooth
//! 4.0 and 4.1 the two values the device finds its key by (EDIV and Rand).
//! Version 1 of the file had no `<older>`; it is read too, and written as
//! version 2 at the next change. Nothing here implements `Debug` or prints a
//! line: the keys must not get into a log.

use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::rules::kind_name;

const VERSION: &str = "redox-rpi bluetooth 2";
const VERSION_1: &str = "redox-rpi bluetooth 1";

#[derive(Clone, PartialEq)]
pub struct Device {
    pub kind: u8,
    pub address: [u8; 6],
    pub ltk: [u8; 16],
    pub irk: Option<[u8; 16]>,
    /// Paired with a passkey. Without one it never types; only pairing it
    /// again with a passkey changes that.
    pub passkey: bool,
    pub appearance: u16,
    pub name: String,
    /// EDIV and Rand, if this is the pairing of Bluetooth 4.0 and 4.1.
    pub older: Option<(u16, [u8; 8])>,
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
    let older = device.older.map_or("-".into(), |(ediv, rand)| format!("{ediv:04x}{}", hex(&rand)));
    format!("{} {} {} {irk} {} {:04x} {name} {older}\n", device.kind, hex(&device.address), hex(&device.ltk), u8::from(device.passkey), device.appearance)
}

fn parse(line: &str) -> Option<Device> {
    let words: Vec<&str> = line.split(' ').collect();
    let [kind, address, ltk, irk, passkey, appearance, name, older] = words[..] else { return None };
    Some(Device {
        kind: kind.parse().ok()?,
        address: unhex(address)?.try_into().ok()?,
        ltk: unhex(ltk)?.try_into().ok()?,
        irk: if irk == "-" { None } else { Some(unhex(irk)?.try_into().ok()?) },
        passkey: match passkey { "1" => true, "0" => false, _ => return None },
        appearance: u16::from_str_radix(appearance, 16).ok()?,
        name: if name == "-" { String::new() } else { String::from_utf8(unhex(name)?).ok()? },
        older: if older == "-" {
            None
        } else {
            let [high, low, rand @ ..] = <[u8; 10]>::try_from(unhex(older)?).ok()?;
            Some((u16::from_be_bytes([high, low]), rand))
        },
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
    let add = match lines.next() {
        Some(VERSION) => "",
        Some(VERSION_1) => " -",
        _ => return Err(bad("the key file has another version")),
    };
    lines.map(|line| parse(&format!("{line}{add}")).ok_or_else(|| bad("the key file is damaged"))).collect()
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
        let how = if d.passkey { "passkey" } else { "no passkey, cannot type" };
        let older = if d.older.is_some() { ", older pairing" } else { "" };
        let now = if connected(d) { ", connected" } else { "" };
        format!("{} {} {} ({how}{older}{now})", i + 1, kind_name(d.appearance), d.name)
    };
    devices.iter().enumerate().map(line).collect()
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

    fn device(last: u8, name: &str) -> Device {
        Device { kind: 1, address: [1, 2, 3, 4, 5, last], ltk: [0xab; 16], irk: (last > 1).then_some([7; 16]), passkey: last == 1, appearance: 0x3c1, name: name.into(), older: (last > 2).then_some((0x0102, [3, 4, 5, 6, 7, 8, 9, 10])) }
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
        let devices = vec![device(1, "Tast atur ä"), device(2, ""), device(3, "older")];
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
        for wrong in [text.replace(" 1 03c1", " 2 03c1"), text[..text.len() - 6].into(), text.replace("bluetooth 2", "bluetooth 3"), text.replace("bluetooth 2", "bluetooth 1"), text.replace(" -\n", " 0102\n"), String::new(), text.clone() + "\n"] {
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
    fn a_file_of_version_1() {
        let dir = folder("version1");
        let path = dir.join("devices");
        save(&path, &[device(1, "a"), device(2, "")]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("bluetooth 2", "bluetooth 1").replace(" -\n", "\n")).unwrap();
        let devices = load(&path).unwrap();
        assert!(devices == [device(1, "a"), device(2, "")]);
        save(&path, &devices).unwrap();
        assert!(fs::read_to_string(&path).unwrap() == text);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_list() {
        assert_eq!(lines(&[device(3, "c")], |_| true), ["1 keyboard c (no passkey, cannot type, older pairing, connected)"]);
        let devices = [device(1, "a"), device(2, "b")];
        assert_eq!(lines(&devices, |d| d.name == "b"), ["1 keyboard a (passkey)", "2 keyboard b (no passkey, cannot type, connected)"]);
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
