//! Editing the network setup file `/etc/net/config.toml`
//! (docs/network-config.md in redox-rpi) for `net-setup` and `wifi-set`.
//!
//! The file is edited as text, line by line, so comments, blank lines and
//! the order of sections and keys stay as the user left them. It is written
//! readable by root only, since it can hold the Wi-Fi passphrase.

use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::OpenOptionsExt;

pub const CONFIG: &str = "/etc/net/config.toml";

/// The text of the setup file; empty when there is none.
pub fn read_config() -> io::Result<String> {
    match fs::read_to_string(CONFIG) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// A TOML basic string.
pub fn quote(value: &str) -> String {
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
    (!key.is_empty() && !key.starts_with('#') && !key.starts_with('[')).then_some(key)
}

/// The value text of a `key = value` line (comment not removed).
fn value_of(line: &str) -> &str {
    line.split_once('=').map_or("", |(_, v)| v.trim())
}

/// `[interface.<name>]`.
pub fn section(iface: &str) -> String {
    format!("[interface.{iface}]")
}

/// `text` with `set` written and `remove` taken out of `[interface.<iface>]`:
/// an existing line of a key is replaced, a missing one goes after the
/// section's last setting, and a missing section is added at the end.
pub fn edit(text: &str, iface: &str, set: &[(&str, String)], remove: &[&str]) -> String {
    let header = section(iface);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let start = match lines.iter().position(|l| l.trim() == header) {
        Some(i) => i,
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.len() - 1
        }
    };
    let end_of = |lines: &[String]| {
        (start + 1..lines.len())
            .find(|&i| lines[i].trim_start().starts_with('['))
            .unwrap_or(lines.len())
    };
    for key in remove {
        let end = end_of(&lines);
        if let Some(i) = (start + 1..end).find(|&i| key_of(&lines[i]) == Some(key)) {
            lines.remove(i);
        }
    }
    for (key, value) in set {
        let end = end_of(&lines);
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

/// One `[interface.<name>]` section as the file has it: keys and their
/// value text, in file order.
#[derive(Debug, Default, PartialEq)]
pub struct Section {
    pub name: String,
    pub keys: Vec<(String, String)>,
}

impl Section {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.keys.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// A string value without its quotes (escapes left as they are).
    pub fn text(&self, key: &str) -> Option<&str> {
        let v = self.get(key)?;
        let v = v.split(" #").next().unwrap_or(v).trim();
        Some(v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v))
    }
}

/// The `[interface.<name>]` sections of the file, in file order.
pub fn sections(text: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut current: Option<Section> = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            out.extend(current.take());
            if let Some(name) = t.strip_prefix("[interface.").and_then(|r| r.strip_suffix(']')) {
                current = Some(Section { name: name.to_string(), keys: Vec::new() });
            }
        } else if let (Some(s), Some(key)) = (current.as_mut(), key_of(line)) {
            s.keys.push((key.to_string(), value_of(line).to_string()));
        }
    }
    out.extend(current);
    out
}

/// Writes the file readable by root only, through a new file renamed over
/// the old one, so a cut write never leaves half a setup file.
/// Wi-Fi on without IPv4 joins but never gets an address (#952): when
/// wlan0 has no `ipv4` key or has it off, switching Wi-Fi on also sets
/// DHCP. A static address stays as it is.
pub fn needs_dhcp(text: &str) -> bool {
    match sections(text).into_iter().find(|s| s.name == "wlan0") {
        Some(s) => matches!(s.text("ipv4"), None | Some("off")),
        None => true,
    }
}

pub fn write_config(text: &str) -> io::Result<()> {
    let new = format!("{CONFIG}.new");
    let _ = fs::remove_file(&new);
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&new, CONFIG)
}

/// Checks the lengths the Wi-Fi driver accepts.
pub fn check_wifi(ssid: &[u8], psk: &[u8]) -> Result<(), String> {
    if ssid.is_empty() || ssid.len() > 32 {
        return Err(format!("network name of {} bytes, needs 1 to 32", ssid.len()));
    }
    if !psk.is_empty() && !(8..=63).contains(&psk.len()) {
        return Err(format!("passphrase of {} characters, needs 8 to 63", psk.len()));
    }
    Ok(())
}

/// The Wi-Fi driver's control scheme (bcm2835-sdiod, #942).
pub const WIFI_SCAN: &str = "/scheme/wifi.wlan0/scan";
pub const WIFI_STATUS: &str = "/scheme/wifi.wlan0/status";
/// Opening it makes the driver read `[interface.wlan0]` again (#956).
pub const WIFI_RELOAD: &str = "/scheme/wifi.wlan0/reload";
/// dhcpd's control scheme (#956): `reload` reads the file again, `status`
/// gives one line per interface.
pub const DHCPD_RELOAD: &str = "/scheme/dhcpd/reload";
pub const DHCPD_STATUS: &str = "/scheme/dhcpd/status";

/// One `key=value` of the Wi-Fi driver's `status` file.
pub fn status_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
}

/// dhcpd's status line for one interface, without the name: `bound …`,
/// `fixed …`, `asking`, `no answer`, `no link`.
pub fn dhcp_line<'a>(status: &'a str, iface: &str) -> Option<&'a str> {
    status.lines().find_map(|l| l.strip_prefix(iface)?.strip_prefix(": "))
}

/// Whether a change has taken effect. `ipv4`: the interface's setting, or
/// None when dhcpd is not there to ask. `wifi`: Some when the change
/// switched Wi-Fi (wlan0) and the driver took the reload. `dhcp`: dhcpd's
/// line for the interface; `driver`: the Wi-Fi driver's `status` file.
pub fn settled(ipv4: Option<&str>, wifi: Option<bool>, dhcp: Option<&str>, driver: Option<&str>) -> bool {
    let state = driver.and_then(|d| status_value(d, "state"));
    match (wifi, state) {
        (None, _) => {}
        (Some(false), Some("off") | None) => {}
        (Some(false), _) => return false,
        // Joined: now the address. Waiting: no network name, nothing more
        // happens. Off: the power-up failed (the error is in the file).
        (Some(true), Some("joined")) => {}
        (Some(true), Some("waiting" | "off") | None) => return true,
        (Some(true), _) => return false,
    }
    match ipv4 {
        None => true,
        // Wi-Fi off: the lease is gone once dhcpd saw the link go down.
        Some(_) if wifi == Some(false) => dhcp.is_none_or(|l| !l.starts_with("bound")),
        Some("off") => dhcp.is_none(),
        Some("static") => dhcp.is_some_and(|l| l.starts_with("fixed")),
        // No link counts on a cable that is out, not while Wi-Fi comes up.
        Some(_) => dhcp.is_some_and(|l| {
            l.starts_with("bound") || l.starts_with("no answer") || (l == "no link" && wifi != Some(true))
        }),
    }
}

/// A network from the driver's scan list.
#[derive(Debug, PartialEq)]
pub struct Network {
    pub signal: i32,
    pub channel: u8,
    pub security: String,
    pub name: String,
}

impl Network {
    pub fn open(&self) -> bool {
        self.security == "open"
    }
}

/// The lines of the `scan` file: signal, channel, security and name, by
/// tabs, the name last. Lines that do not fit are left out.
pub fn parse_scan(text: &str) -> Vec<Network> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(4, '\t');
            let signal = f.next()?.parse().ok()?;
            let channel = f.next()?.parse().ok()?;
            let security = f.next()?.to_string();
            let name = f.next()?.to_string();
            (!name.is_empty()).then_some(Network { signal, channel, security, name })
        })
        .collect()
}

/// What was typed at the network question: a number from the list picks
/// that network, anything else is a name.
pub fn pick<'a>(typed: &'a str, list: &'a [Network]) -> Result<&'a Network, &'a str> {
    match typed.parse::<usize>() {
        Ok(n) if (1..=list.len()).contains(&n) => Ok(&list[n - 1]),
        _ => Err(typed),
    }
}

/// Whether this terminal is on the Pi's own screen, where a network name may
/// be shown: a display console (getty sets `CONSOLE=display`, base 0252) or a
/// terminal window on the desktop. Everything else counts as not the screen,
/// so that names stay out of serial logs. `var` reads the environment.
pub fn on_screen(var: impl Fn(&str) -> Option<String>) -> bool {
    match var("CONSOLE").as_deref() {
        Some("display") => true,
        Some(_) => false,
        None => var("ORBTERM_VERSION").is_some(),
    }
}

/// Asks with the typed characters shown; None at the end of input.
pub fn ask_line(question: &str) -> Option<String> {
    print!("{question}: ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim_end_matches(['\r', '\n']).to_owned()),
    }
}

/// Asks without echoing the typed characters; None at the end of input.
/// The echo goes off before the question appears, so whoever answers on
/// seeing it is never echoed.
pub fn ask_hidden(question: &str) -> Option<String> {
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
    fn only_the_screen_shows_names() {
        let env = |set: &'static [(&str, &str)]| move |name: &str| set.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string());
        assert!(on_screen(env(&[("CONSOLE", "display")])));
        assert!(on_screen(env(&[("ORBTERM_VERSION", "0.3")])));
        assert!(!on_screen(env(&[("CONSOLE", "serial")])));
        assert!(!on_screen(env(&[("TERM", "xterm-256color"), ("TTY", "/scheme/pty/3")])));
        assert!(!on_screen(env(&[("CONSOLE", "serial"), ("ORBTERM_VERSION", "0.3")])));
    }

    #[test]
    fn fills_the_template() {
        let keys = [("wifi", quote("on")), ("ssid", quote("Lab \"net\"")), ("psk", quote("12345678"))];
        assert_eq!(
            edit(IMAGE, "wlan0", &keys, &[]),
            "# How the network starts.\n\n[interface.eth0]\nipv4 = \"dhcp\"\n\n\
             [interface.wlan0]\n# Wi-Fi: see wifi-set.\nipv4 = \"dhcp\"\nwifi = \"on\"\nssid = \"Lab \\\"net\\\"\"\npsk = \"12345678\"\n"
        );
    }

    #[test]
    fn switch_only() {
        let on = edit(IMAGE, "wlan0", &[("wifi", quote("on"))], &[]);
        assert!(on.contains("wifi = \"on\"\nssid = \"\"\n"));
        assert_eq!(edit(&on, "wlan0", &[("wifi", quote("off"))], &[]), IMAGE);
    }

    #[test]
    fn static_and_back() {
        let st = edit(
            IMAGE,
            "eth0",
            &[("ipv4", quote("static")), ("address", quote("10.0.0.2/24")), ("router", quote("10.0.0.1"))],
            &["dns"],
        );
        assert!(st.contains("[interface.eth0]\nipv4 = \"static\"\naddress = \"10.0.0.2/24\"\nrouter = \"10.0.0.1\"\n\n[interface.wlan0]"));
        let back = edit(&st, "eth0", &[("ipv4", quote("dhcp"))], &["address", "router", "dns"]);
        assert_eq!(back, IMAGE);
    }

    #[test]
    fn missing_section() {
        assert_eq!(
            edit("[interface.eth0]\nipv4 = \"dhcp\"\n", "eth1", &[("ipv4", quote("dhcp"))], &[]),
            "[interface.eth0]\nipv4 = \"dhcp\"\n\n[interface.eth1]\nipv4 = \"dhcp\"\n"
        );
        assert_eq!(edit("", "wlan0", &[("wifi", quote("off"))], &[]), "[interface.wlan0]\nwifi = \"off\"\n");
    }

    #[test]
    fn reads_sections() {
        let s = sections(IMAGE);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "eth0");
        assert_eq!(s[0].text("ipv4"), Some("dhcp"));
        assert_eq!(s[1].text("wifi"), Some("off"));
        assert_eq!(s[1].text("ssid"), Some(""));
        assert_eq!(s[1].text("router"), None);
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("a\\b\"c"), "\"a\\\\b\\\"c\"");
        assert_eq!(quote("tab\there"), "\"tab\\u0009here\"");
        assert_eq!(quote("Käse"), "\"Käse\"");
    }

    #[test]
    fn wifi_lengths() {
        assert!(check_wifi(b"", b"12345678").is_err());
        assert!(check_wifi(&[b'a'; 33], b"12345678").is_err());
        assert!(check_wifi(b"x", b"1234567").is_err());
        assert!(check_wifi(b"x", &[b'p'; 64]).is_err());
        assert!(check_wifi(b"x", b"").is_ok());
    }
}
