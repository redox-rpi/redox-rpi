//! `wifi-set`: puts the Wi-Fi settings into the network setup file
//! `/etc/net/config.toml` for the Wi-Fi driver (`bcm2835-sdiod`, experiment
//! `wifi`, redox-rpi #26 and #927).
//!
//! `wifi-set` asks for the network name and the passphrase with the
//! terminal echo switched off, so neither shows on the console or in a
//! serial log, and writes `wifi = "on"`, `ssid` and `psk` into the
//! `[interface.wlan0]` section. Comments and the other sections stay as
//! they are; the file is written readable by root only. It prints only the
//! lengths. An empty passphrase means an open network. A test script on
//! the build host can feed the two lines over the serial console once each
//! prompt has appeared (`wifi-config.py --serial`).
//!
//! `wifi-set on` and `wifi-set off` only switch Wi-Fi. The driver reads the
//! switch when it starts, so a change takes effect at the next boot.

use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::process;

const CONFIG: &str = "/etc/net/config.toml";
const SECTION: &str = "[interface.wlan0]";

fn main() {
    let arg = std::env::args().nth(1);
    let old = match fs::read_to_string(CONFIG) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => fail(&format!("{CONFIG}: {e}"), 1),
    };
    let (keys, done) = match arg.as_deref() {
        Some(state @ ("on" | "off")) => (
            vec![("wifi", quote(state))],
            format!("wifi-set: Wi-Fi {state} in {CONFIG}; it takes effect at the next boot"),
        ),
        Some(other) => fail(&format!("unknown argument {other:?}; use no argument, on or off"), 2),
        None => {
            let Some(ssid) = ask_hidden("wifi-set: network name (not shown)") else {
                fail("no input", 1)
            };
            let Some(psk) = ask_hidden("wifi-set: passphrase (not shown, empty for an open network)") else {
                fail("no input", 1)
            };
            if let Err(err) = check(ssid.as_bytes(), psk.as_bytes()) {
                fail(&err, 2);
            }
            (
                vec![("wifi", quote("on")), ("ssid", quote(&ssid)), ("psk", quote(&psk))],
                format!(
                    "wifi-set: {CONFIG} written: network name {} bytes, passphrase {} bytes",
                    ssid.len(),
                    psk.len()
                ),
            )
        }
    };
    if let Err(err) = write_private(CONFIG, &set_keys(&old, &keys)) {
        fail(&format!("{CONFIG}: {err}"), 1);
    }
    println!("{done}");
}

fn fail(msg: &str, code: i32) -> ! {
    eprintln!("wifi-set: {msg}");
    process::exit(code);
}

/// Checks the lengths the driver accepts.
fn check(ssid: &[u8], psk: &[u8]) -> Result<(), String> {
    if ssid.is_empty() || ssid.len() > 32 {
        return Err(format!("network name of {} bytes, needs 1 to 32", ssid.len()));
    }
    if !psk.is_empty() && !(8..=63).contains(&psk.len()) {
        return Err(format!("passphrase of {} characters, needs 8 to 63", psk.len()));
    }
    Ok(())
}

/// A TOML basic string.
fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The key of a `key = value` line, if it is one.
fn key_of(line: &str) -> Option<&str> {
    let (key, _) = line.split_once('=')?;
    let key = key.trim();
    (!key.is_empty() && !key.starts_with('#')).then_some(key)
}

/// `text` with `keys` set in `[interface.wlan0]`: an existing line of a key
/// is replaced, a missing one goes after the section's last setting, and a
/// missing section is added with `ipv4 = "dhcp"`.
fn set_keys(text: &str, keys: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let start = match lines.iter().position(|l| l.trim() == SECTION) {
        Some(i) => i,
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(SECTION.to_string());
            lines.push("ipv4 = \"dhcp\"".to_string());
            lines.len() - 2
        }
    };
    for (key, value) in keys {
        let end = (start + 1..lines.len())
            .find(|&i| lines[i].trim_start().starts_with('['))
            .unwrap_or(lines.len());
        let line = format!("{key} = {value}");
        match (start + 1..end).find(|&i| key_of(&lines[i]) == Some(key)) {
            Some(i) => lines[i] = line,
            None => {
                let last = (start..end).rev().find(|&i| !lines[i].trim().is_empty()).unwrap_or(start);
                lines.insert(last + 1, line);
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Writes the file readable by root only, through a new file renamed over
/// the old one, so a cut write never leaves half a setup file.
fn write_private(path: &str, text: &str) -> io::Result<()> {
    let new = format!("{path}.new");
    let _ = fs::remove_file(&new);
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&new, path)
}

/// Asks without echoing the typed characters; None at the end of input.
/// The echo goes off before the question appears, so whoever answers on
/// seeing it is never echoed.
fn ask_hidden(question: &str) -> Option<String> {
    let echo = Echo::off();
    print!("{question}: ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let result = io::stdin().lock().read_line(&mut line);
    drop(echo);
    println!();
    match result {
        Ok(0) | Err(_) => None,
        // Spaces may be part of a name or passphrase; only the line end goes.
        Ok(_) => Some(line.trim_end_matches(['\r', '\n']).to_owned()),
    }
}

/// Terminal echo switched off until dropped (as in `welcome`).
struct Echo(Option<libc::termios>);

impl Echo {
    fn off() -> Echo {
        unsafe {
            let mut term: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut term) != 0 {
                return Echo(None);
            }
            let saved = term;
            term.c_lflag &= !libc::ECHO;
            libc::tcsetattr(0, libc::TCSANOW, &term);
            Echo(Some(saved))
        }
    }
}

impl Drop for Echo {
    fn drop(&mut self) {
        if let Some(saved) = self.0 {
            unsafe {
                libc::tcsetattr(0, libc::TCSANOW, &saved);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &str = "# How the network starts.\n\n[interface.eth0]\nipv4 = \"dhcp\"\n\n\
                         [interface.wlan0]\n# Wi-Fi: see wifi-set.\nipv4 = \"dhcp\"\nwifi = \"off\"\nssid = \"\"\npsk = \"\"\n";

    #[test]
    fn fills_the_template() {
        let keys = [("wifi", quote("on")), ("ssid", quote("Lab \"net\"")), ("psk", quote("12345678"))];
        assert_eq!(
            set_keys(IMAGE, &keys),
            "# How the network starts.\n\n[interface.eth0]\nipv4 = \"dhcp\"\n\n\
             [interface.wlan0]\n# Wi-Fi: see wifi-set.\nipv4 = \"dhcp\"\nwifi = \"on\"\nssid = \"Lab \\\"net\\\"\"\npsk = \"12345678\"\n"
        );
    }

    #[test]
    fn switch_only() {
        let on = set_keys(IMAGE, &[("wifi", quote("on"))]);
        assert!(on.contains("wifi = \"on\"\nssid = \"\"\n"));
        assert_eq!(set_keys(&on, &[("wifi", quote("off"))]), IMAGE);
    }

    #[test]
    fn missing_keys_and_section() {
        let old = "[interface.wlan0]\nipv4 = \"dhcp\"\n\n[interface.eth1]\nipv4 = \"off\"\n";
        assert_eq!(
            set_keys(old, &[("wifi", quote("on"))]),
            "[interface.wlan0]\nipv4 = \"dhcp\"\nwifi = \"on\"\n\n[interface.eth1]\nipv4 = \"off\"\n"
        );
        assert_eq!(
            set_keys("[interface.eth0]\nipv4 = \"dhcp\"\n", &[("wifi", quote("on"))]),
            "[interface.eth0]\nipv4 = \"dhcp\"\n\n[interface.wlan0]\nipv4 = \"dhcp\"\nwifi = \"on\"\n"
        );
        assert_eq!(set_keys("", &[("wifi", quote("off"))]), "[interface.wlan0]\nipv4 = \"dhcp\"\nwifi = \"off\"\n");
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("a\\b\"c"), "\"a\\\\b\\\"c\"");
        assert_eq!(quote("tab\there"), "\"tab\\u0009here\"");
        assert_eq!(quote("Käse"), "\"Käse\"");
    }

    #[test]
    fn bad_lengths() {
        assert!(check(b"", b"12345678").is_err());
        assert!(check(&[b'a'; 33], b"12345678").is_err());
        assert!(check(b"x", b"1234567").is_err());
        assert!(check(b"x", &[b'p'; 64]).is_err());
        assert!(check(b"x", b"").is_ok());
    }
}
