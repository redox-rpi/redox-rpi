//! Writes the report into a file that already exists on the card's FAT boot
//! partition, so any computer can read it from the card.
//!
//! Redox has no FAT driver, and the firmware boots from this partition, so
//! nothing of the filesystem is changed: the file is made with its full size
//! when the card image is built (`scripts/make-sdcard.sh --boot-file`), and
//! only the sectors of its contents are overwritten. Before that the file is
//! looked up in the root directory, its clusters must follow each other, and
//! its first bytes must be [`MARK`]. Anything else is an error and nothing
//! is written.

use std::io::{Error, Read, Result, Seek, SeekFrom, Write};

/// The first bytes of the empty file and of every report.
pub const MARK: &str = "redox-rpi Pi 3B test report";
const SECTOR: usize = 512;
const CHUNK: usize = 64 * 1024;

/// Where the contents of a file are on the partition, in bytes.
#[derive(Debug, PartialEq)]
pub struct Extent {
    pub offset: u64,
    pub size: usize,
}

fn read_at(dev: &mut (impl Read + Seek), offset: u64, len: usize) -> Result<Vec<u8>> {
    let mut buf = vec![0; len];
    dev.seek(SeekFrom::Start(offset))?;
    dev.read_exact(&mut buf)?;
    Ok(buf)
}

fn le16(b: &[u8], i: usize) -> u32 {
    u32::from(u16::from_le_bytes([b[i], b[i + 1]]))
}

fn le32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Finds `name` (8.3 form, eleven characters) in the root directory of a
/// FAT32 partition. All reads are whole sectors.
pub fn find(dev: &mut (impl Read + Seek), name: &[u8; 11]) -> Result<Extent> {
    let bpb = read_at(dev, 0, SECTOR)?;
    let per_cluster = u64::from(bpb[13]);
    let (reserved, fats, fat_sectors) = (u64::from(le16(&bpb, 14)), u64::from(bpb[16]), u64::from(le32(&bpb, 36)));
    let fat32 = bpb[510..512] == [0x55, 0xaa] && &bpb[82..87] == b"FAT32" && le16(&bpb, 22) == 0;
    if !fat32 || le16(&bpb, 11) as usize != SECTOR || !per_cluster.is_power_of_two() || fats == 0 || reserved == 0 {
        return Err(Error::other("no FAT32 filesystem with 512-byte sectors"));
    }
    let sectors = u64::from(le32(&bpb, 32));
    let data = reserved + fats * fat_sectors;
    let clusters = sectors.checked_sub(data).ok_or(Error::other("bad FAT32 header"))? / per_cluster;
    let valid = |c: u32| c >= 2 && u64::from(c) < clusters + 2;
    let place = |c: u32| (data + u64::from(c - 2) * per_cluster) * SECTOR as u64;
    let cluster = per_cluster as usize * SECTOR;
    let next = |dev: &mut _, c: u32| -> Result<u32> {
        let at = u64::from(c) * 4;
        let s = read_at(dev, (reserved + at / SECTOR as u64) * SECTOR as u64, SECTOR)?;
        Ok(le32(&s, at as usize % SECTOR) & 0x0fff_ffff)
    };

    let mut dir = le32(&bpb, 44);
    let mut entry = None;
    'dir: for _ in 0..64 {
        if !valid(dir) {
            break;
        }
        for e in read_at(dev, place(dir), cluster)?.chunks(32) {
            if e[0] == 0 {
                break 'dir;
            }
            // Not a long name, a label or a directory.
            if e[11] & 0x18 == 0 && &e[..11] == name {
                entry = Some((le16(e, 20) << 16 | le16(e, 26), le32(e, 28) as usize));
                break 'dir;
            }
        }
        dir = next(dev, dir)?;
    }
    let (first, size) = entry.ok_or(Error::other("the report file is not on the boot partition"))?;
    if size == 0 || !size.is_multiple_of(SECTOR) || !valid(first) {
        return Err(Error::other("the report file has a wrong size"));
    }
    let mut c = first;
    for _ in 1..size.div_ceil(cluster) {
        let n = next(dev, c)?;
        if n != c + 1 || !valid(n) {
            return Err(Error::other("the report file is in pieces"));
        }
        c = n;
    }
    Ok(Extent { offset: place(first), size })
}

/// Writes `text` over the whole file and reads it back. The rest becomes
/// spaces in one last line, so nobody has to cut empty lines off. A text that is too long loses its end.
pub fn write(dev: &mut (impl Read + Write + Seek), at: &Extent, text: &str) -> Result<()> {
    let old = read_at(dev, at.offset, SECTOR)?;
    if !old.starts_with(MARK.as_bytes()) || !text.starts_with(MARK) {
        return Err(Error::other("the report file does not start with its mark"));
    }
    let mut end = text.len().min(at.size);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut data = text.as_bytes()[..end].to_vec();
    data.resize(at.size, b' ');
    for (i, part) in data.chunks(CHUNK).enumerate() {
        dev.seek(SeekFrom::Start(at.offset + (i * CHUNK) as u64))?;
        dev.write_all(part)?;
    }
    dev.flush()?;
    for (i, part) in data.chunks(CHUNK).enumerate() {
        if read_at(dev, at.offset + (i * CHUNK) as u64, part.len())? != part {
            return Err(Error::other("the report file reads back differently"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const NAME: &[u8; 11] = b"PI3BTESTTXT";

    /// 2 sectors per cluster, 4 reserved, 2 FATs of 1 sector, root in
    /// cluster 2, the file in clusters 5 to 7 with 2560 bytes.
    fn disk() -> Vec<u8> {
        let mut d = vec![0xeeu8; 6 * 512 + 20 * 1024];
        d[..6 * 512].fill(0);
        d[11..13].copy_from_slice(&512u16.to_le_bytes());
        d[13] = 2;
        d[14] = 4;
        d[16] = 2;
        d[32..36].copy_from_slice(&46u32.to_le_bytes());
        d[36] = 1;
        d[44] = 2;
        d[82..87].copy_from_slice(b"FAT32");
        d[510..512].copy_from_slice(&[0x55, 0xaa]);
        for (c, n) in [(2u32, 3u32), (3, 0x0fff_ffff), (5, 6), (6, 7), (7, 0x0fff_ffff)] {
            let i = 4 * 512 + c as usize * 4;
            d[i..i + 4].copy_from_slice(&n.to_le_bytes());
        }
        // The first directory cluster is full of other files.
        for e in d[6 * 512..6 * 512 + 1024].chunks_mut(32) {
            e.fill(0);
            e[..11].copy_from_slice(b"KERNEL8 IMG");
        }
        let e = &mut d[6 * 512 + 1024..6 * 512 + 2048];
        e.fill(0);
        e[..11].copy_from_slice(NAME);
        e[11] = 0x20;
        e[26] = 5;
        e[28..32].copy_from_slice(&2560u32.to_le_bytes());
        let at = 6 * 512 + 3 * 1024;
        d[at..at + MARK.len()].copy_from_slice(MARK.as_bytes());
        d
    }

    #[test]
    fn writes_only_the_file() {
        let old = disk();
        let mut dev = Cursor::new(old.clone());
        let at = find(&mut dev, NAME).unwrap();
        assert_eq!(at, Extent { offset: 6 * 512 + 3 * 1024, size: 2560 });
        write(&mut dev, &at, &format!("{MARK}\nok é\n")).unwrap();
        write(&mut dev, &at, &format!("{MARK}\n{}", "é".repeat(2000))).unwrap();
        let new = dev.into_inner();
        let (a, b) = (at.offset as usize, at.offset as usize + at.size);
        assert!(new[..a] == old[..a] && new[b..] == old[b..] && new.len() == old.len());
        assert!(std::str::from_utf8(&new[a..b]).unwrap().starts_with(MARK));
    }

    #[test]
    fn no_empty_lines_after_the_report() {
        let mut dev = Cursor::new(disk());
        let at = find(&mut dev, NAME).unwrap();
        write(&mut dev, &at, &format!("{MARK}\nPASS  board\n")).unwrap();
        let file = read_at(&mut dev, at.offset, at.size).unwrap();
        let lines: Vec<_> = file.split(|b| *b == b'\n').collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[2].iter().all(|b| *b == b' '));
    }

    #[test]
    fn refuses_anything_else() {
        let fails = |change: &dyn Fn(&mut Vec<u8>)| {
            let mut d = disk();
            change(&mut d);
            let mut dev = Cursor::new(d.clone());
            let r = find(&mut dev, NAME).and_then(|at| write(&mut dev, &at, &format!("{MARK}\n")));
            assert!(r.is_err() && dev.into_inner() == d);
        };
        fails(&|d| d[82] = b'X'); // no FAT32
        fails(&|d| d[4 * 512 + 5 * 4] = 9); // in pieces
        fails(&|d| d[6 * 512 + 1024] = b'X'); // no such file
        fails(&|d| d[6 * 512 + 1024 + 28] = 1); // not whole sectors
        fails(&|d| d[6 * 512 + 1024 + 26] = 200); // outside
        fails(&|d| d[6 * 512 + 3 * 1024] = b'X'); // no mark
        fails(&|d| d[13] = 0);
    }
}
