//! The parts of sysupdate that do not touch the system: reading
//! `system.toml` and pkg's `packages.toml`, choosing the free boot slot and
//! writing the free slot's `cmdline.txt` and `tryboot.txt`
//! (redox-rpi#1515, docs/topics/system-update.md).

use std::collections::BTreeMap;

/// The packages that move together as one system version: the ones pkg
/// protects, plus the boot files. pkg's list names upstream's
/// `base-initfs` and `pkg`; in our builds the initfs is part of `base`
/// (`/usr/lib/boot/initfs`) and pkg's package is `pkgutils`.
pub const SYSTEM_SET: &[&str] = &[
    "kernel",
    "base",
    "relibc",
    "ion",
    "pkgutils",
    "libgcc",
    "libstdcxx",
    "rpi-boot-stub",
];

/// One release's system version, as the release publishes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemToml {
    /// The build ID, also written to `slots/<x>/system-version`.
    pub version: String,
    /// An optional `/etc/pkg.d` line (e.g. `flat https://…`) to install
    /// from; without it the running system's repositories are used.
    pub repository: Option<String>,
    /// Package name to blake3, as in the repository's `<name>.toml`.
    pub packages: BTreeMap<String, String>,
}

/// Splits a TOML line into key and string value. Only what system.toml and
/// packages.toml use: `key = "value"` with an optional comment after it.
fn key_string(line: &str) -> Option<(String, String)> {
    let (key, rest) = line.split_once('=')?;
    let key = unquote(key.trim())?;
    let rest = rest.trim();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some((key, rest[..end].to_string()))
}

/// A bare or quoted TOML key.
fn unquote(key: &str) -> Option<String> {
    if let Some(inner) = key.strip_prefix('"').and_then(|k| k.strip_suffix('"')) {
        return Some(inner.to_string());
    }
    if !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some(key.to_string())
    } else {
        None
    }
}

/// The table name of a `[table]` line, e.g. `installed.base-initfs`.
fn table(line: &str) -> Option<Vec<String>> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    if inner.starts_with('[') {
        return None;
    }
    inner.split('.').map(|p| unquote(p.trim())).collect()
}

fn content_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines()
        .enumerate()
        .map(|(n, l)| (n + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
}

impl SystemToml {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut version = None;
        let mut repository = None;
        let mut packages = BTreeMap::new();
        let mut section: Vec<String> = Vec::new();
        for (n, line) in content_lines(text) {
            if line.starts_with('[') {
                section = table(line).ok_or(format!("line {n}: bad table {line}"))?;
                continue;
            }
            let (key, value) =
                key_string(line).ok_or(format!("line {n}: expected key = \"value\""))?;
            match section.as_slice() {
                [] if key == "version" => version = Some(value),
                [] if key == "repository" => repository = Some(value),
                [] => return Err(format!("line {n}: unknown key {key}")),
                [s] if s == "packages" => {
                    if value.len() != 64 || !value.chars().all(|c| c.is_ascii_hexdigit()) {
                        return Err(format!("line {n}: {key}: not a blake3 hash"));
                    }
                    packages.insert(key, value);
                }
                _ => return Err(format!("line {n}: unknown table {}", section.join("."))),
            }
        }
        let version = version.ok_or("no version")?;
        if version.is_empty() || version.contains(char::is_whitespace) {
            return Err(format!("bad version {version:?}"));
        }
        let missing: Vec<&str> = SYSTEM_SET
            .iter()
            .copied()
            .filter(|p| !packages.contains_key(*p))
            .collect();
        if !missing.is_empty() {
            return Err(format!("[packages] lacks {}", missing.join(", ")));
        }
        Ok(SystemToml {
            version,
            repository,
            packages,
        })
    }
}

/// blake3 per installed package from pkg's `etc/pkg/packages.toml`.
pub fn installed_hashes(packages_toml: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut section: Vec<String> = Vec::new();
    for (_, line) in content_lines(packages_toml) {
        if line.starts_with('[') {
            section = table(line).unwrap_or_default();
            continue;
        }
        if let [s, name] = section.as_slice() {
            if s == "installed" {
                if let Some((key, value)) = key_string(line) {
                    if key == "blake3" {
                        out.insert(name.clone(), value);
                    }
                }
            }
        }
    }
    out
}

/// Packages of the system set whose installed hash is not the wanted one.
pub fn hash_mismatches(
    wanted: &BTreeMap<String, String>,
    installed: &BTreeMap<String, String>,
) -> Vec<String> {
    wanted
        .iter()
        .filter_map(|(name, hash)| match installed.get(name) {
            Some(h) if h == hash => None,
            Some(h) => Some(format!("{name}: {} instead of {}", short(h), short(hash))),
            None => Some(format!("{name}: not installed")),
        })
        .collect()
}

/// Packages pkg installed into next/root beyond the system set: their
/// dependencies the set does not name. The set must be closed, or their
/// files would sit in next/root without being swapped (#1516).
pub fn outside_set(
    wanted: &BTreeMap<String, String>,
    installed: &BTreeMap<String, String>,
) -> Vec<String> {
    installed.keys().filter(|n| !wanted.contains_key(*n)).cloned().collect()
}

fn short(h: &str) -> &str {
    &h[..h.len().min(12)]
}

/// The boot slot `config.txt` starts by default, from `os_prefix=slots/<x>/`.
pub fn active_slot(config_txt: &str) -> Result<char, String> {
    let mut found = None;
    for line in config_txt.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("os_prefix=") {
            let slot = value
                .trim()
                .strip_prefix("slots/")
                .and_then(|s| s.strip_suffix('/'))
                .ok_or(format!("os_prefix={value} is not a boot slot"))?;
            match slot {
                "a" => found = Some('a'),
                "b" => found = Some('b'),
                _ => return Err(format!("unknown boot slot {slot}")),
            }
        } else if line.starts_with('[') && line != "[all]" {
            // Sections for other models ([pi4], [cm4], …) are not read:
            // the slot line is written once for [all] (#1527).
            break;
        }
    }
    found.ok_or_else(|| "config.txt has no os_prefix=slots/…/: this card has no boot slots".into())
}

pub fn other_slot(slot: char) -> char {
    if slot == 'a' {
        'b'
    } else {
        'a'
    }
}

/// `config.txt` with the slot switched: the content of `tryboot.txt`, and
/// later (step 6) of the new `config.txt`.
pub fn switch_config(config_txt: &str, slot: char) -> String {
    let mut out = String::with_capacity(config_txt.len());
    for line in config_txt.split_inclusive('\n') {
        if line.trim_start().starts_with("os_prefix=") {
            let end = if line.ends_with("\r\n") {
                "\r\n"
            } else if line.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            out.push_str(&format!("os_prefix=slots/{slot}/{end}"));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The slot's `cmdline.txt`: one line, with `BOOT_SLOT=` set to the slot.
pub fn slot_cmdline(cmdline: &str, slot: char) -> String {
    let mut words: Vec<String> = cmdline
        .split_whitespace()
        .filter(|w| !w.starts_with("BOOT_SLOT="))
        .map(str::to_string)
        .collect();
    words.push(format!("BOOT_SLOT={slot}"));
    words.join(" ") + "\n"
}

/// The free slot's `cmdline.txt`: `BOOT_SLOT=` and `SYSTEM_VERSION=`. The
/// initfs cannot read the FAT, so this is how sysswap (#1516) learns the
/// slot's version.
pub fn staged_cmdline(cmdline: &str, slot: char, version: &str) -> String {
    let rest: Vec<&str> = cmdline
        .split_whitespace()
        .filter(|w| !w.starts_with("SYSTEM_VERSION="))
        .collect();
    let line = slot_cmdline(&rest.join(" "), slot);
    format!("{} SYSTEM_VERSION={version}\n", line.trim_end())
}

/// Entries of a `.pkgar_head` file (pkg's `var/lib/packages/<name>.pkgar_head`):
/// the pkgar-core 0.2 header, 136 bytes with the entry count as u32 at 128,
/// then one 308-byte entry per file: blake3 at 0, mode at 48 and the
/// NUL-terminated path at 52. Each path comes with its blake3 and mode, the
/// key that says whether two versions of the file are the same.
pub fn pkgar_head_entries(head: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    const HEADER: usize = 136;
    const ENTRY: usize = 308;
    const PATH: usize = 52;
    if head.len() < HEADER {
        return Err("shorter than a pkgar header".into());
    }
    let count = u32::from_le_bytes(head[128..132].try_into().unwrap()) as usize;
    let end = count
        .checked_mul(ENTRY)
        .and_then(|n| n.checked_add(HEADER))
        .ok_or("entry count overflows")?;
    if head.len() < end {
        return Err(format!("{count} entries announced, {} bytes", head.len()));
    }
    let mut paths = Vec::with_capacity(count);
    for i in 0..count {
        let entry = &head[HEADER + i * ENTRY..HEADER + (i + 1) * ENTRY];
        let mut key = entry[..32].to_vec();
        key.extend_from_slice(&entry[48..52]);
        let raw = &entry[PATH..];
        let len = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
        let path = std::str::from_utf8(&raw[..len]).map_err(|_| format!("entry {i}: path not UTF-8"))?;
        let path = path.trim_start_matches('/');
        if path.is_empty() || path.split('/').any(|c| c == ".." || c == ".") {
            return Err(format!("entry {i}: bad path {path:?}"));
        }
        paths.push((path.to_string(), key));
    }
    Ok(paths)
}

/// Paths that never belong to the set: sysupdate's own directory and the
/// version file sysswap writes.
pub fn swapped(path: &str) -> bool {
    !(path.starts_with("var/lib/sysupdate/") || path == "usr/lib/redox-rpi/system-version")
}

/// A set's paths, each with the key that tells two versions apart.
pub type SetPaths = BTreeMap<String, Vec<u8>>;

/// The lists for sysswap: `files`, the paths that change between the old
/// and the new set or exist in only one of them; `absent`, those of them
/// the new set does not have; and `same`, the new set's paths that do not
/// change and need not move.
pub struct SwapLists {
    pub files: Vec<String>,
    pub absent: Vec<String>,
    pub same: Vec<String>,
}

pub fn swap_lists(new: &SetPaths, old: &SetPaths) -> SwapLists {
    let mut paths: Vec<&String> = new.keys().chain(old.keys()).filter(|p| swapped(p)).collect();
    paths.sort();
    paths.dedup();
    let mut l = SwapLists { files: Vec::new(), absent: Vec::new(), same: Vec::new() };
    for p in paths {
        match (new.get(p), old.get(p)) {
            (Some(a), Some(b)) if a == b => l.same.push(p.clone()),
            (Some(_), _) => l.files.push(p.clone()),
            (None, _) => {
                l.files.push(p.clone());
                l.absent.push(p.clone());
            }
        }
    }
    l
}

/// Files of a slot that sysupdate writes itself; everything else in the
/// active slot (devicetrees, overlays/) is copied as it is.
pub const SLOT_OWN_FILES: &[&str] = &["kernel8.img", "initramfs", "cmdline.txt", "system-version"];

#[cfg(test)]
mod tests {
    use super::*;

    const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn system(extra: &str) -> String {
        let mut s = String::from("# a release\nversion = \"v0.12.0\" # build ID\n");
        s.push_str(extra);
        s.push_str("[packages]\n");
        for p in SYSTEM_SET {
            s.push_str(&format!("{p} = \"{H}\"\n"));
        }
        s
    }

    #[test]
    fn system_toml() {
        let t = SystemToml::parse(&system("repository = \"flat https://example.org/v0.12.0\"\n")).unwrap();
        assert_eq!(t.version, "v0.12.0");
        assert_eq!(t.repository.as_deref(), Some("flat https://example.org/v0.12.0"));
        assert_eq!(t.packages.len(), SYSTEM_SET.len());
        assert_eq!(t.packages["pkgutils"], H);
        assert_eq!(SystemToml::parse(&system("")).unwrap().repository, None);
    }

    #[test]
    fn system_toml_errors() {
        let full = system("");
        let without_relibc: String = full
            .lines()
            .filter(|l| !l.starts_with("relibc"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(SystemToml::parse(&without_relibc).unwrap_err().contains("relibc"));
        assert!(SystemToml::parse(&full.replace(H, "abc")).unwrap_err().contains("blake3"));
        assert!(SystemToml::parse(&full.replace("version", "versio")).is_err());
        assert!(SystemToml::parse("[packages]\n").unwrap_err().contains("version"));
        assert!(SystemToml::parse(&system("[other]\nx = \"y\"\n")).is_err());
    }

    #[test]
    fn packages_toml() {
        let text = format!(
            "protected = [\"kernel\"]\n\n[pubkeys.local]\npkey = \"x\"\n\n\
             [installed.kernel]\nremote = \"192.0.2.1\"\nblake3 = \"{H}\"\nmanual = true\n\n\
             [installed.\"base-initfs\"]\nblake3 = \"{}\"\n",
            H.replace('0', "f")
        );
        let got = installed_hashes(&text);
        assert_eq!(got.len(), 2);
        assert_eq!(got["kernel"], H);
        let mut wanted = BTreeMap::new();
        wanted.insert("kernel".to_string(), H.to_string());
        wanted.insert("base-initfs".to_string(), H.to_string());
        wanted.insert("relibc".to_string(), H.to_string());
        let bad = hash_mismatches(&wanted, &got);
        assert_eq!(bad.len(), 2);
        assert!(bad[0].starts_with("base-initfs: f123"));
        assert_eq!(bad[1], "relibc: not installed");
        assert!(outside_set(&wanted, &got).is_empty());
        wanted.remove("kernel");
        assert_eq!(outside_set(&wanted, &got), ["kernel"]);
    }

    #[test]
    fn slot_choice() {
        let config = "arm_64bit=1\nos_prefix=slots/a/\nenable_uart=1\n[pi4]\nos_prefix=other/\n";
        assert_eq!(active_slot(config).unwrap(), 'a');
        assert_eq!(other_slot('a'), 'b');
        assert_eq!(other_slot('b'), 'a');
        assert_eq!(active_slot("[all]\nos_prefix=slots/b/\n").unwrap(), 'b');
        assert!(active_slot("arm_64bit=1\n").unwrap_err().contains("no boot slots"));
        assert!(active_slot("os_prefix=boot/\n").is_err());
        assert!(active_slot("os_prefix=slots/c/\n").is_err());
    }

    #[test]
    fn tryboot_txt() {
        let config = "arm_64bit=1\r\nos_prefix=slots/a/\r\nenable_uart=1\r\n";
        let t = switch_config(config, 'b');
        assert_eq!(t, "arm_64bit=1\r\nos_prefix=slots/b/\r\nenable_uart=1\r\n");
        assert_eq!(active_slot(&t).unwrap(), 'b');
        assert_eq!(switch_config("os_prefix=slots/b/", 'a'), "os_prefix=slots/a/");
    }

    fn head(entries: &[(&str, u8, u32)]) -> Vec<u8> {
        let mut h = vec![0u8; 136];
        h[128..132].copy_from_slice(&(entries.len() as u32).to_le_bytes());
        for (p, hash, mode) in entries {
            let mut e = vec![0u8; 308];
            e[..32].fill(*hash);
            e[48..52].copy_from_slice(&mode.to_le_bytes());
            e[52..52 + p.len()].copy_from_slice(p.as_bytes());
            h.extend(e);
        }
        h
    }

    #[test]
    fn pkgar_head() {
        let h = head(&[("usr/bin/ion", 1, 0o100755), ("usr/lib/boot/initfs", 2, 0o100644)]);
        let e = pkgar_head_entries(&h).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].0, "usr/bin/ion");
        assert_eq!(e[1].0, "usr/lib/boot/initfs");
        assert_ne!(e[0].1, e[1].1);
        let mode_only = pkgar_head_entries(&head(&[("usr/bin/ion", 1, 0o100644)])).unwrap();
        assert_ne!(e[0].1, mode_only[0].1);
        assert!(pkgar_head_entries(&h[..h.len() - 1]).is_err());
        assert!(pkgar_head_entries(&head(&[("usr/../etc/x", 0, 0)])).is_err());
        assert!(pkgar_head_entries(&[0u8; 10]).is_err());
    }

    #[test]
    fn lists() {
        let set = |v: &[(&str, u8)]| v.iter().map(|(p, k)| (p.to_string(), vec![*k])).collect::<SetPaths>();
        let new = set(&[("dev/null", 1), ("usr/bin/ion", 2), ("usr/lib/new.so", 3), ("var/lib/packages/ion.pkgar_head", 4)]);
        let old = set(&[
            ("dev/null", 1),
            ("usr/bin/ion", 9),
            ("usr/lib/old.so", 5),
            ("usr/lib/redox-rpi/system-version", 6),
            ("var/lib/sysupdate/x", 7),
            ("var/lib/packages/ion.pkgar_head", 8),
        ]);
        let l = swap_lists(&new, &old);
        assert_eq!(l.files, ["usr/bin/ion", "usr/lib/new.so", "usr/lib/old.so", "var/lib/packages/ion.pkgar_head"]);
        assert_eq!(l.absent, ["usr/lib/old.so"]);
        assert_eq!(l.same, ["dev/null"]);
        let l = swap_lists(&new, &new);
        assert!(l.files.is_empty() && l.absent.is_empty());
        assert_eq!(l.same.len(), 4);
    }

    #[test]
    fn cmdline_staged() {
        assert_eq!(
            staged_cmdline("REDOXFS_UUID=x BOOT_SLOT=a SYSTEM_VERSION=v1\n", 'b', "v2"),
            "REDOXFS_UUID=x BOOT_SLOT=b SYSTEM_VERSION=v2\n"
        );
    }

    #[test]
    fn cmdline() {
        assert_eq!(
            slot_cmdline("REDOXFS_UUID=x quiet BOOT_SLOT=a\n", 'b'),
            "REDOXFS_UUID=x quiet BOOT_SLOT=b\n"
        );
        assert_eq!(slot_cmdline("quiet", 'a'), "quiet BOOT_SLOT=a\n");
    }
}
