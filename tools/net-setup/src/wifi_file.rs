//! Wi-Fi settings from a file (redox-rpi #1337): `wifi.txt` with
//! `ssid=` and `psk=` lines, read from any path (`net-setup wifi from`) or
//! taken from the boot partition at boot (`net-setup wifi from-card`).
//!
//! Nothing from the file ever goes into a message: errors name the line
//! and what is wrong with it, never the text.
//!
//! The boot partition holds `kernel8.img` and `initramfs`, so it is opened
//! for reading first, and for writing only when a valid file was found. The
//! file's content is then overwritten with zeros and synced, and the file is
//! deleted. A file of only zero bytes is what a power cut between the two
//! leaves: it is deleted without being read as settings.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};

/// The boot partition: always the first partition of the SD card.
pub const BOOT_PARTITION: &str = "/scheme/disk.mmc/0p0";

/// Larger files are no settings file.
pub const MAX_LEN: u64 = 4096;

/// The settings of a file.
#[derive(Debug, PartialEq, Eq)]
pub struct Settings {
    pub ssid: String,
    pub psk: String,
}

/// `wifi.txt`, in any case; also `wifi.txt.txt`, since Windows hides the
/// ending and adds its own.
pub fn is_wifi_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "wifi.txt" || name == "wifi.txt.txt"
}

/// macOS's companion file of `wifi.txt` (`._wifi.txt`), removed with it.
fn is_companion(name: &str) -> bool {
    name.strip_prefix("._").is_some_and(is_wifi_file)
}

/// The text of the file: UTF-8 with or without BOM, or UTF-16 with a BOM
/// (Notepad's "Unicode").
fn decode(bytes: &[u8]) -> Result<String, String> {
    let utf16 = |be: bool| {
        if bytes.len() % 2 != 0 {
            return Err("UTF-16 text with an odd number of bytes".to_string());
        }
        let units = bytes[2..].chunks(2).map(|p| if be { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) });
        char::decode_utf16(units).collect::<Result<String, _>>().map_err(|_| "UTF-16 text that is not valid".to_string())
    };
    match bytes {
        [0xff, 0xfe, ..] => utf16(false),
        [0xfe, 0xff, ..] => utf16(true),
        _ => {
            let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
            String::from_utf8(bytes.to_vec()).map_err(|_| "not text (UTF-8 or UTF-16)".to_string())
        }
    }
}

/// Reads the settings. The error says which line and what is wrong, never
/// what the file says.
pub fn parse(bytes: &[u8]) -> Result<Settings, String> {
    let text = decode(bytes)?;
    if text.starts_with("{\\rtf") {
        return Err("the file is rich text (RTF); save it as plain text".to_string());
    }
    let (mut ssid, mut psk) = (None, None);
    for (n, line) in text.split('\n').enumerate() {
        let n = n + 1;
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {n}: no `=`; lines are ssid=... and psk=..."));
        };
        let value = value.trim();
        // One pair of quotes around the value goes, so it can start or end
        // with a space.
        let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
        let slot = match key.trim().to_ascii_lowercase().as_str() {
            "ssid" => &mut ssid,
            "psk" => &mut psk,
            _ => return Err(format!("line {n}: unknown key; only ssid and psk")),
        };
        if slot.is_some() {
            return Err(format!("line {n}: {} a second time", key.trim().to_ascii_lowercase()));
        }
        *slot = Some(value.to_string());
    }
    let Some(ssid) = ssid else {
        return Err("no ssid=... line".to_string());
    };
    let psk = psk.unwrap_or_default();
    crate::check_wifi(ssid.as_bytes(), psk.as_bytes())?;
    Ok(Settings { ssid, psk })
}

/// The disk with byte access on whole-block reads and writes. Every write
/// goes to the disk at once, in the order the crate makes it.
struct Disk {
    file: File,
    pos: u64,
    size: u64,
}

impl Disk {
    fn open(path: &str, write: bool) -> io::Result<Disk> {
        let file = OpenOptions::new().read(true).write(write).open(path)?;
        Ok(Disk { file, pos: 0, size: 512 })
    }

    fn block(&mut self, n: u64) -> io::Result<Vec<u8>> {
        let mut data = vec![0; self.size as usize];
        self.file.seek(SeekFrom::Start(n * self.size))?;
        self.file.read_exact(&mut data)?;
        Ok(data)
    }
}

impl Read for Disk {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.pos / self.size;
        let skip = (self.pos % self.size) as usize;
        let block = self.block(n)?;
        let len = (block.len() - skip).min(buf.len());
        buf[..len].copy_from_slice(&block[skip..skip + len]);
        self.pos += len as u64;
        Ok(len)
    }
}

#[cfg(test)]
thread_local! {
    /// Writes left before a simulated power cut; None: no cut.
    static WRITES_LEFT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

impl Write for Disk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(test)]
        if let Some(left) = WRITES_LEFT.get() {
            if left == 0 {
                return Err(io::Error::other("power cut"));
            }
            WRITES_LEFT.set(Some(left - 1));
        }
        let n = self.pos / self.size;
        let skip = (self.pos % self.size) as usize;
        let mut block = self.block(n)?;
        let len = (block.len() - skip).min(buf.len());
        block[skip..skip + len].copy_from_slice(&buf[..len]);
        self.file.seek(SeekFrom::Start(n * self.size))?;
        self.file.write_all(&block)?;
        self.pos += len as u64;
        Ok(len)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}

impl Seek for Disk {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.pos = match from {
            SeekFrom::Start(n) => n,
            SeekFrom::Current(n) => self.pos.checked_add_signed(n).ok_or(io::ErrorKind::InvalidInput)?,
            SeekFrom::End(n) => {
                let end = self.file.seek(SeekFrom::End(0))?;
                end.checked_add_signed(n).ok_or(io::ErrorKind::InvalidInput)?
            }
        };
        Ok(self.pos)
    }
}

type Fs = fatfs::FileSystem<Disk>;

fn mount(path: &str, write: bool) -> io::Result<Fs> {
    let disk = Disk::open(path, write)?;
    fatfs::FileSystem::new(disk, fatfs::FsOptions::new())
}

/// The names in the root directory: the settings file (the first one
/// found, `wifi.txt` before `wifi.txt.txt`) and macOS companions.
fn names(fs: &Fs) -> io::Result<(Option<(String, u64)>, Vec<String>)> {
    let mut found: Option<(String, u64)> = None;
    let mut companions = Vec::new();
    for entry in fs.root_dir().iter() {
        let entry = entry?;
        let name = entry.file_name();
        if !entry.is_file() {
            continue;
        }
        if is_companion(&name) {
            companions.push(name);
        } else if is_wifi_file(&name) && found.as_ref().map_or(true, |(f, _)| f.len() > name.len()) {
            found = Some((name, entry.len()));
        }
    }
    Ok((found, companions))
}

/// What the boot partition held.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// No settings file.
    Nothing,
    /// What a power cut during the erase left behind (it starts with
    /// zeros); removed now.
    Leftover,
    /// Settings, from the file of that name.
    Settings(String, Settings),
}

/// Looks for the settings file on the FAT partition `path`, read only.
pub fn look(path: &str) -> Result<Found, String> {
    let fs = mount(path, false).map_err(|e| format!("boot partition: {e}"))?;
    let (found, _) = names(&fs).map_err(|e| format!("boot partition: {e}"))?;
    let Some((name, len)) = found else {
        return Ok(Found::Nothing);
    };
    if len > MAX_LEN {
        return Err(format!("{name}: {len} bytes, too large for a settings file; nothing changed"));
    }
    let mut bytes = Vec::new();
    fs.root_dir().open_file(&name).and_then(|mut f| f.read_to_end(&mut bytes)).map_err(|e| format!("{name}: {e}"))?;
    // `erase` writes zeros from the start, so a power cut in the middle of
    // a file longer than one block leaves zeros, then the rest of the text.
    // No settings file starts with a zero byte (UTF-16 needs its BOM), so a
    // leading zero means such a remnant: erase it, do not keep it (#1337).
    if bytes.first() == Some(&0) {
        return Ok(Found::Leftover);
    }
    parse(&bytes).map(|s| Found::Settings(name.clone(), s)).map_err(|e| format!("{name}: {e}; nothing changed"))
}

/// Overwrites the settings file with zeros, syncs, and deletes it and its
/// macOS companions; then unmounts and syncs again.
pub fn erase(path: &str) -> Result<String, String> {
    let fs = mount(path, true).map_err(|e| match e.raw_os_error() {
        Some(libc::ENOLCK) => "the boot partition is open for writing elsewhere (fatfsd?)".to_string(),
        _ => format!("boot partition: {e}"),
    })?;
    let (found, companions) = names(&fs).map_err(|e| format!("boot partition: {e}"))?;
    let root = fs.root_dir();
    // The companions first: after a power cut the settings file, even
    // zeroed, makes the next boot finish the job.
    for companion in companions {
        root.remove(&companion).map_err(|e| format!("{companion}: deleting: {e}"))?;
    }
    let mut name = String::from("the file");
    if let Some((found, len)) = found {
        name = found;
        let mut file = root.open_file(&name).map_err(|e| format!("{name}: {e}"))?;
        let zeros = vec![0; len as usize];
        file.write_all(&zeros).and_then(|()| file.flush()).map_err(|e| format!("{name}: overwriting: {e}"))?;
        drop(file);
        root.remove(&name).map_err(|e| format!("{name}: deleting: {e}"))?;
    }
    drop(root);
    fs.unmount().map_err(|e| format!("boot partition: {e}"))?;
    // The crate's unmount writes its last bytes; sync them too.
    OpenOptions::new().read(true).open(path).and_then(|f| f.sync_all()).map_err(|e| format!("boot partition: {e}"))?;
    Ok(name)
}

/// Whether the root file system is a copy in RAM (network boot): the
/// bootloader then hands over a live disk (`DISK_LIVE_SIZE`).
pub fn root_in_ram(env: &str) -> bool {
    env.lines().any(|line| line.strip_prefix("DISK_LIVE_SIZE=").is_some_and(|v| u64::from_str_radix(v.trim(), 16).is_ok_and(|n| n > 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &[u8]) -> Settings {
        parse(text).unwrap()
    }

    #[test]
    fn plain() {
        let s = ok(b"# comment\nssid=Example net\npsk=example passphrase\n");
        assert_eq!(s, Settings { ssid: "Example net".into(), psk: "example passphrase".into() });
    }

    #[test]
    fn editors() {
        let want = Settings { ssid: "Example".into(), psk: "abcdefgh".into() };
        assert_eq!(ok(b"ssid=Example\r\npsk=abcdefgh\r\n"), want);
        assert_eq!(ok(b"ssid=Example\npsk=abcdefgh"), want);
        assert_eq!(ok(b"\xef\xbb\xbfssid=Example\npsk=abcdefgh\n"), want);
        let le: Vec<u8> = [0xff, 0xfe].into_iter().chain("ssid=Example\r\npsk=abcdefgh\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(ok(&le), want);
        let be: Vec<u8> = [0xfe, 0xff].into_iter().chain("ssid=Example\npsk=abcdefgh".encode_utf16().flat_map(u16::to_be_bytes)).collect();
        assert_eq!(ok(&be), want);
        assert_eq!(ok(b"  SSID = Example \n Psk=abcdefgh\n\n"), want);
    }

    #[test]
    fn quotes_and_equals() {
        let s = ok(b"ssid=\" Example \"\npsk=ab=cd\"efgh\n");
        assert_eq!(s, Settings { ssid: " Example ".into(), psk: "ab=cd\"efgh".into() });
        assert_eq!(ok(b"ssid=\"\"x\"\"\n").ssid, "\"x\"");
    }

    #[test]
    fn open_network() {
        assert_eq!(ok(b"ssid=Open\n").psk, "");
        assert_eq!(ok(b"ssid=Open\npsk=\n").psk, "");
    }

    #[test]
    fn errors_hold_nothing_of_the_file() {
        let cases: &[(&[u8], &str)] = &[
            (b"ssid=Secretname\npsk=short\n", "passphrase of 5 characters, needs 8 to 63"),
            (b"ssid=Secretname\npsk=Secretpassword\nssid=Secretname\n", "line 3: ssid a second time"),
            (b"ssid=Secretname\nSecretpassword\n", "line 2: no `=`"),
            (b"Secretkey=Secretname\n", "line 1: unknown key"),
            (b"psk=Secretpassword\n", "no ssid=... line"),
            (b"ssid=\n", "network name of 0 bytes"),
            (b"{\\rtf1\\ansi ssid=Secretname}", "rich text (RTF)"),
            (b"ssid=Secret\xffname\n", "not text"),
            (&[0xff, 0xfe, 0x41], "odd number"),
        ];
        for (text, want) in cases {
            let err = parse(text).unwrap_err();
            assert!(err.contains(want), "{err:?} lacks {want:?}");
            assert!(!err.contains("Secret"), "{err:?}");
        }
        let long = format!("ssid={}\n", "x".repeat(33));
        assert!(parse(long.as_bytes()).unwrap_err().contains("33 bytes"));
    }

    #[test]
    fn names() {
        for n in ["wifi.txt", "WIFI.TXT", "Wifi.txt.txt"] {
            assert!(is_wifi_file(n), "{n}");
        }
        for n in ["wifi", "wifi.txt.bak", "._wifi.txt", "mywifi.txt"] {
            assert!(!is_wifi_file(n), "{n}");
        }
        assert!(is_companion("._wifi.txt") && is_companion("._WIFI.TXT.txt") && !is_companion("wifi.txt"));
    }

    #[test]
    fn ram_root() {
        assert!(root_in_ram("A=1\nDISK_LIVE_ADDR=0000000040000000\nDISK_LIVE_SIZE=0000000002000000\n"));
        assert!(!root_in_ram("REDOXFS_BLOCK=0000000000000000\n"));
        assert!(!root_in_ram("DISK_LIVE_SIZE=0000000000000000\n"));
    }

    /// A FAT partition image in a file, with these files in its root.
    fn image(kind: fatfs::FatType, size: u64, files: &[(&str, &[u8])]) -> Image {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("net-setup-test-{}-{n}.img", std::process::id()));
        let path = Image(path.to_str().unwrap().to_string());
        {
            let mut disk = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path.0).unwrap();
            disk.set_len(size).unwrap();
            fatfs::format_volume(&mut disk, fatfs::FormatVolumeOptions::new().fat_type(kind)).unwrap();
            let fs = fatfs::FileSystem::new(disk, fatfs::FsOptions::new()).unwrap();
            fs.root_dir().create_file("kernel8.img").unwrap().write_all(&vec![0x5a; 70_000]).unwrap();
            for (name, data) in files {
                fs.root_dir().create_file(name).unwrap().write_all(data).unwrap();
            }
            fs.root_dir().create_file("initramfs").unwrap().write_all(&vec![0xa5; 30_000]).unwrap();
            fs.unmount().unwrap();
        }
        path
    }

    /// A test image file, removed at the end.
    struct Image(String);

    impl Image {
        fn to_str(&self) -> Option<&str> {
            Some(&self.0)
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// The bytes of a file on the image, or None.
    fn content(path: &str, name: &str) -> Option<Vec<u8>> {
        let fs = mount(path, false).unwrap();
        let mut bytes = Vec::new();
        fs.root_dir().open_file(name).ok()?.read_to_end(&mut bytes).unwrap();
        Some(bytes)
    }

    fn taken_on(kind: fatfs::FatType, size: u64) {
        let text = b"ssid=Example\r\npsk=abcdefgh\r\n";
        let img = image(kind, size, &[("WiFi.txt", text), ("._wifi.txt", b"mac resource")]);
        let path = img.to_str().unwrap();
        let raw_before = std::fs::read(path).unwrap();
        assert!(raw_before.windows(8).any(|w| w == b"abcdefgh"));
        let want = Settings { ssid: "Example".into(), psk: "abcdefgh".into() };
        assert_eq!(look(path), Ok(Found::Settings("WiFi.txt".into(), want)));
        assert_eq!(std::fs::read(path).unwrap(), raw_before, "looking wrote to the disk");
        assert_eq!(erase(path), Ok("WiFi.txt".into()));
        assert_eq!(content(path, "WiFi.txt"), None);
        assert_eq!(content(path, "._wifi.txt"), None);
        assert_eq!(content(path, "kernel8.img"), Some(vec![0x5a; 70_000]));
        assert_eq!(content(path, "initramfs"), Some(vec![0xa5; 30_000]));
        let raw = std::fs::read(path).unwrap();
        assert!(!raw.windows(8).any(|w| w == b"abcdefgh"), "the passphrase is still on the disk");
        assert_eq!(look(path), Ok(Found::Nothing));
        let fs = mount(path, false).unwrap();
        assert!(!fs.read_status_flags().unwrap().dirty(), "left marked dirty");
    }

    #[test]
    fn taken_fat12() {
        taken_on(fatfs::FatType::Fat12, 4 << 20);
    }

    #[test]
    fn taken_fat16() {
        taken_on(fatfs::FatType::Fat16, 32 << 20);
    }

    #[test]
    fn taken_fat32() {
        taken_on(fatfs::FatType::Fat32, 64 << 20);
    }

    /// What a boot does with the partition: take, or finish the job.
    fn boot(path: &str) {
        match look(path).unwrap() {
            Found::Nothing => {}
            Found::Leftover | Found::Settings(..) => {
                erase(path).unwrap();
            }
        }
    }

    fn free(path: &str) -> u32 {
        mount(path, false).unwrap().stats().unwrap().free_clusters()
    }

    /// Fills the free space with a new file: a cluster that is marked free
    /// but still part of a file would show up as damage there. (The free
    /// count against a run without a cut finds that too; this is the proof
    /// for the last cut.)
    fn fill_and_check(path: &str) {
        let fs = mount(path, true).unwrap();
        let stats = fs.stats().unwrap();
        let bytes = u64::from(stats.free_clusters()) * u64::from(stats.cluster_size());
        let mut f = fs.root_dir().create_file("fill").unwrap();
        let chunk = vec![0xee; 1 << 16];
        let mut left = bytes;
        while left > 0 {
            let n = left.min(chunk.len() as u64) as usize;
            f.write_all(&chunk[..n]).unwrap();
            left -= n as u64;
        }
        drop(f);
        drop(fs);
        assert_eq!(content(path, "kernel8.img"), Some(vec![0x5a; 70_000]));
        assert_eq!(content(path, "initramfs"), Some(vec![0xa5; 30_000]));
    }

    /// A power cut at each write of `erase`; the next boot must finish the
    /// job and leave the boot files whole.
    fn power_cut_on(kind: fatfs::FatType, size: u64) {
        power_cut_with(kind, size, b"ssid=Example\npsk=abcdefgh\n", 0);
    }

    /// The same with `wifi.txt` holding `text`; the passphrase is `abcdefgh`.
    /// FAT frees a file's clusters one FAT write at a time, so a cut while a
    /// file of several clusters is deleted may leave up to `may_leak` of
    /// them used by no file (lost space, as fsck says; nothing of the
    /// text). Never more free clusters than without a cut: none freed twice.
    fn power_cut_with(kind: fatfs::FatType, size: u64, text: &[u8], may_leak: u32) {
        let files: &[(&str, &[u8])] = &[("wifi.txt", text), ("._wifi.txt", b"mac resource")];
        let reference = image(kind, size, files);
        erase(reference.to_str().unwrap()).unwrap();
        let want_free = free(reference.to_str().unwrap());
        let mut last = None;
        for n in 0.. {
            let img = image(kind, size, files);
            let path = img.to_str().unwrap();
            WRITES_LEFT.set(Some(n));
            let first = erase(path);
            WRITES_LEFT.set(None);
            if first.is_ok() {
                assert!(n > 3, "erase needs only {n} writes?");
                break;
            }
            boot(path);
            assert_eq!(look(path), Ok(Found::Nothing), "cut after {n} writes");
            assert_eq!(content(path, "wifi.txt"), None, "cut after {n} writes");
            assert_eq!(content(path, "._wifi.txt"), None, "cut after {n} writes");
            let raw = std::fs::read(path).unwrap();
            assert!(!raw.windows(8).any(|w| w == b"abcdefgh"), "cut after {n} writes: passphrase left");
            let have = free(path);
            assert!(have <= want_free, "cut after {n} writes: clusters freed twice");
            assert!(want_free - have <= may_leak, "cut after {n} writes: {} clusters lost", want_free - have);
            assert_eq!(content(path, "kernel8.img"), Some(vec![0x5a; 70_000]));
            assert_eq!(content(path, "initramfs"), Some(vec![0xa5; 30_000]));
            last = Some(img);
        }
        fill_and_check(last.unwrap().to_str().unwrap());
    }

    #[test]
    fn power_cut_fat32() {
        power_cut_on(fatfs::FatType::Fat32, 40 << 20);
    }

    #[test]
    fn power_cut_fat16() {
        power_cut_on(fatfs::FatType::Fat16, 16 << 20);
    }

    /// A file of several blocks, the passphrase in the last one: a cut
    /// between the blocks of the erase leaves zeros and then the
    /// passphrase, which the next boot must erase too (Quality, #1337).
    #[test]
    fn power_cut_long_file() {
        let mut text = b"# Wi-Fi for the Pi, written by hand.\n".repeat(60);
        text.extend_from_slice(b"ssid=Example\npsk=abcdefgh\n");
        assert!(text.len() > 3 * 512);
        let clusters = text.len().div_ceil(512) as u32;
        power_cut_with(fatfs::FatType::Fat16, 16 << 20, &text, clusters);
        power_cut_with(fatfs::FatType::Fat32, 40 << 20, &text, clusters);
    }

    #[test]
    fn bad_file_stays() {
        let img = image(fatfs::FatType::Fat16, 16 << 20, &[("wifi.txt", b"ssid=Example\npsk=short\n")]);
        let path = img.to_str().unwrap();
        let err = look(path).unwrap_err();
        assert!(err.starts_with("wifi.txt: passphrase of 5") && err.ends_with("nothing changed"), "{err}");
        assert!(content(path, "wifi.txt").is_some());
    }

    #[test]
    fn leftover_and_choice() {
        let img = image(fatfs::FatType::Fat16, 16 << 20, &[("wifi.txt", &[0; 30])]);
        assert_eq!(look(img.to_str().unwrap()), Ok(Found::Leftover));
        // Zeros, then text: the rest of a cut erase.
        let mut part = vec![0; 512];
        part.extend_from_slice(b"psk=abcdefgh\n");
        let img = image(fatfs::FatType::Fat16, 16 << 20, &[("wifi.txt", &part)]);
        assert_eq!(look(img.to_str().unwrap()), Ok(Found::Leftover));
        // UTF-16 holds zero bytes too, but starts with its BOM.
        let utf16: Vec<u8> = [0xfeff_u16].into_iter().chain("ssid=Example\npsk=abcdefgh\n".encode_utf16()).flat_map(u16::to_le_bytes).collect();
        let img = image(fatfs::FatType::Fat16, 16 << 20, &[("wifi.txt", &utf16)]);
        assert!(matches!(look(img.to_str().unwrap()), Ok(Found::Settings(_, s)) if s.ssid == "Example"));
        let img = image(fatfs::FatType::Fat16, 16 << 20, &[("wifi.txt.txt", b"ssid=Second\n"), ("wifi.txt", b"ssid=First\n")]);
        assert!(matches!(look(img.to_str().unwrap()), Ok(Found::Settings(n, s)) if n == "wifi.txt" && s.ssid == "First"));
        let img = image(fatfs::FatType::Fat16, 16 << 20, &[("other.txt", b"ssid=First\n")]);
        assert_eq!(look(img.to_str().unwrap()), Ok(Found::Nothing));
        let big = vec![b'#'; 5000];
        let img = image(fatfs::FatType::Fat16, 16 << 20, &[("wifi.txt", &big)]);
        assert!(look(img.to_str().unwrap()).unwrap_err().contains("5000 bytes, too large"));
    }
}
