//! Bluetooth adapters (redox-rpi #1497 decision 5): each transport driver
//! serves a scheme `hci<n>`, the first number that is free, with the files
//! `data` (H4 packets, one per read or write), `ctl` and `log`. `bcm-hcid`
//! is the Pi's (the chip on the mini UART), `hci-tcpd` a test one. `btd`
//! and `bt` find the adapters here and know no chip or board.
//!
//! `ctl` reads as `key value` lines; keys are only ever added, never
//! renamed: `transport`, `ready` (`yes` or `no`), `starts`, `speed` (baud
//! or `-`), then what the transport adds (`firmware`, `error`). It takes
//! `power on`, `power off` and `reset [baud]`.

use std::collections::BTreeMap;
use std::fs;
use std::io;

use crate::hci::error;

pub const SCHEMES: &str = "/scheme";
/// The highest adapter number a transport tries.
pub const MAX_ADAPTERS: u32 = 16;

/// A line written to `ctl`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    PowerOn,
    PowerOff,
    /// Start again; with a rate for the UART if one is given.
    Reset(Option<u32>),
}

pub fn parse_command(line: &str) -> Option<Command> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words[..] {
        ["power", "on"] => Some(Command::PowerOn),
        ["power", "off"] => Some(Command::PowerOff),
        ["reset"] => Some(Command::Reset(None)),
        ["reset", rate] => rate.parse().ok().filter(|r| (9600..=4_000_000).contains(r)).map(|r| Command::Reset(Some(r))),
        _ => None,
    }
}

/// The number of a scheme name `hci<n>`.
pub fn adapter_number(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("hci")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || (digits.len() > 1 && digits.starts_with('0')) {
        return None;
    }
    digits.parse().ok()
}

/// The scheme name of adapter `n`.
pub fn adapter_name(n: u32) -> String {
    format!("hci{n}")
}

pub fn data_path(name: &str) -> String {
    format!("{SCHEMES}/{name}/data")
}

pub fn ctl_path(name: &str) -> String {
    format!("{SCHEMES}/{name}/ctl")
}

pub fn log_path(name: &str) -> String {
    format!("{SCHEMES}/{name}/log")
}

/// The adapter names among `names`, by number.
pub fn adapters_in<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut found: Vec<(u32, String)> = names.into_iter().filter_map(|n| adapter_number(n).map(|k| (k, n.to_string()))).collect();
    found.sort();
    found.into_iter().map(|(_, n)| n).collect()
}

/// The adapters there are now, by number.
pub fn adapters() -> Vec<String> {
    let names: Vec<String> = fs::read_dir(SCHEMES)
        .map(|dir| dir.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    adapters_in(names.iter().map(String::as_str))
}

/// `key value` lines; a line without a value has an empty one.
pub fn parse_ctl(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            (!key.is_empty()).then(|| (key.to_string(), value.trim().to_string()))
        })
        .collect()
}

pub fn format_ctl(fields: &[(&str, String)]) -> String {
    fields.iter().map(|(k, v)| format!("{k} {v}\n")).collect()
}

pub fn read_ctl(name: &str) -> io::Result<BTreeMap<String, String>> {
    fs::read_to_string(ctl_path(name)).map(|text| parse_ctl(&text))
}

pub fn is_ready(name: &str) -> bool {
    read_ctl(name).is_ok_and(|ctl| ctl.get("ready").is_some_and(|v| v == "yes"))
}

/// Writes one line to the adapter's `ctl`; the transport works on it before
/// the write returns.
pub fn command(name: &str, line: &str) -> io::Result<()> {
    fs::write(ctl_path(name), line).map_err(|err| {
        let why = read_ctl(name).ok().and_then(|ctl| ctl.get("error").cloned()).unwrap_or_default();
        error(format!("{name}: {line}: {err}{}", if why.is_empty() { String::new() } else { format!(" ({why})") }))
    })
}

/// The first adapter that is ready, else the first one.
pub fn choose() -> Option<String> {
    let all = adapters();
    all.iter().find(|name| is_ready(name)).or(all.first()).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(adapter_number("hci0"), Some(0));
        assert_eq!(adapter_number("hci12"), Some(12));
        assert_eq!(adapter_number("hci"), None);
        assert_eq!(adapter_number("hci01"), None);
        assert_eq!(adapter_number("hcix"), None);
        assert_eq!(adapter_number("btuart"), None);
        assert_eq!(adapters_in(["bt", "hci10", "hci1", "btuart", "hci0"]), ["hci0", "hci1", "hci10"]);
        assert_eq!(data_path(&adapter_name(1)), "/scheme/hci1/data");
    }

    #[test]
    fn commands() {
        assert_eq!(parse_command("power on\n"), Some(Command::PowerOn));
        assert_eq!(parse_command(" power  off "), Some(Command::PowerOff));
        assert_eq!(parse_command("reset"), Some(Command::Reset(None)));
        assert_eq!(parse_command("reset 921600"), Some(Command::Reset(Some(921_600))));
        assert_eq!(parse_command("reset 12"), None);
        assert_eq!(parse_command("power"), None);
    }

    #[test]
    fn ctl_lines() {
        let text = format_ctl(&[("transport", "bcm-uart".into()), ("ready", "yes".into()), ("speed", "919117".into())]);
        assert_eq!(text, "transport bcm-uart\nready yes\nspeed 919117\n");
        let ctl = parse_ctl(&(text + "error\n"));
        assert_eq!(ctl["ready"], "yes");
        assert_eq!(ctl["speed"], "919117");
        assert_eq!(ctl["error"], "");
    }
}
