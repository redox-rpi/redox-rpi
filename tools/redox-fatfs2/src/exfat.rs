//! exFAT, read only (#1422): sticks over 32 GB come formatted with it.
//!
//! The format is small for reading: a boot sector with the layout, a FAT
//! with one 32-bit entry per cluster, and directories made of 32-byte entry
//! sets (a File entry, a Stream Extension with the size and first cluster,
//! and File Name entries with the name in UTF-16). A file whose clusters
//! follow each other has the NoFatChain flag and no FAT chain, which is the
//! usual case for large files.
//!
//! Deleted entry sets (the InUse bit clear) are skipped, not taken as the
//! end of the directory: on a used stick they sit between the live ones.
//! Nothing is written: writes and new files get EROFS.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};

use fatfs::{Date, DateTime, Time};

/// What a directory says about a file or directory.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub is_dir: bool,
    /// The first cluster; 0 for an empty file.
    first: u32,
    /// The clusters follow each other, no FAT chain.
    contiguous: bool,
    /// Bytes written; reads between this and `size` give zeros.
    valid: u64,
    pub size: u64,
    /// Seconds since 1970, 0 if unknown.
    pub mtime: i64,
}

/// Where the last read of a file ended: its cluster index and number, so
/// sequential reads do not walk the FAT chain from the start.
#[derive(Default, Clone, Copy)]
pub struct Cursor {
    index: u64,
    cluster: u32,
}

pub struct ExFat<D: Read + Seek> {
    disk: D,
    /// Byte offsets of the FAT and of cluster 2.
    fat: u64,
    heap: u64,
    cluster_shift: u32,
    /// Clusters 2 ..= last exist.
    last: u32,
    root: Node,
    pub label: Option<String>,
    /// The allocation bitmap (entry 0x81), one bit per cluster.
    bitmap: Option<Node>,
    /// Free clusters, counted once: nothing writes to the volume.
    free: Option<u64>,
    /// Directory contents read before, by path (lowercase).
    dirs: BTreeMap<String, Vec<Node>>,
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("exFAT: {what}"))
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// An exFAT timestamp (the FAT date and time in one word) with its 10 ms
/// part and UTC offset, as Unix time.
fn timestamp(stamp: u32, ten_ms: u8, utc: u8) -> i64 {
    let date = DateTime {
        date: Date { year: 1980 + (stamp >> 25) as u16, month: (stamp >> 21 & 0xF) as u16, day: (stamp >> 16 & 0x1F) as u16 },
        time: Time {
            hour: (stamp >> 11 & 0x1F) as u16,
            min: (stamp >> 5 & 0x3F) as u16,
            sec: ((stamp & 0x1F) * 2 + u32::from(ten_ms / 100)) as u16,
            millis: 0,
        },
    };
    if stamp == 0 {
        return 0;
    }
    // With a valid UTC offset the time is known exactly; without one it is
    // local time, as on FAT.
    if utc & 0x80 != 0 {
        let quarters = ((utc << 1) as i8 >> 1) as i64;
        let days = days_from_civil(i64::from(date.date.year), date.date.month.into(), date.date.day.into());
        let secs = days * 86400
            + i64::from(date.time.hour) * 3600
            + i64::from(date.time.min) * 60
            + i64::from(date.time.sec);
        secs - quarters * 15 * 60
    } else {
        crate::dates::to_unix(date)
    }
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Is `head` (the first 512 bytes of a partition) an exFAT boot sector?
pub fn is_exfat(head: &[u8]) -> bool {
    head.len() >= 512 && &head[3..11] == b"EXFAT   " && head[510] == 0x55 && head[511] == 0xAA
}

impl<D: Read + Seek> ExFat<D> {
    pub fn open(mut disk: D) -> io::Result<Self> {
        let mut b = [0u8; 512];
        disk.seek(SeekFrom::Start(0))?;
        disk.read_exact(&mut b)?;
        if !is_exfat(&b) {
            return Err(bad("no exFAT boot sector"));
        }
        let sector_shift = u32::from(b[108]);
        let cluster_shift = sector_shift + u32::from(b[109]);
        if !(9..=12).contains(&sector_shift) || cluster_shift > 25 {
            return Err(bad("sector or cluster size out of range"));
        }
        let flags = le16(&b, 106);
        let fats = b[110];
        // The second FAT is the active one if the flag says so (TexFAT).
        let fat_sector = u64::from(le32(&b, 80)) + if flags & 1 != 0 && fats == 2 { u64::from(le32(&b, 84)) } else { 0 };
        let count = le32(&b, 92);
        let root_cluster = le32(&b, 96);
        let mut fs = ExFat {
            disk,
            fat: fat_sector << sector_shift,
            heap: u64::from(le32(&b, 88)) << sector_shift,
            cluster_shift,
            last: count.saturating_add(1),
            root: Node {
                name: String::new(),
                is_dir: true,
                first: root_cluster,
                contiguous: false,
                valid: u64::MAX,
                size: u64::MAX,
                mtime: 0,
            },
            label: None,
            bitmap: None,
            free: None,
            dirs: BTreeMap::new(),
        };
        // With two FATs, the flag says which bitmap is the active one.
        let active = if fats == 2 { (flags & 1) as u8 } else { 0 };
        if !(2..=fs.last).contains(&root_cluster) {
            return Err(bad("root directory cluster out of range"));
        }
        // The root directory holds the label (entry 0x83).
        let raw = fs.dir_bytes(&fs.root.clone())?;
        for e in raw.chunks_exact(32) {
            match e[0] {
                0 => break,
                0x83 => {
                    let n = usize::from(e[1]).min(11);
                    let units: Vec<u16> = (0..n).map(|i| le16(e, 2 + 2 * i)).collect();
                    fs.label = Some(String::from_utf16_lossy(&units));
                }
                0x81 if e[1] & 1 == active => {
                    let len = le64(e, 24);
                    fs.bitmap = Some(Node {
                        name: String::new(),
                        is_dir: false,
                        first: le32(e, 20),
                        contiguous: false,
                        valid: len,
                        size: len,
                        mtime: 0,
                    });
                }
                _ => {}
            }
        }
        let root = parse_dir(&raw);
        fs.dirs.insert(String::new(), root);
        Ok(fs)
    }

    fn cluster_size(&self) -> u64 {
        1 << self.cluster_shift
    }

    /// Cluster size, clusters and free clusters, from the allocation
    /// bitmap (for `fstatvfs`, which `df` and `sync()` ask).
    pub fn stats(&mut self) -> io::Result<(u64, u64, u64)> {
        let total = u64::from(self.last - 1);
        if self.free.is_none() {
            let bitmap = self.bitmap.clone().ok_or_else(|| bad("no allocation bitmap"))?;
            let bytes = total.div_ceil(8);
            let mut buf = vec![0u8; 64 << 10];
            let mut cursor = Cursor::default();
            let (mut offset, mut used) = (0u64, 0u64);
            while offset < bytes {
                let want = (bytes - offset).min(buf.len() as u64) as usize;
                let n = self.read(&bitmap, offset, &mut buf[..want], &mut cursor)?;
                if n == 0 {
                    return Err(bad("allocation bitmap too short"));
                }
                used += used_clusters(&buf[..n], total - offset * 8);
                offset += n as u64;
            }
            self.free = Some(total.saturating_sub(used));
        }
        Ok((self.cluster_size(), total, self.free.unwrap_or(0)))
    }

    /// The FAT entry of `cluster`: the next cluster of its chain.
    fn next(&mut self, cluster: u32) -> io::Result<u32> {
        let mut e = [0u8; 4];
        self.disk.seek(SeekFrom::Start(self.fat + 4 * u64::from(cluster)))?;
        self.disk.read_exact(&mut e)?;
        let next = u32::from_le_bytes(e);
        if (2..=self.last).contains(&next) {
            Ok(next)
        } else {
            Err(bad(&format!("cluster chain of {cluster} ends early ({next:#x})")))
        }
    }

    fn cluster_at(&self, cluster: u32) -> io::Result<u64> {
        if !(2..=self.last).contains(&cluster) {
            return Err(bad(&format!("cluster {cluster} out of range")));
        }
        Ok(self.heap + (u64::from(cluster - 2) << self.cluster_shift))
    }

    /// The cluster number for cluster `index` of `node`, from `cursor` on
    /// if it is not past it.
    fn cluster_of(&mut self, node: &Node, index: u64, cursor: &mut Cursor) -> io::Result<u32> {
        if node.contiguous {
            let c = u64::from(node.first) + index;
            return u32::try_from(c).map_err(|_| bad("file past the last cluster"));
        }
        if cursor.cluster == 0 || cursor.index > index {
            *cursor = Cursor { index: 0, cluster: node.first };
        }
        while cursor.index < index {
            cursor.cluster = self.next(cursor.cluster)?;
            cursor.index += 1;
        }
        Ok(cursor.cluster)
    }

    /// Reads from `node` at `offset`; the bytes read (0 at the end).
    pub fn read(&mut self, node: &Node, offset: u64, buf: &mut [u8], cursor: &mut Cursor) -> io::Result<usize> {
        if offset >= node.size || buf.is_empty() {
            return Ok(0);
        }
        let len = (buf.len() as u64).min(node.size - offset) as usize;
        let mut done = 0;
        while done < len {
            let pos = offset + done as u64;
            let in_cluster = pos & (self.cluster_size() - 1);
            let mut n = ((self.cluster_size() - in_cluster) as usize).min(len - done);
            if pos >= node.valid {
                buf[done..done + n].fill(0);
                done += n;
                continue;
            }
            n = n.min((node.valid - pos) as usize);
            let cluster = self.cluster_of(node, pos >> self.cluster_shift, cursor)?;
            // A contiguous file: as many clusters in one read as fit.
            if node.contiguous {
                n = (len - done).min((node.valid - pos) as usize);
            }
            let at = self.cluster_at(cluster)? + in_cluster;
            if node.contiguous {
                let end_cluster = cluster as u64 + ((in_cluster + n as u64 - 1) >> self.cluster_shift);
                if end_cluster > u64::from(self.last) {
                    return Err(bad("file past the last cluster"));
                }
            }
            self.disk.seek(SeekFrom::Start(at))?;
            self.disk.read_exact(&mut buf[done..done + n])?;
            done += n;
        }
        Ok(done)
    }

    /// The bytes of a directory: its size, or for the root (which has no
    /// size) its whole chain.
    fn dir_bytes(&mut self, node: &Node) -> io::Result<Vec<u8>> {
        if node.size != u64::MAX {
            if node.size > 256 << 20 {
                return Err(bad("directory larger than 256 MiB"));
            }
            let mut raw = vec![0u8; node.size as usize];
            let n = self.read(node, 0, &mut raw, &mut Cursor::default())?;
            raw.truncate(n);
            return Ok(raw);
        }
        let mut raw = Vec::new();
        let mut cluster = node.first;
        loop {
            let at = self.cluster_at(cluster)?;
            let start = raw.len();
            raw.resize(start + self.cluster_size() as usize, 0);
            self.disk.seek(SeekFrom::Start(at))?;
            self.disk.read_exact(&mut raw[start..])?;
            // An end-of-directory entry in this cluster: done.
            if raw[start..].chunks_exact(32).any(|e| e[0] == 0) || raw.len() > 256 << 20 {
                return Ok(raw);
            }
            let mut e = [0u8; 4];
            self.disk.seek(SeekFrom::Start(self.fat + 4 * u64::from(cluster)))?;
            self.disk.read_exact(&mut e)?;
            match u32::from_le_bytes(e) {
                next @ 2.. if next <= self.last => cluster = next,
                _ => return Ok(raw),
            }
        }
    }

    /// What is in the directory `path` ("" for the root), "." and ".."
    /// left out.
    pub fn list(&mut self, path: &str) -> io::Result<Vec<Node>> {
        let key = path.to_lowercase();
        if let Some(nodes) = self.dirs.get(&key) {
            return Ok(nodes.clone());
        }
        let node = self.lookup(path)?;
        if !node.is_dir {
            return Err(io::Error::from_raw_os_error(syscall::error::ENOTDIR));
        }
        let raw = self.dir_bytes(&node)?;
        let nodes = parse_dir(&raw);
        // Keep at most a few hundred directories.
        if self.dirs.len() > 256 {
            self.dirs.retain(|k, _| k.is_empty());
        }
        self.dirs.insert(key, nodes.clone());
        Ok(nodes)
    }

    /// The file or directory at `path` ("" for the root), names compared
    /// ignoring case as exFAT does.
    pub fn lookup(&mut self, path: &str) -> io::Result<Node> {
        let mut node = self.root.clone();
        let mut dir = String::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            if !node.is_dir {
                return Err(io::Error::from_raw_os_error(syscall::error::ENOTDIR));
            }
            let wanted = part.to_lowercase();
            node = self
                .list(&dir)?
                .into_iter()
                .find(|n| n.name.to_lowercase() == wanted)
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            if !dir.is_empty() {
                dir.push('/');
            }
            dir.push_str(part);
        }
        Ok(node)
    }
}

/// The live entry sets of a directory.
/// The set bits of a piece of the bitmap, of the first `left` clusters.
fn used_clusters(bits: &[u8], left: u64) -> u64 {
    bits.iter()
        .enumerate()
        .map(|(i, &byte)| {
            let past = left.saturating_sub(8 * i as u64);
            let mask = if past >= 8 { 0xff } else { (1u8 << past) - 1 };
            u64::from((byte & mask).count_ones())
        })
        .sum()
}

fn parse_dir(raw: &[u8]) -> Vec<Node> {
    let entries: Vec<&[u8]> = raw.chunks_exact(32).collect();
    let mut nodes = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let e = entries[i];
        match e[0] {
            0 => break,
            // A File entry: the Stream Extension and File Name entries follow.
            0x85 => {
                let secondary = usize::from(e[1]);
                if let Some(node) = entry_set(&entries[i..], secondary) {
                    nodes.push(node);
                }
                i += 1 + secondary;
            }
            // Deleted sets (InUse clear), the bitmap, up-case table, label,
            // GUID and vendor entries.
            _ => i += 1,
        }
    }
    nodes
}

/// A File entry with its `secondary` entries, None if the set is broken.
fn entry_set(set: &[&[u8]], secondary: usize) -> Option<Node> {
    if secondary < 2 || set.len() <= secondary {
        return None;
    }
    let file = set[0];
    let stream = set[1];
    if stream[0] != 0xC0 {
        return None;
    }
    let name_len = usize::from(stream[3]);
    let mut units = Vec::with_capacity(name_len);
    for e in &set[2..=secondary] {
        if e[0] != 0xC1 {
            continue;
        }
        units.extend((0..15).map(|i| le16(e, 2 + 2 * i)));
    }
    units.truncate(name_len);
    if units.len() != name_len || name_len == 0 {
        return None;
    }
    let name = String::from_utf16(&units).ok()?;
    if name.contains('/') || name == "." || name == ".." {
        return None;
    }
    let attrs = le16(file, 4);
    let flags = stream[1];
    let first = le32(stream, 20);
    let size = le64(stream, 24);
    let valid = le64(stream, 8).min(size);
    Some(Node {
        name,
        is_dir: attrs & 0x10 != 0,
        first: if flags & 1 != 0 { first } else { 0 },
        contiguous: flags & 2 != 0,
        valid: if flags & 1 != 0 { valid } else { 0 },
        size,
        mtime: timestamp(le32(file, 12), file[21], file[24]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_timestamps() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11017);
        // 2024-02-29 12:34:56 UTC, offset +00:00 (valid).
        let stamp = (44 << 25) | (2 << 21) | (29 << 16) | (12 << 11) | (34 << 5) | 28;
        assert_eq!(timestamp(stamp, 0, 0x80), 1709210096);
        // The same local time at UTC+01:00 (4 quarters) is an hour earlier.
        assert_eq!(timestamp(stamp, 0, 0x84), 1709210096 - 3600);
        // UTC-05:00 (-20 quarters, 7-bit 0x6C).
        assert_eq!(timestamp(stamp, 0, 0x80 | 0x6C), 1709210096 + 5 * 3600);
        assert_eq!(timestamp(0, 0, 0), 0);
    }

    fn file_set(name: &str, attrs: u16, flags: u8, first: u32, size: u64, in_use: bool) -> Vec<[u8; 32]> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let names = units.len().div_ceil(15);
        let mut f = [0u8; 32];
        f[0] = if in_use { 0x85 } else { 0x05 };
        f[1] = (1 + names) as u8;
        f[4..6].copy_from_slice(&attrs.to_le_bytes());
        let mut s = [0u8; 32];
        s[0] = if in_use { 0xC0 } else { 0x40 };
        s[1] = flags;
        s[3] = units.len() as u8;
        s[8..16].copy_from_slice(&size.to_le_bytes());
        s[20..24].copy_from_slice(&first.to_le_bytes());
        s[24..32].copy_from_slice(&size.to_le_bytes());
        let mut set = vec![f, s];
        for chunk in units.chunks(15) {
            let mut n = [0u8; 32];
            n[0] = if in_use { 0xC1 } else { 0x41 };
            for (i, u) in chunk.iter().enumerate() {
                n[2 + 2 * i..4 + 2 * i].copy_from_slice(&u.to_le_bytes());
            }
            set.push(n);
        }
        set
    }

    /// Copies every file of the exFAT partition image `EXFAT_IMAGE` into
    /// the directory `EXFAT_DUMP`, to compare with what another system
    /// wrote (`sha256sum`). Run with `cargo test -- --ignored exfat_dump`.
    #[test]
    #[ignore]
    fn exfat_dump() {
        let image = std::env::var("EXFAT_IMAGE").expect("EXFAT_IMAGE");
        let out = std::path::PathBuf::from(std::env::var("EXFAT_DUMP").expect("EXFAT_DUMP"));
        let disk = crate::Disk::open(&image).unwrap();
        let mut fs = ExFat::open(disk).unwrap();
        println!("label {:?}", fs.label);
        let mut todo = vec![String::new()];
        let mut files = 0;
        while let Some(dir) = todo.pop() {
            for node in fs.list(&dir).unwrap() {
                let path = if dir.is_empty() { node.name.clone() } else { format!("{dir}/{}", node.name) };
                assert_eq!(fs.lookup(&path.to_ascii_uppercase()).unwrap().name, node.name, "lookup ignores case");
                if node.is_dir {
                    std::fs::create_dir_all(out.join(&path)).unwrap();
                    todo.push(path);
                    continue;
                }
                // Odd read sizes, so reads cross cluster ends.
                let mut data = Vec::new();
                let mut buf = vec![0u8; 77_777];
                let mut cursor = Cursor::default();
                loop {
                    let n = fs.read(&node, data.len() as u64, &mut buf, &mut cursor).unwrap();
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..n]);
                }
                assert_eq!(data.len() as u64, node.size, "{path}");
                // A read from the middle after the end, as a seek back does.
                if node.size > 1000 {
                    let mut part = [0u8; 100];
                    fs.read(&node, 500, &mut part, &mut cursor).unwrap();
                    assert_eq!(&part[..], &data[500..600], "{path}");
                }
                std::fs::write(out.join(&path), &data).unwrap();
                files += 1;
            }
        }
        println!("{files} files");
        let (cluster, total, free) = fs.stats().unwrap();
        println!("stats: cluster {cluster} total {total} free {free}");
    }

    #[test]
    fn bits_past_the_last_cluster_do_not_count() {
        assert_eq!(used_clusters(&[0xff, 0xff], 16), 16);
        assert_eq!(used_clusters(&[0xff, 0xff], 11), 11);
        assert_eq!(used_clusters(&[0x0f, 0xf0], 12), 4);
        assert_eq!(used_clusters(&[0xff], 0), 0);
    }

    #[test]
    fn deleted_sets_are_skipped_not_the_end() {
        let mut raw = Vec::new();
        let mut bitmap = [0u8; 32];
        bitmap[0] = 0x81;
        raw.extend(bitmap);
        for set in [
            file_set("gone.txt", 0x20, 3, 5, 10, false),
            file_set("Film mit einem langen Namen äöü.mp4", 0x20, 3, 9, 1 << 33, true),
            file_set("Ordner", 0x10, 3, 7, 4096, true),
            file_set("leer", 0x20, 0, 0, 0, true),
        ] {
            for e in set {
                raw.extend(e);
            }
        }
        raw.extend([0u8; 64]);
        let nodes = parse_dir(&raw);
        let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Film mit einem langen Namen äöü.mp4", "Ordner", "leer"]);
        assert!(nodes[1].is_dir && !nodes[0].is_dir);
        assert!(nodes[0].contiguous);
        assert_eq!(nodes[0].size, 1 << 33);
        assert_eq!(nodes[2].first, 0, "no allocation for an empty file");
    }
}
