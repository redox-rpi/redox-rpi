//! `tz`: show or change the time zone (#714).
//!
//! `/etc/localtime` is a link to the zone's file in `/usr/share/zoneinfo`,
//! as on Linux. relibc takes the zone's name from the link, Rust programs
//! such as uutils `date` read the file.
//!
//! On an image whose root is in RAM (network boot) a change of the link is
//! lost at the next boot, so `tz` also writes the zone's name to
//! `/scheme/data/timezone` when the data partition is mounted, and
//! `tz --boot` (unit 61_tz) sets the link from it at boot.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::exit;

const LOCALTIME: &str = "/etc/localtime";
const ZONEINFO: &str = "/usr/share/zoneinfo";
const DATA_DIR: &str = "/scheme/data";
const SAVED: &str = "/scheme/data/timezone";

fn usage() -> ! {
    eprintln!(
        "usage: tz              show the time zone\n       \
         tz ZONE         change it, e.g. tz Europe/London (as root)\n       \
         tz --list       list the zones in {ZONEINFO}\n       \
         tz --boot       set the zone saved in {SAVED} (at boot)"
    );
    exit(2);
}

/// The zone name of `/etc/localtime`, from its link target.
fn current() -> Option<String> {
    let target = fs::read_link(LOCALTIME).ok()?;
    let target = target.to_str()?;
    let name = target
        .strip_prefix(ZONEINFO)
        .map(|rest| rest.trim_start_matches('/'))
        .unwrap_or(target);
    Some(name.to_string())
}

/// A zone name is a relative path of plain parts, such as `Europe/London`.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".." && !part.starts_with('-'))
}

/// True if `path` is a TZif file (a zone file, not a table or a directory).
fn is_zone_file(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    match fs::File::open(path) {
        Ok(mut file) => file.read_exact(&mut magic).is_ok() && &magic == b"TZif",
        Err(_) => false,
    }
}

fn list(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // posix/ and right/ are copies of the same zones on Linux systems.
        if prefix.is_empty() && (name == "posix" || name == "right") {
            continue;
        }
        let path = entry.path();
        let full = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if path.is_dir() {
            list(&path, &full, out);
        } else if is_zone_file(&path) {
            out.push(full);
        }
    }
}

/// Point `/etc/localtime` to the zone's file. The new link is made next to
/// the old one and renamed over it, so there is no moment without a zone.
fn set_link(name: &str) -> Result<(), String> {
    let file: PathBuf = Path::new(ZONEINFO).join(name);
    if !is_zone_file(&file) {
        return Err(format!(
            "no zone file {}: `tz --list` shows the zones installed; \
             all others come with `pkg install zoneinfo-all`",
            file.display()
        ));
    }
    if current().as_deref() == Some(name) {
        return Ok(());
    }
    let tmp = format!("{LOCALTIME}.tz-new");
    let _ = fs::remove_file(&tmp);
    std::os::unix::fs::symlink(&file, &tmp).map_err(|err| format!("{tmp}: {err}"))?;
    fs::rename(&tmp, LOCALTIME).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("{LOCALTIME}: {err}")
    })
}

fn set(name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err(format!("not a zone name: {name}"));
    }
    set_link(name)?;
    // Keep it for the next boot where the data partition is mounted.
    if Path::new(DATA_DIR).is_dir() {
        let tmp = format!("{SAVED}.new");
        fs::write(&tmp, format!("{name}\n"))
            .and_then(|()| fs::rename(&tmp, SAVED))
            .map_err(|err| format!("{SAVED}: {err} (the zone is set until the next boot)"))?;
    }
    Ok(())
}

fn boot() -> Result<(), String> {
    let saved = match fs::read_to_string(SAVED) {
        Ok(text) => text.trim().to_string(),
        // No saved zone: the image's default stays.
        Err(_) => return Ok(()),
    };
    if !valid_name(&saved) {
        return Err(format!("{SAVED}: not a zone name: {saved}"));
    }
    set_link(&saved)?;
    println!("tz: time zone {saved} (from {SAVED})");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {
            match current() {
                Some(name) => println!("{name}"),
                None => println!("UTC (no {LOCALTIME})"),
            }
            Ok(())
        }
        ["--list"] | ["-l"] => {
            let mut zones = Vec::new();
            list(Path::new(ZONEINFO), "", &mut zones);
            zones.sort();
            for zone in zones {
                println!("{zone}");
            }
            Ok(())
        }
        ["--boot"] => boot(),
        ["--help"] | ["-h"] => usage(),
        [name] if !name.starts_with('-') => set(name),
        _ => usage(),
    };
    if let Err(err) = result {
        eprintln!("tz: {err}");
        exit(1);
    }
}
