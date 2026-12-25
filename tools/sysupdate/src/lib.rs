//! The parts of sysupdate that do not touch the system: reading
//! `system.toml` and pkg's `packages.toml`, choosing the free boot slot and
//! writing the free slot's `cmdline.txt` and `tryboot.txt`
//! (redox-rpi#1515, docs/topics/system-update.md).

use std::collections::BTreeMap;

/// The packages that move together as one system version: the ones pkg
/// protects, plus the boot files.
pub const SYSTEM_SET: &[&str] = &[
    "kernel",
    "base",
    "base-initfs",
    "relibc",
    "ion",
    "pkg",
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
        assert_eq!(t.packages["base-initfs"], H);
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

    #[test]
    fn cmdline() {
        assert_eq!(
            slot_cmdline("REDOXFS_UUID=x quiet BOOT_SLOT=a\n", 'b'),
            "REDOXFS_UUID=x quiet BOOT_SLOT=b\n"
        );
        assert_eq!(slot_cmdline("quiet", 'a'), "quiet BOOT_SLOT=a\n");
    }
}
