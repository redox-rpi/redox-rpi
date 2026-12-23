//! `net-setup`: shows and edits the network setup file
//! `/etc/net/config.toml` (docs/network-config.md in redox-rpi, #928).
//!
//! ```text
//! net-setup                         the setup file and what runs now
//! net-setup dhcp <iface>            IPv4 from a DHCP server
//! net-setup static <iface> <a.b.c.d/len> [router <ip>] [dns <ip>]
//! net-setup off <iface>             no IPv4 on the interface
//! net-setup wifi                    network (from the scan list or typed) and passphrase (not shown), Wi-Fi on
//! net-setup wifi hidden             the same for scripts: asks for both without showing them
//! net-setup wifi on|off             only switch Wi-Fi
//! net-setup wifi scan               the networks the Wi-Fi driver sees
//! net-setup wifi from <file>        network and passphrase from a file (wifi.txt), Wi-Fi on
//! net-setup wifi from-card          the same from wifi.txt on the boot partition, which is then deleted (boot service)
//! net-setup apply                   apply the file as it is (after an edit by hand)
//! ```
//!
//! The scan list comes from the Wi-Fi driver (`/scheme/wifi.wlan0`, #942)
//! while Wi-Fi is on. With Wi-Fi off there is none yet: `0` at the name
//! question switches Wi-Fi on and lists the networks (#1267), or the name is
//! typed.
//!
//! Comments and the rest of the file stay; it is written readable by root
//! only. After writing it, net-setup asks dhcpd and the Wi-Fi driver to
//! read it again (`reload` on `/scheme/dhcpd` and `/scheme/wifi.wlan0`,
//! #956), waits until the change has taken effect (at most 15 s, 45 s when
//! Wi-Fi comes on) and prints the new state. The network name is shown, it is
//! not secret (#942); the passphrase is never printed, only its length.
//! For the network already set, Enter keeps its name and its passphrase.
//!
//! `net-setup wifi hidden` is for scripts over the serial console, whose
//! output ends up in logs (`wifi-config.py`, #1311): it lists no networks,
//! asks for the name and the passphrase without echo, and prints the length
//! of both but never the name.
//!
//! `net-setup wifi from <file>` reads `ssid=` and `psk=` lines from a file
//! (#1337; format in `wifi_file.rs`), for example on a USB stick, and leaves
//! the file. `net-setup wifi from-card` is the boot service
//! `49_wifi-file.service`: it looks for `wifi.txt` on the boot partition,
//! takes it, then overwrites and deletes it. Neither prints the name.

use std::fs;
use std::io::Read;
use std::net::Ipv4Addr;
use std::process;
use std::thread;
use std::time::{Duration, Instant};

use net_setup::{
    ask_hidden, ask_line, check_wifi, dhcp_line, edit, needs_dhcp, parse_scan, pick, quote, read_config, sections,
    settled, status_value, write_config, Network, Section, CONFIG, DHCPD_RELOAD, DHCPD_STATUS, WIFI_RELOAD, WIFI_SCAN,
    WIFI_STATUS,
};
use net_setup::wifi_file::{self, Found};

const USAGE: &str = "usage: net-setup
       net-setup dhcp <iface>
       net-setup static <iface> <a.b.c.d/len> [router <ip>] [dns <ip>]
       net-setup off <iface>
       net-setup wifi [hidden|on|off|scan]
       net-setup wifi from <file>
       net-setup wifi from-card     (boot service: takes and deletes wifi.txt on the boot partition)
       net-setup apply";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut old = read_config().unwrap_or_else(|e| fail(&format!("{CONFIG}: {e} (run as root)"), 1));
    let hidden = matches!(args.as_slice(), ["wifi", "hidden"] | ["wifi", "from", _]);
    let (iface, set, remove): (&str, Vec<(&str, String)>, Vec<&str>) = match args.as_slice() {
        [] => {
            show(&old);
            return;
        }
        ["-h" | "--help" | "help"] => {
            println!("{USAGE}");
            return;
        }
        ["apply"] => {
            let wifi = reload(WIFI_RELOAD, "the Wi-Fi driver");
            let dhcpd = reload(DHCPD_RELOAD, "dhcpd");
            if wifi || dhcpd {
                println!("net-setup: {CONFIG} applied");
            }
            show(&old);
            return;
        }
        ["dhcp", iface] => (iface, vec![("ipv4", quote("dhcp"))], vec!["address", "router", "dns"]),
        ["off", iface] => (iface, vec![("ipv4", quote("off"))], vec!["address", "router", "dns"]),
        ["static", iface, address, rest @ ..] => {
            check_address(address).unwrap_or_else(|e| fail(&e, 2));
            let mut set = vec![("ipv4", quote("static")), ("address", quote(address))];
            let mut remove: Vec<&str> = vec!["router", "dns"];
            for pair in rest.chunks(2) {
                match pair {
                    ["router", ip] => {
                        check_ip(ip).unwrap_or_else(|e| fail(&e, 2));
                        set.push(("router", quote(ip)));
                        remove.retain(|k| *k != "router");
                    }
                    ["dns", ip] => {
                        check_ip(ip).unwrap_or_else(|e| fail(&e, 2));
                        set.push(("dns", format!("[{}]", quote(ip))));
                        remove.retain(|k| *k != "dns");
                    }
                    _ => fail(USAGE, 2),
                }
            }
            (iface, set, remove)
        }
        ["wifi", "off"] => ("wlan0", vec![("wifi", quote("off"))], vec![]),
        ["wifi", "on"] => ("wlan0", with_dhcp(&old, vec![("wifi", quote("on"))]), vec![]),
        ["wifi", "scan"] => {
            match scan() {
                Ok(list) if list.is_empty() => println!("net-setup: no networks found"),
                Ok(list) => print_networks(&list),
                Err(e) => fail(&e, 1),
            }
            return;
        }
        ["wifi", "from-card"] => {
            from_card(&old);
            return;
        }
        ["wifi", "from", path] => {
            let s = read_wifi_file(path).unwrap_or_else(|e| fail(&format!("{path}: {e}; nothing changed"), 2));
            println!("net-setup: from {path}: network name {} bytes, passphrase {} bytes", s.ssid.len(), s.psk.len());
            let set = vec![("wifi", quote("on")), ("ssid", quote(&s.ssid)), ("psk", quote(&s.psk))];
            ("wlan0", with_dhcp(&old, set), vec![])
        }
        ["wifi", "hidden"] => {
            let Some(ssid) = ask_hidden("net-setup: network name (not shown)") else { fail("no input", 1) };
            let Some(psk) = ask_hidden("net-setup: passphrase (not shown, empty for an open network)") else {
                fail("no input", 1)
            };
            check_wifi(ssid.as_bytes(), psk.as_bytes()).unwrap_or_else(|e| fail(&e, 2));
            println!("net-setup: network name {} bytes, passphrase {} bytes", ssid.len(), psk.len());
            let set = vec![("wifi", quote("on")), ("ssid", quote(&ssid)), ("psk", quote(&psk))];
            ("wlan0", with_dhcp(&old, set), vec![])
        }
        ["wifi"] => {
            let current = current_ssid(&old);
            match &current {
                Some(name) => println!("net-setup: network now {name:?}"),
                None => println!("net-setup: no network set"),
            }
            let mut typed = None;
            if wifi_state().as_deref() == Some("off") {
                let keeps = if current.is_some() { " (Enter keeps it)" } else { "" };
                println!("net-setup: Wi-Fi is off, so there is no list of networks yet");
                let question = format!("net-setup: network name{keeps}, or 0 to switch Wi-Fi on and list the networks");
                let Some(line) = ask_line(&question) else { fail("no input", 1) };
                if line == "0" {
                    old = switch_on(&old);
                } else {
                    typed = Some(line);
                }
            }
            let list = if typed.is_some() {
                Vec::new()
            } else {
                println!("net-setup: looking for networks, a few seconds");
                match scan() {
                    Ok(list) if list.is_empty() => {
                        println!("net-setup: no networks found; type the name");
                        list
                    }
                    Ok(list) => list,
                    Err(e) => {
                        println!("net-setup: {e}; type the name");
                        Vec::new()
                    }
                }
            };
            print_networks(&list);
            let question = match (list.is_empty(), current.is_some()) {
                (true, false) => "net-setup: network name",
                (true, true) => "net-setup: network name (Enter keeps it)",
                (false, false) => "net-setup: number or network name",
                (false, true) => "net-setup: number or network name (Enter keeps it)",
            };
            let Some(typed) = typed.or_else(|| ask_line(question)) else { fail("no input", 1) };
            let (ssid, open) = match (typed.is_empty(), current) {
                (true, Some(name)) => (name, false),
                _ => match pick(&typed, &list) {
                    Ok(n) => (n.name.clone(), n.open()),
                    Err(name) => (name.to_string(), false),
                },
            };
            // The same network again: Enter keeps its passphrase (Test 915).
            let kept = kept_psk(&old, &ssid);
            let psk = if open {
                println!("net-setup: {ssid:?} is an open network, no passphrase");
                String::new()
            } else {
                let question = if kept.is_some() {
                    "net-setup: passphrase (not shown, Enter keeps it)"
                } else {
                    "net-setup: passphrase (not shown, empty for an open network)"
                };
                let Some(typed) = ask_hidden(question) else { fail("no input", 1) };
                match kept {
                    Some(psk) if typed.is_empty() => {
                        println!("net-setup: passphrase kept");
                        psk
                    }
                    _ => typed,
                }
            };
            check_wifi(ssid.as_bytes(), psk.as_bytes()).unwrap_or_else(|e| fail(&e, 2));
            println!("net-setup: network {ssid:?}, passphrase {} bytes", psk.len());
            let set = vec![("wifi", quote("on")), ("ssid", quote(&ssid)), ("psk", quote(&psk))];
            ("wlan0", with_dhcp(&old, set), vec![])
        }
        _ => fail(USAGE, 2),
    };
    if !valid_iface(iface) {
        fail(&format!("interface name {iface:?}: letters and digits, for example eth0 or wlan0"), 2);
    }
    let new = edit(&old, iface, &set, &remove);
    if new == old {
        // The file may already say what was asked while the running setup
        // does not, after an edit by hand (#994, Test 878). So the driver
        // and dhcpd read it again anyway.
        println!("net-setup: {CONFIG} unchanged; asking the running setup to follow it");
    } else {
        if let Err(e) = write_config(&new) {
            fail(&format!("{CONFIG}: {e}"), 1);
        }
        println!("net-setup: {CONFIG} written");
    }
    let section = sections(&new).into_iter().find(|s| s.name == iface);
    if let Some(s) = section.as_ref().filter(|_| !hidden) {
        println!("  {}", describe(s));
    }
    let ipv4 = section.as_ref().and_then(|s| s.text("ipv4")).unwrap_or("off").to_string();
    let wifi = set.iter().find(|(k, _)| *k == "wifi").map(|(_, v)| *v == quote("on"));
    apply(iface, &ipv4, wifi, hidden);
}

/// Asks dhcpd and, for a Wi-Fi change, the Wi-Fi driver to read the file
/// again, waits until the change has taken effect and prints the state,
/// with `hidden` without the network name.
fn apply(iface: &str, ipv4: &str, wifi: Option<bool>, hidden: bool) {
    let wifi = wifi.filter(|_| reload(WIFI_RELOAD, "the Wi-Fi driver"));
    let dhcpd = reload(DHCPD_RELOAD, "dhcpd");
    if wifi.is_none() && !dhcpd {
        return;
    }
    let limit = Duration::from_secs(if wifi == Some(true) { 45 } else { 15 });
    let start = Instant::now();
    loop {
        let status = fs::read_to_string(DHCPD_STATUS).unwrap_or_default();
        let line = dhcp_line(&status, iface);
        let driver = if iface == "wlan0" { fs::read_to_string(WIFI_STATUS).ok() } else { None };
        let done = settled(dhcpd.then_some(ipv4), wifi, line, driver.as_deref());
        if done || start.elapsed() >= limit {
            println!("Now:");
            if let Some(d) = &driver {
                println!("  {}", wifi_status(d, hidden));
            }
            if dhcpd {
                match line {
                    Some(l) => println!("  {iface:<6} {l}"),
                    None => println!("  {iface:<6} no IPv4 from dhcpd"),
                }
            }
            if !done {
                println!("net-setup: not done after {} s; `net-setup` shows the state later", limit.as_secs());
            }
            return;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// The settings of a file given by path.
fn read_wifi_file(path: &str) -> Result<wifi_file::Settings, String> {
    let mut bytes = Vec::new();
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    file.take(wifi_file::MAX_LEN + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > wifi_file::MAX_LEN {
        return Err("too large for a settings file".to_string());
    }
    wifi_file::parse(&bytes)
}

/// The boot service: takes `wifi.txt` from the boot partition into the
/// setup file, then overwrites and deletes it. Every problem is one line;
/// the boot goes on. The Wi-Fi driver starts after this service and reads
/// the new settings itself. dhcpd reads them when it starts; if it runs
/// already, it is asked to read them again.
fn from_card(old: &str) {
    let part = wifi_file::BOOT_PARTITION;
    let (name, s) = match wifi_file::look(part) {
        Ok(Found::Nothing) => return,
        Ok(Found::Leftover) => {
            match wifi_file::erase(part) {
                Ok(name) => println!("net-setup: removed the zeroed {name} an earlier boot left"),
                Err(e) => println!("net-setup: {e}"),
            }
            return;
        }
        Ok(Found::Settings(name, s)) => (name, s),
        Err(e) => {
            println!("net-setup: {e}");
            process::exit(1);
        }
    };
    let set = with_dhcp(old, vec![("wifi", quote("on")), ("ssid", quote(&s.ssid)), ("psk", quote(&s.psk))]);
    let new = edit(old, "wlan0", &set, &[]);
    if new != old {
        if let Err(e) = write_config(&new) {
            println!("net-setup: {CONFIG}: {e}; {name} stays on the boot partition");
            process::exit(1);
        }
    }
    println!(
        "net-setup: Wi-Fi settings taken from {name} on the boot partition (network name {} bytes, passphrase {} bytes)",
        s.ssid.len(),
        s.psk.len()
    );
    let env = fs::read_to_string("/scheme/sys/env").unwrap_or_default();
    if wifi_file::root_in_ram(&env) {
        println!("net-setup: the root is in RAM (network boot), so {name} stays on the card for the next boot");
    } else {
        match wifi_file::erase(part) {
            Ok(_) => println!("net-setup: {name} overwritten and deleted"),
            Err(e) => println!("net-setup: {e}; {name} stays and is taken again at the next boot"),
        }
    }
    let _ = fs::read(DHCPD_RELOAD);
}

/// Reads a `reload` file (the read starts the reload, #1004); false (with
/// one line) when the service is not running: then the change takes effect
/// at the next boot.
fn reload(path: &str, who: &str) -> bool {
    match fs::read(path) {
        Ok(_) => true,
        Err(e) => {
            println!("net-setup: {who} is not running ({e}); the change takes effect at the next boot");
            false
        }
    }
}

fn fail(msg: &str, code: i32) -> ! {
    eprintln!("net-setup: {msg}");
    process::exit(code);
}

fn valid_iface(name: &str) -> bool {
    !name.is_empty() && name.len() <= 15 && name.chars().all(|c| c.is_ascii_alphanumeric())
}

fn check_ip(ip: &str) -> Result<(), String> {
    ip.parse::<Ipv4Addr>().map(|_| ()).map_err(|_| format!("{ip:?}: not an IPv4 address"))
}

fn check_address(address: &str) -> Result<(), String> {
    let (ip, len) = address.split_once('/').ok_or(format!("{address:?}: expected a.b.c.d/len"))?;
    check_ip(ip)?;
    match len.parse::<u8>() {
        Ok(0..=32) => Ok(()),
        _ => Err(format!("{address:?}: prefix length must be 0 to 32")),
    }
}

/// The network name in wlan0's section, if one is set.
fn current_ssid(text: &str) -> Option<String> {
    let s = sections(text).into_iter().find(|s| s.name == "wlan0")?;
    s.text("ssid").filter(|n| !n.is_empty()).map(str::to_string)
}

/// The passphrase set for wlan0 when its network is `ssid`, so that a
/// second `net-setup wifi` for the same network can keep it.
fn kept_psk(text: &str, ssid: &str) -> Option<String> {
    let s = sections(text).into_iter().find(|s| s.name == "wlan0")?;
    if s.text("ssid") != Some(ssid) {
        return None;
    }
    s.text("psk").filter(|p| !p.is_empty()).map(str::to_string)
}

/// The driver's state (`off`, `waiting`, `joining`, `joined`); None when it
/// is not running.
fn wifi_state() -> Option<String> {
    let status = fs::read_to_string(WIFI_STATUS).ok()?;
    status_value(&status, "state").map(str::to_string)
}

/// Switches Wi-Fi on before a network is chosen, so that the chip has power
/// and can scan; gives the new text of the setup file.
fn switch_on(old: &str) -> String {
    let new = edit(old, "wlan0", &with_dhcp(old, vec![("wifi", quote("on"))]), &[]);
    if let Err(e) = write_config(&new) {
        fail(&format!("{CONFIG}: {e}"), 1);
    }
    println!("net-setup: switching Wi-Fi on, up to 45 s");
    if reload(WIFI_RELOAD, "the Wi-Fi driver") {
        let start = Instant::now();
        // `off` again with an error line: the chip did not start.
        while start.elapsed() < Duration::from_secs(45) {
            let status = fs::read_to_string(WIFI_STATUS).unwrap_or_default();
            if let Some(error) = status_value(&status, "error") {
                println!("net-setup: {error}");
                break;
            }
            if matches!(status_value(&status, "state"), Some("waiting" | "joined")) {
                break;
            }
            thread::sleep(Duration::from_millis(500));
        }
    }
    new
}

/// The networks the Wi-Fi driver sees, strongest first.
fn scan() -> Result<Vec<Network>, String> {
    let state = fs::read_to_string(WIFI_STATUS).unwrap_or_default();
    if status_value(&state, "state") == Some("off") {
        return Err("no scan list: Wi-Fi is off (`net-setup wifi on` switches it on)".into());
    }
    match fs::read_to_string(WIFI_SCAN) {
        Ok(text) => Ok(parse_scan(&text)),
        // No scheme: ENODEV (19); no such file in it: ENOENT.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(19) => {
            Err("no scan list: the Wi-Fi driver is not running (it runs only with Wi-Fi on)".into())
        }
        Err(e) => Err(format!("no scan list: {e}")),
    }
}

fn print_networks(list: &[Network]) {
    for (i, n) in list.iter().enumerate() {
        println!("  {:>2}  {}  ({}, {} dBm, channel {})", i + 1, n.name, n.security, n.signal, n.channel);
    }
}

/// Switching Wi-Fi on also sets DHCP when wlan0 has no IPv4 (#952).
fn with_dhcp<'a>(old: &str, mut set: Vec<(&'a str, String)>) -> Vec<(&'a str, String)> {
    if needs_dhcp(old) {
        println!("net-setup: wlan0 had no IPv4; DHCP switched on with Wi-Fi");
        set.push(("ipv4", quote("dhcp")));
    }
    set
}

/// One line for a section; the network name, never the passphrase.
fn describe(s: &Section) -> String {
    let mut out = format!("{:<6} IPv4 ", s.name);
    match s.text("ipv4").unwrap_or("off") {
        "static" => {
            out.push_str(&format!("static {}", s.text("address").unwrap_or("(no address)")));
            if let Some(r) = s.text("router") {
                out.push_str(&format!(", router {r}"));
            }
            if let Some(d) = s.get("dns") {
                out.push_str(&format!(", DNS {}", d.trim_matches(|c| c == '[' || c == ']').replace('"', "")));
            }
        }
        "dhcp" => out.push_str("DHCP"),
        other => out.push_str(other),
    }
    if let Some(wifi) = s.text("wifi") {
        out.push_str(&format!(", Wi-Fi {wifi}"));
        match s.text("ssid") {
            Some(n) if !n.is_empty() => out.push_str(&format!(", network {n:?}")),
            _ => out.push_str(", no network name"),
        }
        if s.text("psk").is_some_and(|p| !p.is_empty()) {
            out.push_str(", passphrase set");
        }
    }
    if let Some(b) = s.get("boards") {
        out.push_str(&format!(" (boards {b})"));
    }
    out
}

fn show(text: &str) {
    println!("Setup ({CONFIG}):");
    let all = sections(text);
    if all.is_empty() {
        println!("  nothing: no interface is started");
    }
    for s in &all {
        println!("  {}", describe(s));
    }
    println!("Now:");
    let Ok(dir) = fs::read_dir("/scheme/netcfg/ifaces") else {
        println!("  netstack is not running");
        return;
    };
    let mut names: Vec<String> = dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for s in &all {
        if !names.contains(&s.name) {
            println!("  {:<6} not present", s.name);
        }
    }
    for name in names.iter().filter(|n| *n != "loopback" && *n != "lo") {
        let read = |what: &str| fs::read_to_string(format!("/scheme/netcfg/ifaces/{name}/{what}")).unwrap_or_default();
        let link = match read("link").trim() {
            "0" => "link down",
            _ => "link up",
        };
        let addrs: Vec<String> = read("addr/list").lines().map(str::trim).filter(|l| !l.is_empty() && *l != "Not configured").map(str::to_string).collect();
        let addrs = if addrs.is_empty() { "no address".to_string() } else { addrs.join(", ") };
        println!("  {name:<6} {link}, {addrs}");
    }
    if let Ok(status) = fs::read_to_string(WIFI_STATUS) {
        println!("  {}", wifi_status(&status, false));
    }
}

/// The Wi-Fi driver's `status` file as one line.
/// With `hidden` the network name is left out.
fn wifi_status(text: &str, hidden: bool) -> String {
    let get = |key: &str| status_value(text, key).unwrap_or("");
    let network = if hidden { "the network".to_string() } else { format!("{:?}", get("network")) };
    let error = status_value(text, "error");
    match (get("state"), error) {
        ("joined", _) => format!("Wi-Fi  joined {network}, link {}", get("link")),
        ("joining", None) => format!("Wi-Fi  joining {network}, try {}", get("try")),
        ("joining", Some(e)) => format!("Wi-Fi  joining {network}, try {} (last: {e})", get("try")),
        ("waiting", None) => "Wi-Fi  radio on, waiting for a network name".to_string(),
        ("waiting", Some(e)) => format!("Wi-Fi  radio on, not joining: {e}"),
        ("off", None) => "Wi-Fi  off".to_string(),
        ("off", Some(e)) => format!("Wi-Fi  off: {e}"),
        (other, _) => format!("Wi-Fi  {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert!(check_address("10.0.0.2/24").is_ok());
        assert!(check_address("10.0.0.2").is_err());
        assert!(check_address("10.0.0.300/24").is_err());
        assert!(check_address("10.0.0.2/33").is_err());
        assert!(check_ip("192.168.1.1").is_ok());
        assert!(!valid_iface("eth0]"));
        assert!(valid_iface("wlan0"));
    }

    #[test]
    fn scan_list() {
        let list = parse_scan("-50\t6\topen\tCafe\n-60\t11\twpa2\tLab net\nbroken line\n-70\t1\twpa2\t\n");
        assert_eq!(list.len(), 2);
        assert_eq!(list[1], Network { signal: -60, channel: 11, security: "wpa2".into(), name: "Lab net".into() });
        assert!(list[0].open());
        assert_eq!(pick("2", &list).map(|n| n.name.as_str()), Ok("Lab net"));
        assert_eq!(pick("3", &list).map(|n| n.name.as_str()), Err("3"));
        assert_eq!(pick("Home", &list).map(|n| n.name.as_str()), Err("Home"));
        assert_eq!(pick("1", &[]).map(|n| n.name.as_str()), Err("1"));
    }

    #[test]
    fn hidden_status_has_no_name() {
        for state in ["joined\nlink=up", "joining\ntry=2", "joining\ntry=2\nerror=no link within 20 s"] {
            let line = wifi_status(&format!("state={state}\nnetwork=Lab net\n"), true);
            assert!(line.contains("the network") && !line.contains("Lab"), "{line}");
        }
    }

    #[test]
    fn driver_status() {
        assert_eq!(wifi_status("state=joined\nnetwork=Lab net\nlink=up\n", false), "Wi-Fi  joined \"Lab net\", link up");
        assert_eq!(wifi_status("state=waiting\nlink=down\n", false), "Wi-Fi  radio on, waiting for a network name");
        assert_eq!(wifi_status("state=off\nlink=down\n", false), "Wi-Fi  off");
        assert_eq!(
            wifi_status("state=joining\nnetwork=Lab net\ntry=2\nerror=no link within 20 s\nlink=down\n", false),
            "Wi-Fi  joining \"Lab net\", try 2 (last: no link within 20 s)"
        );
    }

    #[test]
    fn change_taken() {
        let joined = Some("state=joined\nnetwork=Lab net\nlink=up\n");
        let joining = Some("state=joining\nnetwork=Lab net\ntry=1\nlink=down\n");
        let off = Some("state=off\nlink=down\n");
        // Wi-Fi on: joined and a lease.
        assert!(!settled(Some("dhcp"), Some(true), Some("no link"), joining));
        assert!(!settled(Some("dhcp"), Some(true), Some("no link"), joined));
        assert!(settled(Some("dhcp"), Some(true), Some("bound 192.0.2.5/24 via 192.0.2.1"), joined));
        assert!(settled(Some("dhcp"), Some(true), None, Some("state=waiting\nlink=down\n")));
        // Wi-Fi off: the driver off, the lease gone.
        assert!(!settled(Some("dhcp"), Some(false), Some("bound 192.0.2.5/24"), off));
        assert!(!settled(Some("dhcp"), Some(false), Some("no link"), joined));
        assert!(settled(Some("dhcp"), Some(false), Some("no link"), off));
        // Addresses on a cable.
        assert!(settled(Some("static"), None, Some("fixed 192.0.2.20/24"), None));
        assert!(!settled(Some("static"), None, Some("bound 192.0.2.5/24"), None));
        assert!(settled(Some("off"), None, None, None));
        assert!(!settled(Some("off"), None, Some("bound 192.0.2.5/24"), None));
        assert!(settled(Some("dhcp"), None, Some("no link"), None));
        assert!(!settled(Some("dhcp"), None, Some("asking"), None));
        // No dhcpd: nothing to wait for.
        assert!(settled(None, None, None, None));
        assert_eq!(dhcp_line("eth0: no link\nwlan0: bound 192.0.2.5/24\n", "wlan0"), Some("bound 192.0.2.5/24"));
        assert_eq!(dhcp_line("eth0: no link\n", "eth"), None);
    }

    #[test]
    fn current_network() {
        assert_eq!(current_ssid("[interface.wlan0]\nssid = \"Lab net\"\n").as_deref(), Some("Lab net"));
        assert_eq!(current_ssid("[interface.wlan0]\nssid = \"\"\n"), None);
        assert_eq!(current_ssid("[interface.eth0]\nipv4 = \"dhcp\"\n"), None);
    }

    #[test]
    fn wifi_on_switches_dhcp_on() {
        assert!(needs_dhcp(""));
        assert!(needs_dhcp("[interface.eth0]\nipv4 = \"dhcp\"\n"));
        assert!(needs_dhcp("[interface.wlan0]\nwifi = \"off\"\n"));
        assert!(needs_dhcp("[interface.wlan0]\nipv4 = \"off\"\nwifi = \"off\"\n"));
        assert!(!needs_dhcp("[interface.wlan0]\nipv4 = \"dhcp\"\n"));
        assert!(!needs_dhcp("[interface.wlan0]\nipv4 = \"static\"\naddress = \"192.0.2.2/24\"\n"));
        let old = "[interface.wlan0]\nwifi = \"off\"\n";
        let new = edit(old, "wlan0", &with_dhcp(old, vec![("wifi", quote("on"))]), &[]);
        let s = &sections(&new)[0];
        assert_eq!((s.text("wifi"), s.text("ipv4")), (Some("on"), Some("dhcp")));
    }

    #[test]
    fn keeps_passphrase_of_same_network_only() {
        let text = "[interface.wlan0]\nipv4 = \"dhcp\"\nwifi = \"on\"\nssid = \"Lab net\"\npsk = \"12345678\"\n";
        assert_eq!(kept_psk(text, "Lab net").as_deref(), Some("12345678"));
        assert_eq!(kept_psk(text, "Other net"), None);
        let open = "[interface.wlan0]\nwifi = \"on\"\nssid = \"Lab net\"\npsk = \"\"\n";
        assert_eq!(kept_psk(open, "Lab net"), None);
        assert_eq!(kept_psk("", "Lab net"), None);
    }

    #[test]
    fn describes_name_not_passphrase() {
        let s = &sections("[interface.wlan0]\nipv4 = \"dhcp\"\nwifi = \"on\"\nssid = \"Lab net\"\npsk = \"12345678\"\n")[0];
        let line = describe(s);
        assert_eq!(line, "wlan0  IPv4 DHCP, Wi-Fi on, network \"Lab net\", passphrase set");
        assert!(!line.contains("1234"));
        let s = &sections("[interface.eth0]\nipv4 = \"static\"\naddress = \"10.0.0.2/24\"\nrouter = \"10.0.0.1\"\ndns = [\"10.0.0.1\"]\n")[0];
        assert_eq!(describe(s), "eth0   IPv4 static 10.0.0.2/24, router 10.0.0.1, DNS 10.0.0.1");
    }
}
