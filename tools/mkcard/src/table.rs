//! The partition table of the image.
//!
//! The layout (start and size of each partition and what it holds) is kept
//! apart from the format of the table, so that a GPT writer can be added next
//! to the MBR one for the EEPROM boot of the Pi 4, 400 and 5. Only MBR is
//! written today: the boot ROM of the Pi 3 and Zero 2 W reads MBR only.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

pub const SECTOR: u64 = 512;
pub const MIB: u64 = 1 << 20;

/// What a partition holds. Each kind maps to a type in each table format.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Fat16,
    Fat32,
    /// RedoxFS. Redox finds its filesystems by content (and UUID), not by
    /// the partition type.
    RedoxFs,
}

impl Kind {
    /// MBR partition type: FAT16 LBA, FAT32 LBA, "non-FS data" (as
    /// scripts/make-sdcard.sh writes them).
    pub fn mbr_type(self) -> u8 {
        match self {
            Kind::Fat16 => 0x0e,
            Kind::Fat32 => 0x0c,
            Kind::RedoxFs => 0xda,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Partition {
    pub start: u64, // bytes, a multiple of SECTOR
    pub size: u64,  // bytes, a multiple of SECTOR
    pub kind: Kind,
    pub bootable: bool,
}

/// An MBR with up to four primary partitions. CHS fields hold the
/// "use LBA" values (0xfe 0xff 0xff); the Pi firmware and Redox read LBA.
pub fn write_mbr(file: &File, parts: &[Partition], disk_id: u32) -> io::Result<()> {
    if parts.len() > 4 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput,
                                  "an MBR holds at most four partitions"));
    }
    let mut mbr = [0u8; 512];
    file.read_exact_at(&mut mbr, 0).or_else(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof { Ok(()) } else { Err(e) }
    })?;
    // Keep bytes 0..440 (boot code, unused by the Pi); write the rest anew.
    mbr[440..444].copy_from_slice(&disk_id.to_le_bytes());
    mbr[444] = 0;
    mbr[445] = 0;
    for i in 0..4 {
        let entry = &mut mbr[446 + 16 * i..446 + 16 * (i + 1)];
        entry.fill(0);
        let Some(p) = parts.get(i) else { continue };
        let lba = p.start / SECTOR;
        let sectors = p.size / SECTOR;
        if lba > u32::MAX as u64 || sectors > u32::MAX as u64 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput,
                                      "partition beyond 2 TiB, too big for an MBR"));
        }
        entry[0] = if p.bootable { 0x80 } else { 0 };
        entry[1..4].copy_from_slice(&[0xfe, 0xff, 0xff]);
        entry[4] = p.kind.mbr_type();
        entry[5..8].copy_from_slice(&[0xfe, 0xff, 0xff]);
        entry[8..12].copy_from_slice(&(lba as u32).to_le_bytes());
        entry[12..16].copy_from_slice(&(sectors as u32).to_le_bytes());
    }
    mbr[510] = 0x55;
    mbr[511] = 0xaa;
    file.write_all_at(&mbr, 0)
}
