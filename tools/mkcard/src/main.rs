//! mkcard: write an SD card image for the Raspberry Pi (#989).
//!
//! Usage:
//!   mkcard <image> --boot <dir> [--boot-size <MiB>] [--size <MiB>]
//!          [--label <name>] [--part <file>[:<MiB>] | --redoxfs <MiB>|rest[:<uuid>]]...
//!
//! Writes into <image> (created if missing, grown if smaller):
//! - an MBR partition table (the Pi 3 boot ROM reads MBR only);
//! - partition 1: a FAT boot partition from 1 MiB to --boot-size (default
//!   64 MiB), FAT32 from 48 MiB up and FAT16 below, as
//!   scripts/make-sdcard.sh makes it, holding every file and folder of
//!   <dir> (firmware, config.txt, cmdline.txt, kernel8.img, initramfs, ...);
//! - then one partition per --part or --redoxfs, in the order given:
//!   --part <file>[:<MiB>]  a filesystem image copied in (a RedoxFS root
//!                          from scripts/build-image.sh, say); the partition
//!                          has the file's size rounded up to whole MiB, or
//!                          <MiB>
//!   --redoxfs <MiB>|rest[:<uuid>]
//!                          an empty RedoxFS, with this UUID if given (the
//!                          data partition of make-sdcard.sh has
//!                          7265646f-7872-7069-2d64-617461000001); "rest"
//!                          (last partition only) takes the rest of the image
//!
//! The image is --size MiB, or the size of an existing file if that is
//! larger, or just big enough for the partitions. Everything outside the
//! partitions is left as it was. Runs on Redox and on Linux; on Redox it
//! writes image files (writing a card directly needs block-sized writes).

mod fatfix;
mod table;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::process::exit;
use std::time::{SystemTime, UNIX_EPOCH};

use fatfs::{FatType, FileSystem, FormatVolumeOptions, FsOptions};
use table::{Kind, Partition, MIB, SECTOR};

enum Content {
    Boot,
    Copy(String),
    RedoxFs(Option<[u8; 16]>),
}

struct Spec {
    content: Content,
    mib: Option<u64>, // None: the rest of the image
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("mkcard: {msg}");
    exit(1);
}

fn usage() -> ! {
    eprintln!("usage: mkcard <image> --boot <dir> [--boot-size <MiB>] [--size <MiB>] [--label <name>]");
    eprintln!("              [--part <file>[:<MiB>] | --redoxfs <MiB>|rest[:<uuid>]]...");
    exit(2);
}

fn parse_mib(text: &str) -> u64 {
    match text.parse::<u64>() {
        Ok(n) if n > 0 => n,
        _ => fail(format!("not a size in MiB: {text}")),
    }
}

fn parse_uuid(text: &str) -> [u8; 16] {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    let mut uuid = [0; 16];
    if hex.len() != 32 {
        fail(format!("invalid uuid {text}"));
    }
    for (byte, i) in uuid.iter_mut().zip((0..32).step_by(2)) {
        *byte = u8::from_str_radix(&hex[i..i + 2], 16)
            .unwrap_or_else(|_| fail(format!("invalid uuid {text}")));
    }
    uuid
}

fn now() -> std::time::Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// File dates on the FAT partition from the system clock, in UTC. Without
/// it, fatfs (built without chrono) dates every file 1980-01-01.
#[derive(Debug)]
struct SystemClock;

static SYSTEM_CLOCK: SystemClock = SystemClock;

impl fatfs::TimeProvider for SystemClock {
    fn get_current_date(&self) -> fatfs::Date {
        self.get_current_date_time().date
    }

    fn get_current_date_time(&self) -> fatfs::DateTime {
        let t = now();
        let secs = t.as_secs();
        // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
        let z = (secs / 86400) as i64 + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
        // FAT dates run from 1980 to 2107.
        let year = year.clamp(1980, 2107);
        let rest = secs % 86400;
        fatfs::DateTime {
            date: fatfs::Date { year: year as u16, month: month as u16, day: day as u16 },
            time: fatfs::Time {
                hour: (rest / 3600) as u16,
                min: (rest / 60 % 60) as u16,
                sec: (rest % 60) as u16,
                millis: t.subsec_millis() as u16,
            },
        }
    }
}

/// FAT type and cluster size for a boot partition of `bytes`: FAT32 from
/// 47 MiB of partition up (make-sdcard.sh: boot area of 48 MiB), with the
/// largest cluster that keeps the 65525 clusters FAT32 needs; FAT16 below,
/// with the smallest cluster that stays under FAT16's 65524.
fn fat_layout(bytes: u64) -> (FatType, u32, Kind) {
    let sizes = [512u32, 1024, 2048, 4096, 8192, 16384, 32768];
    if bytes >= 47 * MIB {
        // Room for the FATs and reserved sectors: ask for some more clusters.
        let c = sizes.iter().rev().find(|&&c| bytes / c as u64 >= 66_600)
            .unwrap_or_else(|| fail("boot partition too small for FAT32"));
        (FatType::Fat32, *c, Kind::Fat32)
    } else {
        let c = sizes.iter().find(|&&c| bytes / c as u64 <= 65_000)
            .unwrap_or_else(|| fail("boot partition too big for FAT16"));
        if bytes / (*c as u64) < 4_200 {
            fail("boot partition too small for FAT16 (at least 3 MiB)");
        }
        (FatType::Fat16, *c, Kind::Fat16)
    }
}

/// Copy every file and folder below `src` into the FAT directory `dst`.
fn copy_tree<T: fatfs::ReadWriteSeek>(src: &Path, dst: &fatfs::Dir<T>, prefix: &str,
                                      count: &mut (u64, u64)) {
    let mut entries: Vec<_> = fs::read_dir(src)
        .unwrap_or_else(|e| fail(format!("cannot read {}: {e}", src.display())))
        .map(|e| e.unwrap_or_else(|e| fail(e)))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().into_string()
            .unwrap_or_else(|n| fail(format!("file name is not UTF-8: {n:?}")));
        let path = entry.path();
        let shown = format!("{prefix}{name}");
        let meta = fs::metadata(&path).unwrap_or_else(|e| fail(format!("{shown}: {e}")));
        if meta.is_dir() {
            let dir = dst.create_dir(&name)
                .unwrap_or_else(|e| fail(format!("cannot create {shown}/ on the FAT partition: {e}")));
            copy_tree(&path, &dir, &format!("{shown}/"), count);
        } else if meta.is_file() {
            let mut from = File::open(&path).unwrap_or_else(|e| fail(format!("{shown}: {e}")));
            let mut to = dst.create_file(&name)
                .unwrap_or_else(|e| fail(format!("cannot create {shown} on the FAT partition: {e}")));
            to.truncate().unwrap_or_else(|e| fail(format!("{shown}: {e}")));
            let n = io::copy(&mut from, &mut to)
                .unwrap_or_else(|e| fail(format!("cannot copy {shown} (partition full?): {e}")));
            to.flush().unwrap_or_else(|e| fail(format!("{shown}: {e}")));
            count.0 += 1;
            count.1 += n;
        }
    }
}

fn write_boot(file: &File, p: &Partition, dir: &Path, label: &str) {
    let (fat_type, cluster, _) = fat_layout(p.size);
    let mut name = [b' '; 11];
    for (slot, byte) in name.iter_mut().zip(label.to_ascii_uppercase().bytes()) {
        *slot = byte;
    }
    let opts = FormatVolumeOptions::new()
        .fat_type(fat_type)
        .bytes_per_cluster(cluster)
        .volume_label(name)
        .volume_id(now().as_secs() as u32);
    // fatfs writes sector by sector. On Redox each write to a RedoxFS file
    // is a slow scheme call, so the volume is built in memory (at most a
    // few hundred MiB) and written in one piece.
    let mut volume = vec![0u8; p.size as usize];
    fatfs::format_volume(io::Cursor::new(&mut volume[..]), opts)
        .unwrap_or_else(|e| fail(format!("cannot format the FAT partition: {e}")));
    let fs = FileSystem::new(io::Cursor::new(&mut volume[..]), FsOptions::new().time_provider(&SYSTEM_CLOCK))
        .unwrap_or_else(|e| fail(format!("cannot open the new FAT partition: {e}")));
    let mut count = (0, 0);
    copy_tree(dir, &fs.root_dir(), "", &mut count);
    // The free cluster count goes into FAT32's FSInfo sector at unmount;
    // unmount also clears the dirty flag, so other systems see a clean volume.
    fs.stats().unwrap_or_else(|e| fail(format!("cannot count free clusters: {e}")));
    fs.unmount().unwrap_or_else(|e| fail(format!("cannot close the FAT partition: {e}")));
    for (i, chunk) in volume.chunks(MIB as usize).enumerate() {
        file.write_all_at(chunk, p.start + i as u64 * MIB)
            .unwrap_or_else(|e| fail(format!("cannot write the FAT partition: {e}")));
    }
    fatfix::fix_dot_entries(file, p.start)
        .unwrap_or_else(|e| fail(format!("cannot fix the FAT partition: {e}")));
    println!("partition 1: {:?}, {} MiB, {} files ({} KiB) from {}", fat_type, p.size / MIB,
             count.0, count.1 / 1024, dir.display());
}

fn copy_in(file: &File, p: &Partition, n: usize, src: &str) {
    let mut from = File::open(src).unwrap_or_else(|e| fail(format!("{src}: {e}")));
    let len = from.metadata().map(|m| m.len()).unwrap_or(0);
    if len > p.size {
        fail(format!("{src} ({} MiB) does not fit partition {n} ({} MiB)", len.div_ceil(MIB),
                     p.size / MIB));
    }
    let mut buf = vec![0u8; MIB as usize];
    let mut at = 0;
    loop {
        let got = from.read(&mut buf).unwrap_or_else(|e| fail(format!("{src}: {e}")));
        if got == 0 {
            break;
        }
        file.write_all_at(&buf[..got], p.start + at)
            .unwrap_or_else(|e| fail(format!("cannot write partition {n}: {e}")));
        at += got as u64;
    }
    println!("partition {n}: {} MiB, {src} copied in", p.size / MIB);
}

struct RegionDisk<'a> {
    file: &'a File,
    offset: u64,
    size: u64,
}

impl redoxfs::Disk for RegionDisk<'_> {
    unsafe fn read_at(&mut self, block: u64, buf: &mut [u8]) -> syscall::Result<usize> {
        self.file.read_at(buf, self.offset + block * redoxfs::BLOCK_SIZE)
            .map_err(|_| syscall::Error::new(syscall::EIO))
    }
    unsafe fn write_at(&mut self, block: u64, buf: &[u8]) -> syscall::Result<usize> {
        self.file.write_at(buf, self.offset + block * redoxfs::BLOCK_SIZE)
            .map_err(|_| syscall::Error::new(syscall::EIO))
    }
    fn size(&mut self) -> syscall::Result<u64> {
        Ok(self.size)
    }
}

fn make_redoxfs(file: &File, p: &Partition, n: usize, uuid: Option<[u8; 16]>) {
    // A stale RedoxFS header ring would let Redox find an old filesystem.
    let zero = vec![0u8; MIB as usize];
    for at in (0..p.size.min(2 * MIB)).step_by(MIB as usize) {
        file.write_all_at(&zero, p.start + at).unwrap_or_else(|e| fail(e));
    }
    let disk = RegionDisk { file, offset: p.start, size: p.size };
    let t = now();
    let mut fs = redoxfs::FileSystem::create(disk, None, t.as_secs(), t.subsec_nanos())
        .unwrap_or_else(|e| fail(format!("cannot create RedoxFS in partition {n}: {e}")));
    if let Some(uuid) = uuid {
        fs.header.uuid = uuid; // written by the next commit
    }
    fs.tx(|tx| tx.sync(true))
        .unwrap_or_else(|e| fail(format!("cannot write RedoxFS in partition {n}: {e}")));
    println!("partition {n}: {} MiB, empty RedoxFS{}", p.size / MIB,
             if uuid.is_some() { " with the given UUID" } else { "" });
}

fn main() {
    let mut args = std::env::args().skip(1);
    let image = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let mut boot_dir = None;
    let mut boot_mib = 64;
    let mut size_mib = None;
    let mut label = "REDOXBOOT".to_string();
    let mut specs = vec![];
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match arg.as_str() {
            "--boot" => boot_dir = Some(value()),
            "--boot-size" => boot_mib = parse_mib(&value()),
            "--size" => size_mib = Some(parse_mib(&value())),
            "--label" => label = value(),
            "--part" => {
                let v = value();
                let (path, mib) = match v.rsplit_once(':') {
                    Some((p, m)) if m.chars().all(|c| c.is_ascii_digit()) && !m.is_empty() =>
                        (p.to_string(), Some(parse_mib(m))),
                    _ => (v.clone(), None),
                };
                let len = fs::metadata(&path).map(|m| m.len())
                    .unwrap_or_else(|e| fail(format!("{path}: {e}")));
                let mib = mib.unwrap_or(len.div_ceil(MIB).max(1));
                specs.push(Spec { content: Content::Copy(path), mib: Some(mib) });
            }
            "--redoxfs" => {
                let v = value();
                let (size, uuid) = match v.split_once(':') {
                    Some((s, u)) => (s.to_string(), Some(parse_uuid(u))),
                    None => (v.clone(), None),
                };
                let mib = if size == "rest" { None } else { Some(parse_mib(&size)) };
                specs.push(Spec { content: Content::RedoxFs(uuid), mib });
            }
            _ => usage(),
        }
    }
    let boot_dir = boot_dir.unwrap_or_else(|| usage());
    if !Path::new(&boot_dir).is_dir() {
        fail(format!("{boot_dir} is not a folder"));
    }
    if boot_mib < 4 {
        fail("--boot-size must be at least 4 MiB");
    }
    if specs.len() > 3 {
        fail("at most three partitions after the boot partition (MBR)");
    }
    if specs.iter().rev().skip(1).any(|s| s.mib.is_none()) {
        fail("only the last partition can take the rest");
    }
    specs.insert(0, Spec { content: Content::Boot, mib: Some(boot_mib - 1) });

    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(&image).unwrap_or_else(|e| fail(format!("{image}: {e}")));
    let existing = file.metadata().map(|m| m.len()).unwrap_or(0);
    let fixed: u64 = MIB + specs.iter().filter_map(|s| s.mib).sum::<u64>() * MIB;
    let mut total = size_mib.map(|m| m * MIB).unwrap_or(0).max(existing / MIB * MIB);
    if total == 0 {
        total = fixed;
    }
    if specs.last().is_some_and(|s| s.mib.is_none()) && total < fixed + MIB {
        fail(format!("no room left for the last partition: the image is {} MiB, the other partitions and the table need {} MiB; give a larger --size", total / MIB, fixed / MIB));
    }
    if total < fixed {
        if size_mib.is_some() {
            fail(format!("the partitions need {} MiB, more than --size", fixed / MIB));
        }
        total = fixed;
    }

    // Layout: 1 MiB for the table, then the partitions back to back.
    let mut parts = vec![];
    let mut at = MIB;
    for (i, s) in specs.iter().enumerate() {
        let size = s.mib.map(|m| m * MIB).unwrap_or(total - at);
        let kind = match s.content {
            Content::Boot => fat_layout(size).2,
            _ => Kind::RedoxFs,
        };
        parts.push(Partition { start: at, size, kind, bootable: i == 0 });
        at += size;
    }
    debug_assert_eq!(parts[0].start % SECTOR, 0);
    if existing < total {
        file.set_len(total).unwrap_or_else(|e| fail(format!("cannot grow {image}: {e}")));
    }
    let disk_id = (now().as_nanos() as u32) ^ 0x5265_646f;
    table::write_mbr(&file, &parts, disk_id)
        .unwrap_or_else(|e| fail(format!("cannot write the partition table: {e}")));
    println!("{image}: {} MiB, MBR, disk id {disk_id:08x}", total / MIB);

    for (i, (spec, p)) in specs.iter().zip(&parts).enumerate() {
        match &spec.content {
            Content::Boot => write_boot(&file, p, Path::new(&boot_dir), &label),
            Content::Copy(src) => copy_in(&file, p, i + 1, src),
            Content::RedoxFs(uuid) => make_redoxfs(&file, p, i + 1, *uuid),
        }
    }
    file.sync_all().unwrap_or_else(|e| fail(format!("{image}: {e}")));
}
