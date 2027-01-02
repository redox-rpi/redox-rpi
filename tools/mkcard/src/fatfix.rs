//! Repairs the "." and ".." entries that fatfs 0.3.6 writes.
//!
//! fatfs puts a long-name entry in front of "." and of "..", so "." is
//! not the first entry of a folder, and in a FAT32 root folder ".."
//! points at the root cluster instead of 0. Firmware and Linux read such
//! a volume, but fsck tools report every folder as broken. After the
//! volume is closed, this pass walks all folders and writes "." and ".."
//! into slots 0 and 1, the parent cluster (0 for the root) into "..",
//! and marks the two slots they leave as deleted.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

const ENTRY: usize = 32;
const ATTR_DIR: u8 = 0x10;
const ATTR_LFN: u8 = 0x0f;
const DELETED: u8 = 0xe5;

struct Volume<'a> {
    file: &'a File,
    fat32: bool,
    fat_start: u64,
    root_start: u64,
    root_len: u64,
    data_start: u64,
    cluster_bytes: u64,
}

impl Volume<'_> {
    fn cluster_at(&self, c: u64) -> u64 {
        self.data_start + (c - 2) * self.cluster_bytes
    }

    fn next(&self, c: u64) -> io::Result<Option<u64>> {
        let n = if self.fat32 {
            let mut b = [0u8; 4];
            self.file.read_exact_at(&mut b, self.fat_start + c * 4)?;
            u32::from_le_bytes(b) as u64 & 0x0fff_ffff
        } else {
            let mut b = [0u8; 2];
            self.file.read_exact_at(&mut b, self.fat_start + c * 2)?;
            let n = u16::from_le_bytes(b) as u64;
            if n >= 0xfff8 { 0x0fff_fff8 } else { n }
        };
        Ok((2..0x0fff_fff7).contains(&n).then_some(n))
    }

    /// Byte ranges (offset, length) that hold a folder's entries.
    fn extents(&self, cluster: u64) -> io::Result<Vec<(u64, u64)>> {
        if cluster == 0 {
            return Ok(vec![(self.root_start, self.root_len)]);
        }
        let mut out = Vec::new();
        let mut c = Some(cluster);
        while let Some(n) = c {
            if out.len() > 1 << 20 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "cluster chain loops"));
            }
            out.push((self.cluster_at(n), self.cluster_bytes));
            c = self.next(n)?;
        }
        Ok(out)
    }
}

fn first_cluster(e: &[u8]) -> u64 {
    (u16::from_le_bytes([e[20], e[21]]) as u64) << 16 | u16::from_le_bytes([e[26], e[27]]) as u64
}

fn set_cluster(e: &mut [u8], c: u64) {
    e[20..22].copy_from_slice(&((c >> 16) as u16).to_le_bytes());
    e[26..28].copy_from_slice(&(c as u16).to_le_bytes());
}

/// Fix all folders of the FAT volume that starts at byte `start`.
pub fn fix_dot_entries(file: &File, start: u64) -> io::Result<()> {
    let mut bs = [0u8; 512];
    file.read_exact_at(&mut bs, start)?;
    let u16_at = |o: usize| u16::from_le_bytes([bs[o], bs[o + 1]]) as u64;
    let u32_at = |o: usize| u32::from_le_bytes(bs[o..o + 4].try_into().unwrap()) as u64;
    let sector = u16_at(11);
    let fat_size = if u16_at(22) != 0 { u16_at(22) } else { u32_at(36) };
    let fat32 = u16_at(22) == 0;
    let fat_start = start + u16_at(14) * sector;
    let root_start = fat_start + bs[16] as u64 * fat_size * sector;
    let root_len = u16_at(17) * ENTRY as u64;
    let vol = Volume {
        file,
        fat32,
        fat_start,
        root_start,
        root_len,
        data_start: root_start + root_len.div_ceil(sector) * sector,
        cluster_bytes: sector * bs[13] as u64,
    };
    let root = if fat32 { u32_at(44) } else { 0 };
    // (folder cluster, cluster ".." must name); the root's children get 0.
    let mut todo = vec![(root, None)];
    while let Some((dir, parent)) = todo.pop() {
        if let Some(parent) = parent {
            fix_folder(&vol, dir, parent)?;
        }
        let child_parent = if dir == root { 0 } else { dir };
        'scan: for (off, len) in vol.extents(dir)? {
            let mut buf = vec![0u8; len as usize];
            file.read_exact_at(&mut buf, off)?;
            for e in buf.chunks_exact(ENTRY) {
                if e[0] == 0 {
                    break 'scan;
                }
                if e[0] == DELETED || e[11] == ATTR_LFN || e[11] & ATTR_DIR == 0 || e[0] == b'.' {
                    continue;
                }
                let c = first_cluster(e);
                if c >= 2 {
                    todo.push((c, Some(child_parent)));
                }
            }
        }
    }
    Ok(())
}

fn fix_folder(vol: &Volume, dir: u64, parent: u64) -> io::Result<()> {
    let off = vol.cluster_at(dir);
    let mut head = [0u8; 4 * ENTRY];
    vol.file.read_exact_at(&mut head, off)?;
    let slot = |i: usize| &head[i * ENTRY..(i + 1) * ENTRY];
    let is = |e: &[u8], name: &[u8; 11]| &e[..11] == name && e[11] & ATTR_DIR != 0;
    let mut dot = [0u8; ENTRY];
    let mut dotdot = [0u8; ENTRY];
    if is(slot(0), b".          ") && is(slot(1), b"..         ") {
        dot.copy_from_slice(slot(0));
        dotdot.copy_from_slice(slot(1));
        set_cluster(&mut dotdot, parent);
        vol.file.write_all_at(&dotdot, off + ENTRY as u64)?;
        return Ok(());
    }
    if slot(0)[11] == ATTR_LFN && is(slot(1), b".          ")
        && slot(2)[11] == ATTR_LFN && is(slot(3), b"..         ")
    {
        dot.copy_from_slice(slot(1));
        dotdot.copy_from_slice(slot(3));
        set_cluster(&mut dotdot, parent);
        let mut out = [0u8; 4 * ENTRY];
        out[..ENTRY].copy_from_slice(&dot);
        out[ENTRY..2 * ENTRY].copy_from_slice(&dotdot);
        out[2 * ENTRY..3 * ENTRY].copy_from_slice(slot(2));
        out[3 * ENTRY..].copy_from_slice(slot(0));
        out[2 * ENTRY] = DELETED;
        out[3 * ENTRY] = DELETED;
        vol.file.write_all_at(&out, off)?;
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::InvalidData,
        format!("folder at cluster {dir} does not start with \".\" and \"..\"")))
}
