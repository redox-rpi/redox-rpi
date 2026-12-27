//! usbmountd: mount USB sticks.
//!
//!     usbmountd              watch for USB disks and mount their FAT partitions
//!     usbmountd eject usb0   unmount /scheme/usb0 and the stick's other
//!                            partitions, so the stick can be removed
//!     usbmountd list         the mounted sticks
//!
//! dwc2d serves a stick as the disk scheme `disk.usb-dwc2+<ports>-scsi`
//! (#25), with `0` for the whole stick and `0p0`, `0p1`, ... for its
//! partitions. A card reader has one such disk per slot with a card, `1`,
//! `1p0`, ... in the same scheme (#52). Once a second usbmountd looks at
//! `/scheme`: for each new disk (a LUN) it starts `fatfsd <partition> usbN`
//! for each FAT partition (or for the whole disk if it has a FAT filesystem
//! and no partition table), with the lowest free N. The small EFI partition
//! that macOS puts on a GPT stick is left out. When the disk goes away
//! (stick unplugged, card taken out) it stops that fatfsd (SIGTERM). A disk
//! that went away and came back between two looks (a restart of the USB
//! controller) is mounted again: its fatfsd then ends with status 2.
//!
//! `eject` sends the fatfsd of each partition SIGTERM: it marks the volume
//! clean, has the stick write out its cache and ends; `eject` waits for that. The stick is not
//! mounted again until it is unplugged and plugged in again.
//!
//! The process ID of each fatfsd and its disk are in `/tmp/usbmount/usbN.pid`,
//! removed when fatfsd has ended; if it could not unmount, `usbN.failed`
//! says so.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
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

/// Disks are read in whole blocks of this size.
fn block_size(file: &File) -> usize {
    match file.metadata().map(|m| m.blksize()) {
        Ok(n) if (512..=65536).contains(&n) && n.is_power_of_two() => n as usize,
        _ => 512,
    }
}

/// The type of an EFI system partition: in a GPT, the GUID as it is on the
/// disk (C12A7328-F81F-11D2-BA4B-00A0C93EC93B), and in an MBR.
const EFI_GUID: [u8; 16] =
    [0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B];
const EFI_MBR: u8 = 0xEF;

/// Which partitions of `disk` are EFI system partitions. The numbers are
/// those of driver-block: it counts the used entries.
fn efi_partitions<D: Read + Seek>(disk: &mut D, block: usize) -> Option<Vec<usize>> {
    let mut head = vec![0; 2 * block];
    disk.seek(SeekFrom::Start(0)).ok()?;
    disk.read_exact(&mut head).ok()?;
    let gpt = &head[block..];
    let u32_at = |at: usize| u32::from_le_bytes(gpt[at..at + 4].try_into().unwrap()) as usize;
    let efi: Vec<bool> = if gpt.starts_with(b"EFI PART") {
        let start = u64::from_le_bytes(gpt[72..80].try_into().unwrap()).checked_mul(block as u64)?;
        let (count, size) = (u32_at(80), u32_at(84));
        if count > 1024 || !(128..=4096).contains(&size) {
            return None;
        }
        let mut entries = vec![0; (count * size).next_multiple_of(block)];
        disk.seek(SeekFrom::Start(start)).ok()?;
        disk.read_exact(&mut entries).ok()?;
        let entries = entries.chunks_exact(size).take(count);
        entries.filter(|e| e[..16] != [0; 16]).map(|e| e[..16] == EFI_GUID).collect()
    } else {
        let entries = head[446..510].chunks_exact(16);
        entries.filter(|e| e[0] & 0x7F == 0 && e[12..16] != [0; 4]).map(|e| e[4] == EFI_MBR).collect()
    };
    Some(efi.iter().enumerate().filter(|(_, efi)| **efi).map(|(n, _)| n).collect())
}

/// What the first block of `path` holds.
fn kind(path: &str) -> Kind {
    let Ok(mut file) = File::open(path) else { return Kind::Other };
    let size = block_size(&file);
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
    let mut fat = Vec::new();
    for part in parts {
        let path = format!("/scheme/{scheme}/{part}");
        match kind(&path) {
            Kind::Fat => fat.push((part, path, "FAT")),
            // exFAT is served read only (#1422).
            Kind::ExFat => fat.push((part, path, "exFAT, read only")),
            Kind::Other => {}
        }
    }
    if fat.len() > 1 {
        // The whole disk can only be read while no partition is mounted.
        let efi = File::open(format!("/scheme/{disk}"))
            .ok()
            .and_then(|mut file| {
                let block = block_size(&file);
                efi_partitions(&mut file, block)
            })
            .unwrap_or_default();
        let is_efi = |part: &str| part.split_once('p').and_then(|(_, n)| n.parse().ok()).is_some_and(|n| efi.contains(&n));
        // Nothing but EFI partitions: then that is what the stick is for.
        if !fat.iter().all(|(part, _, _)| is_efi(part)) {
            fat.retain(|(part, path, _)| {
                if is_efi(part) {
                    println!("usbmountd: {path}: EFI partition, not mounted");
                }
                !is_efi(part)
            });
        }
    }
    for (_, path, what) in fat {
        let name = free_name(mounts, present);
        match Command::new("fatfsd").arg(&path).arg(&name).spawn() {
            Ok(child) => {
                println!("usbmountd: {path} ({what}) on /scheme/{name}");
                let _ = fs::remove_file(failed_file(&name));
                let _ = fs::write(pid_file(&name), format!("{}\n{disk}\n", child.id()));
                mounts.push(Mount { name, disk: disk.to_string(), child });
            }
            Err(err) => println!("usbmountd: fatfsd {path} {name}: {err}"),
        }
    }
}

fn daemon() -> ! {
    // /tmp can be on the card: after a power cut the files of the last boot
    // are still there, with the IDs of processes that are others now.
    let _ = fs::remove_dir_all(STATE_DIR);
    if let Err(err) = fs::create_dir_all(STATE_DIR) {
        println!("usbmountd: {STATE_DIR}: {err}");
    }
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

/// The mounted sticks: name, process ID of the fatfsd, disk.
fn mounted() -> Vec<(String, libc::pid_t, String)> {
    let Ok(dir) = fs::read_dir(STATE_DIR) else { return Vec::new() };
    let mut mounts: Vec<_> = dir
        .filter_map(|e| {
            let name = e.ok()?.file_name().to_str()?.strip_suffix(".pid")?.to_string();
            let text = fs::read_to_string(pid_file(&name)).ok()?;
            let (pid, disk) = text.trim().split_once('\n')?;
            Some((name, pid.parse().ok()?, disk.to_string()))
        })
        .collect();
    mounts.sort();
    mounts
}

/// Unmounts `name` and what else of the same disk is mounted: the stick can
/// be removed only when nothing of it is in use.
fn eject(name: &str) -> i32 {
    let mut mounts = mounted();
    let Some(disk) = mounts.iter().find(|m| m.0 == name).map(|m| m.2.clone()) else {
        eprintln!("usbmountd: {name} is not mounted");
        return 1;
    };
    mounts.retain(|m| m.2 == disk);
    let names = |mounts: &[(String, libc::pid_t, String)]| {
        mounts.iter().map(|m| m.0.as_str()).collect::<Vec<_>>().join(", ")
    };
    let start = Instant::now();
    let mut left = mounts.clone();
    loop {
        // The daemon removes the PID file once fatfsd has ended.
        left.retain(|(name, ..)| fs::metadata(pid_file(name)).is_ok());
        if left.is_empty() {
            break;
        }
        if start.elapsed() > EJECT_TIMEOUT {
            let left = names(&left);
            eprintln!("usbmountd: {left} still in use after {} s, do not remove the stick", EJECT_TIMEOUT.as_secs());
            return 1;
        }
        for (name, pid, _) in &left {
            // ESRCH: ended since the look at its PID file.
            let denied = !terminate(*pid)
                && std::io::Error::last_os_error().kind() == std::io::ErrorKind::PermissionDenied;
            if denied {
                eprintln!("usbmountd: only root may eject {name}: sudo usbmountd eject {name}");
                return 1;
            }
        }
        sleep(Duration::from_millis(200));
    }
    let mut failed = false;
    for (name, ..) in &mounts {
        if let Ok(status) = fs::read_to_string(failed_file(name)) {
            eprintln!("usbmountd: {name}: not unmounted cleanly ({})", status.trim());
            failed = true;
        }
    }
    if failed {
        return 1;
    }
    println!("usbmountd: {} unmounted, the stick can be removed", names(&mounts));
    0
}

fn list() -> i32 {
    for (name, _, disk) in mounted() {
        println!("/scheme/{name}  {disk}");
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A GPT as macOS makes it, with an unused entry before the EFI
    /// partition, for both block sizes.
    #[test]
    fn efi_partition_of_a_gpt() {
        for block in [512, 4096] {
            let mut disk = vec![0; 2 * block + 128 * 128];
            disk[block..block + 8].copy_from_slice(b"EFI PART");
            disk[block + 72] = 2;
            disk[block + 80] = 128;
            disk[block + 84] = 128;
            let entry = 2 * block + 128;
            disk[entry..entry + 16].copy_from_slice(&EFI_GUID);
            disk[entry + 128..entry + 144].fill(0xA2);
            assert_eq!(efi_partitions(&mut Cursor::new(&disk), block), Some(vec![0]));
            disk[block + 84] = 0;
            assert_eq!(efi_partitions(&mut Cursor::new(&disk), block), None);
        }
    }

    #[test]
    fn efi_partition_of_an_mbr() {
        let mut disk = vec![0; 1024];
        for (n, kind) in [(0, 0x0C), (2, EFI_MBR)] {
            disk[446 + 16 * n + 4] = kind;
            disk[446 + 16 * n + 12] = 1;
        }
        assert_eq!(efi_partitions(&mut Cursor::new(&disk), 512), Some(vec![1]));
        assert_eq!(efi_partitions(&mut Cursor::new(&disk[..512]), 512), None);
    }
}
