//! Read or replace a file inside the RedoxFS partition of a Redox disk image,
//! or create a RedoxFS with a given UUID.
//!
//! Usage:
//!   redoxfs-file <image> get <path-in-redoxfs> <local-file>
//!   redoxfs-file <image> put <path-in-redoxfs> <local-file>
//!   redoxfs-file <file> mkfs <uuid> [<readme-file>]
//!
//! For get and put the RedoxFS partition is located through the GPT, and for
//! `put` a missing target file is created with the local file's permission
//! bits (without group/other write), so executables stay executable; an
//! existing one is truncated and overwritten and keeps its mode. `put` then
//! opens the image again, reads the file back and fails if it differs.
//! `mkfs` formats the whole file, so a fixed UUID lets Redox find the
//! filesystem on any disk (`redoxfs --uuid`), optionally with a README.txt.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::process::exit;
use std::time::{SystemTime, UNIX_EPOCH};

use redoxfs::{Disk, FileSystem, Node, TreePtr, BLOCK_SIZE};
use syscall::error::{Error, Result, EIO, ENOENT};

const SECTOR_SIZE: u64 = 512;

/// A partition of a disk image file, addressed in RedoxFS blocks.
struct PartitionDisk {
    file: File,
    offset: u64,
    size: u64,
}

impl Disk for PartitionDisk {
    unsafe fn read_at(&mut self, block: u64, buffer: &mut [u8]) -> Result<usize> {
        self.file
            .read_at(buffer, self.offset + block * BLOCK_SIZE)
            .map_err(|_| Error::new(EIO))
    }

    unsafe fn write_at(&mut self, block: u64, buffer: &[u8]) -> Result<usize> {
        self.file
            .write_at(buffer, self.offset + block * BLOCK_SIZE)
            .map_err(|_| Error::new(EIO))
    }

    fn size(&mut self) -> Result<u64> {
        Ok(self.size)
    }
}

struct Partition {
    name: String,
    first_lba: u64,
    last_lba: u64,
}

fn read_u32(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(buf[at..at + 4].try_into().unwrap())
}

fn read_u64(buf: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(buf[at..at + 8].try_into().unwrap())
}

fn gpt_partitions(file: &File) -> std::io::Result<Vec<Partition>> {
    let mut header = [0; SECTOR_SIZE as usize];
    file.read_exact_at(&mut header, SECTOR_SIZE)?;
    if &header[0..8] != b"EFI PART" {
        return Err(std::io::Error::other("no GPT header found"));
    }

    let entries_lba = read_u64(&header, 72);
    let entry_count = read_u32(&header, 80) as usize;
    let entry_size = read_u32(&header, 84) as usize;
    let mut entries = vec![0; entry_count * entry_size];
    file.read_exact_at(&mut entries, entries_lba * SECTOR_SIZE)?;

    let mut partitions = Vec::new();
    for entry in entries.chunks_exact(entry_size) {
        // Unused entries have an all-zero type GUID.
        if entry[0..16].iter().all(|&b| b == 0) {
            continue;
        }
        let name: Vec<u16> = entry[56..128]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        partitions.push(Partition {
            name: String::from_utf16_lossy(&name),
            first_lba: read_u64(entry, 32),
            last_lba: read_u64(entry, 40),
        });
    }
    Ok(partitions)
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("redoxfs-file: {msg}");
    exit(1);
}

fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let hex: Vec<u8> = text.bytes().filter(|&b| b != b'-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut uuid = [0; 16];
    for (byte, pair) in uuid.iter_mut().zip(hex.chunks_exact(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(uuid)
}

fn mkfs(path: &str, uuid: &str, readme: Option<&str>) {
    let uuid = parse_uuid(uuid).unwrap_or_else(|| fail(format!("invalid uuid {uuid}")));
    let readme = readme.map(|path| {
        std::fs::read(path).unwrap_or_else(|e| fail(format!("failed to read {path}: {e}")))
    });
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap_or_else(|e| fail(format!("failed to open {path}: {e}")));
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let disk = PartitionDisk { file, offset: 0, size };

    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mut fs = FileSystem::create(disk, None, now.as_secs(), now.subsec_nanos())
        .unwrap_or_else(|e| fail(format!("failed to create RedoxFS on {path}: {e}")));
    // The next commit writes the header, and with it the new UUID.
    fs.header.uuid = uuid;
    fs.tx(|tx| {
        if let Some(readme) = &readme {
            let node = tx.create_node(
                TreePtr::root(),
                "README.txt",
                Node::MODE_FILE | 0o644,
                now.as_secs(),
                now.subsec_nanos(),
            )?;
            tx.write_node(node.ptr(), 0, readme, now.as_secs(), now.subsec_nanos())?;
        }
        tx.sync(true)?;
        Ok(())
    })
    .unwrap_or_else(|e| fail(format!("failed to write RedoxFS on {path}: {e}")));
    println!("created RedoxFS on {path}, {} MiB", size / 1024 / 1024);
}

/// Opens the RedoxFS partition of a disk image; also returns its name.
fn open_image(image: &str, write: bool) -> (FileSystem<PartitionDisk>, String) {
    let file = OpenOptions::new()
        .read(true)
        .write(write)
        .open(image)
        .unwrap_or_else(|e| fail(format!("failed to open {image}: {e}")));

    let partitions =
        gpt_partitions(&file).unwrap_or_else(|e| fail(format!("failed to read partition table: {e}")));
    let Some(partition) = partitions.into_iter().find(|p| p.name.to_uppercase().contains("REDOX")) else {
        fail("no RedoxFS partition found");
    };
    let disk = PartitionDisk {
        file,
        offset: partition.first_lba * SECTOR_SIZE,
        size: (partition.last_lba + 1 - partition.first_lba) * SECTOR_SIZE,
    };

    // Only clean up (and thereby write) when we are going to modify the image.
    let fs = FileSystem::open(disk, None, None, write)
        .unwrap_or_else(|e| fail(format!("failed to open RedoxFS on partition {:?}: {e}", partition.name)));
    (fs, partition.name)
}

fn find(tx: &mut redoxfs::Transaction<PartitionDisk>, target: &str) -> Result<TreePtr<Node>> {
    let mut node_ptr = TreePtr::root();
    for name in target.split('/').filter(|s| !s.is_empty()) {
        node_ptr = tx.find_node(node_ptr, name)?.ptr();
    }
    Ok(node_ptr)
}

fn get(fs: &mut FileSystem<PartitionDisk>, target: &str) -> Result<Vec<u8>> {
    fs.tx(|tx| {
        let node_ptr = find(tx, target)?;
        let size = tx.read_tree(node_ptr)?.data().size();
        let mut data = vec![0; size as usize];
        // An atime of 0 never updates the node, so nothing is written.
        let read = tx.read_node(node_ptr, 0, &mut data, 0, 0)?;
        data.truncate(read);
        Ok(data)
    })
}

fn put(fs: &mut FileSystem<PartitionDisk>, target: &str, data: &[u8], perm: u16) -> Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    fs.tx(|tx| {
        // A missing file is created (the local file's mode without
        // group/other write, owner root) in its parent directory, which
        // must exist.
        let node_ptr = match find(tx, target) {
            Ok(ptr) => ptr,
            Err(e) if e.errno == ENOENT => {
                let (dir, name) = target.trim_end_matches('/').rsplit_once('/').unwrap_or(("", target));
                let parent = find(tx, dir)?;
                tx.create_node(parent, name, Node::MODE_FILE | perm, now.as_secs(), now.subsec_nanos())?
                    .ptr()
            }
            Err(e) => return Err(e),
        };
        tx.truncate_node(node_ptr, 0, now.as_secs(), now.subsec_nanos())?;
        // This redoxfs skips writing zeros behind the end of a file, and the
        // old content of the truncated file shows there again (#1275). So
        // write the whole length without zeros first, then the data over it.
        let fill = vec![0xff; data.len()];
        for bytes in [&fill[..], data] {
            let written = tx.write_node(node_ptr, 0, bytes, now.as_secs(), now.subsec_nanos())?;
            assert_eq!(written, bytes.len(), "short write");
        }
        Ok(())
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if matches!(args.len(), 4 | 5) && args[2] == "mkfs" {
        mkfs(&args[1], &args[3], args.get(4).map(String::as_str));
        return;
    }
    if args.len() != 5 || !matches!(args[2].as_str(), "get" | "put") {
        eprintln!("usage: redoxfs-file <image> get|put <path-in-redoxfs> <local-file>");
        eprintln!("       redoxfs-file <file> mkfs <uuid> [<readme-file>]");
        exit(1);
    }
    let (image, command, target, local) = (&args[1], &args[2], &args[3], &args[4]);

    if command == "get" {
        let (mut fs, _) = open_image(image, false);
        let data = get(&mut fs, target).unwrap_or_else(|e| fail(format!("failed to read {target}: {e}")));
        std::fs::write(local, &data).unwrap_or_else(|e| fail(format!("failed to write {local}: {e}")));
        println!("read {} bytes from {target}", data.len());
    } else {
        let data = std::fs::read(local).unwrap_or_else(|e| fail(format!("failed to read {local}: {e}")));
        let perm = std::fs::metadata(local)
            .map(|m| (m.permissions().mode() & 0o755) as u16)
            .unwrap_or(0o644);
        let (mut fs, partition) = open_image(image, true);
        put(&mut fs, target, &data, perm).unwrap_or_else(|e| fail(format!("failed to write {target}: {e}")));
        drop(fs);
        let (mut fs, _) = open_image(image, false);
        let back = get(&mut fs, target).unwrap_or_else(|e| fail(format!("failed to read {target} back: {e}")));
        if back != data {
            fail(format!("{target} in the image differs from {local} after writing"));
        }
        println!("wrote {} bytes to {target} on partition {partition:?}", data.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: usize = 128 * 1024;

    /// An empty RedoxFS in a file of its own, opened.
    fn new_fs(name: &str) -> (std::path::PathBuf, FileSystem<PartitionDisk>) {
        let path = std::env::temp_dir().join(format!("redoxfs-file-{}-{name}", std::process::id()));
        let size = 64 * 1024 * 1024;
        File::create(&path).unwrap().set_len(size).unwrap();
        let file = OpenOptions::new().read(true).write(true).open(&path).unwrap();
        let disk = PartitionDisk { file, offset: 0, size };
        let fs = FileSystem::create(disk, None, 1, 0).unwrap();
        (path, fs)
    }

    /// Zeros put over old content are zeros, at sizes around a record (#1275).
    #[test]
    fn put_zeros_over_old_content() {
        let (path, mut fs) = new_fs("zeros");
        for size in [1, 2000, 5000, RECORD - 1, RECORD, RECORD + 1, 3 * RECORD + 5000] {
            let name = format!("/file-{size}");
            let mut half = vec![b'n'; size / 2];
            half.resize(size, 0);
            // The shorter file in between leaves old records further back.
            for data in [vec![b'o'; size], vec![0; size], vec![b'o'; size], half, vec![b'o'; 10], vec![0; size]] {
                put(&mut fs, &name, &data, 0o644).unwrap();
                assert!(get(&mut fs, &name).unwrap() == data, "{size} bytes");
            }
        }
        drop(fs);
        std::fs::remove_file(path).unwrap();
    }
}
