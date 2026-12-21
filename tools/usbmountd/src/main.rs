//! usbmountd: mount USB sticks.
//!
//!     usbmountd              watch for USB disks and mount their FAT partitions
//!     usbmountd eject usb0   unmount /scheme/usb0, so the stick can be removed
//!     usbmountd list         the mounted sticks
//!
//! dwc2d serves a stick as the disk scheme `disk.usb-dwc2+<ports>-scsi`
//! (#25), with `0` for the whole stick and `0p0`, `0p1`, ... for its
//! partitions. A card reader has one such disk per slot with a card, `1`,
//! `1p0`, ... in the same scheme (#52). Once a second usbmountd looks at
//! `/scheme`: for each new disk (a LUN) it starts `fatfsd <partition> usbN`
//! for each FAT partition (or for the whole disk if it has a FAT filesystem
//! and no partition table), with the lowest free N. When the disk goes away
//! (stick unplugged, card taken out) it stops that fatfsd (SIGTERM). A disk
//! that went away and came back between two looks (a restart of the USB
//! controller) is mounted again: its fatfsd then ends with status 2.
//!
//! `eject` sends fatfsd SIGTERM: it marks the volume clean, has the stick
//! write out its cache and ends; `eject` waits for that. The stick is not
//! mounted again until it is unplugged and plugged in again.
//!
//! The process IDs of the fatfsd instances are in `/tmp/usbmount/usbN.pid`,
//! removed when fatfsd has ended; if it could not unmount, `usbN.failed`
//! says so.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::process::{self, Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

const STATE_DIR: &str = "/tmp/usbmount";
const POLL: Duration = Duration::from_secs(1);
const EJECT_TIMEOUT: Duration = Duration::from_secs(20);
/// fatfsd's exit status when its disk went away.
const FATFSD_GONE: i32 = 2;

struct Mount {
    name: String,
    /// `<scheme>/<lun>`.
    disk: String,
    child: Child,
}

#[derive(PartialEq)]
enum Kind {
    Fat,
    ExFat,
    Other,
}

/// The names in `/scheme`.
fn schemes() -> BTreeSet<String> {
    fs::read_dir("/scheme")
        .map(|dir| dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

/// The disks (LUNs) of a USB disk scheme, as `<scheme>/<lun>`, with their
/// partitions in order, or the whole disk if it has none. An empty card
/// reader slot has no entry.
fn luns(scheme: &str) -> BTreeMap<String, Vec<String>> {
    let names: Vec<String> = match fs::read_dir(format!("/scheme/{scheme}")) {
        Ok(dir) => dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        Err(_) => return BTreeMap::new(),
    };
    let mut luns: BTreeMap<u32, Vec<(u32, String)>> = BTreeMap::new();
    for name in &names {
        let (lun, part) = match name.split_once('p') {
            Some((lun, part)) => (lun.parse().ok(), part.parse().ok()),
            None => (name.parse().ok(), None),
        };
        let Some(lun) = lun else { continue };
        let parts = luns.entry(lun).or_default();
        if let Some(part) = part {
            parts.push((part, name.clone()));
        }
    }
    luns.into_iter()
        .map(|(lun, mut parts)| {
            parts.sort();
            let parts = if parts.is_empty() { vec![lun.to_string()] } else { parts.into_iter().map(|(_, n)| n).collect() };
            (format!("{scheme}/{lun}"), parts)
        })
        .collect()
}

/// What the first block of `path` holds. The disk is read in whole blocks.
fn kind(path: &str) -> Kind {
    let Ok(mut file) = File::open(path) else { return Kind::Other };
    let size = match file.metadata().map(|m| m.blksize()) {
        Ok(n) if (512..=65536).contains(&n) && n.is_power_of_two() => n as usize,
        _ => 512,
    };
    let mut b = vec![0; size];
    if file.read_exact(&mut b).is_err() || b[510] != 0x55 || b[511] != 0xAA {
        return Kind::Other;
    }
    if &b[3..11] == b"EXFAT   " {
        return Kind::ExFat;
    }
    let bytes_per_sector = u16::from_le_bytes([b[11], b[12]]);
    let sectors_per_cluster = b[13];
    let reserved = u16::from_le_bytes([b[14], b[15]]);
    let fats = b[16];
    let sane = matches!(bytes_per_sector, 512 | 1024 | 2048 | 4096)
        && sectors_per_cluster.is_power_of_two()
        && reserved > 0
        && (1..=2).contains(&fats);
    if sane {
        Kind::Fat
    } else {
        Kind::Other
    }
}

fn pid_file(name: &str) -> String {
    format!("{STATE_DIR}/{name}.pid")
}

fn failed_file(name: &str) -> String {
    format!("{STATE_DIR}/{name}.failed")
}

/// Asks the fatfsd `pid` to unmount.
fn terminate(pid: libc::pid_t) -> bool {
    // SAFETY: kill has no memory effects here.
    unsafe { libc::kill(pid, libc::SIGTERM) == 0 }
}

/// The disk a partition belongs to is `<scheme>/<lun>`.
fn scheme_of(disk: &str) -> &str {
    disk.rsplit_once('/').map_or(disk, |(scheme, _)| scheme)
}

fn free_name(mounts: &[Mount], present: &BTreeSet<String>) -> String {
    (0..)
        .map(|n| format!("usb{n}"))
        .find(|name| !present.contains(name) && !mounts.iter().any(|m| &m.name == name))
        .unwrap()
}

fn mount_new(disk: &str, parts: &[String], mounts: &mut Vec<Mount>, present: &BTreeSet<String>) {
    let scheme = scheme_of(disk);
    for part in parts {
        let path = format!("/scheme/{scheme}/{part}");
        match kind(&path) {
            Kind::Fat => {}
            Kind::ExFat => {
                println!("usbmountd: {path}: exFAT is not supported, only FAT12/16/32");
                continue;
            }
            Kind::Other => continue,
        }
        let name = free_name(mounts, present);
        match Command::new("fatfsd").arg(&path).arg(&name).spawn() {
            Ok(child) => {
                println!("usbmountd: {path} (FAT) on /scheme/{name}");
                let _ = fs::remove_file(failed_file(&name));
                let _ = fs::write(pid_file(&name), format!("{}\n", child.id()));
                mounts.push(Mount { name, disk: disk.to_string(), child });
            }
            Err(err) => println!("usbmountd: fatfsd {path} {name}: {err}"),
        }
    }
}

fn daemon() -> ! {
    let _ = fs::create_dir_all(STATE_DIR);
    let mut mounts: Vec<Mount> = Vec::new();
    // USB disks seen: mounted, ejected or without FAT. A disk leaves the set
    // when it goes away, so plugging it in again mounts it again.
    let mut seen: BTreeSet<String> = BTreeSet::new();
    // Disks seen once: mounted in the next round if still there with the
    // same partitions, so a partition table being read is not missed.
    let mut new: BTreeMap<String, Vec<String>> = BTreeMap::new();
    println!("usbmountd: watching for USB disks");
    loop {
        let present = schemes();
        // Listing /scheme can miss a name while another scheme registers
        // (#79): a scheme is gone only if it cannot be looked at directly
        // either.
        let there = |scheme: &str| present.contains(scheme) || fs::metadata(format!("/scheme/{scheme}")).is_ok();
        let gone = |disk: &str| !there(scheme_of(disk));

        for m in mounts.iter().filter(|m| gone(&m.disk)) {
            println!("usbmountd: {} went away, stopping /scheme/{}", m.disk, m.name);
            // Sent again each round, in case fatfsd was not waiting yet.
            terminate(m.child.id() as libc::pid_t);
        }
        mounts.retain_mut(|m| match m.child.try_wait() {
            Ok(Some(status)) => {
                println!("usbmountd: /scheme/{} ended ({status})", m.name);
                if !status.success() {
                    let _ = fs::write(failed_file(&m.name), format!("{status}\n"));
                }
                if status.code() == Some(FATFSD_GONE) {
                    seen.remove(&m.disk);
                }
                let _ = fs::remove_file(pid_file(&m.name));
                false
            }
            _ => true,
        });
        seen.retain(|d| !gone(d));

        // Only disks not seen yet are opened: an idle round is one listing
        // of /scheme.
        let last = std::mem::take(&mut new);
        for scheme in present.iter().filter(|n| n.starts_with("disk.usb")) {
            if seen.iter().any(|d| scheme_of(d) == scheme) {
                continue;
            }
            for (disk, parts) in luns(scheme) {
                if last.get(&disk) == Some(&parts) {
                    mount_new(&disk, &parts, &mut mounts, &present);
                    seen.insert(disk);
                } else {
                    new.insert(disk, parts);
                }
            }
        }
        sleep(POLL);
    }
}

fn eject(name: &str) -> i32 {
    let pid: libc::pid_t = match fs::read_to_string(pid_file(name)).ok().and_then(|s| s.trim().parse().ok()) {
        Some(pid) => pid,
        None => {
            eprintln!("usbmountd: {name} is not mounted");
            return 1;
        }
    };
    let start = Instant::now();
    // The daemon removes the PID file once fatfsd has ended.
    while fs::metadata(pid_file(name)).is_ok() {
        if start.elapsed() > EJECT_TIMEOUT {
            eprintln!("usbmountd: {name} is still in use after {} s, do not remove the stick", EJECT_TIMEOUT.as_secs());
            return 1;
        }
        terminate(pid);
        sleep(Duration::from_millis(200));
    }
    if let Ok(status) = fs::read_to_string(failed_file(name)) {
        eprintln!("usbmountd: {name}: not unmounted cleanly ({})", status.trim());
        return 1;
    }
    println!("usbmountd: {name} unmounted, the stick can be removed");
    0
}

fn list() -> i32 {
    let mut names: Vec<String> = fs::read_dir(STATE_DIR)
        .map(|dir| {
            dir.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".pid").map(String::from))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for name in names {
        println!("/scheme/{name}");
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => daemon(),
        ["eject", name] => eject(name.trim_start_matches("/scheme/")),
        ["list"] => list(),
        _ => {
            eprintln!("usage: usbmountd | usbmountd eject usbN | usbmountd list");
            1
        }
    };
    process::exit(code);
}
