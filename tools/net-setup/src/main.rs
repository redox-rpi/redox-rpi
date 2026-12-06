//! `net-setup`: shows and edits the network setup file
//! `/etc/net/config.toml` (docs/network-config.md in redox-rpi, #928).
//!
//! ```text
//! net-setup                         the setup file and what runs now
//! net-setup dhcp <iface>            IPv4 from a DHCP server
//! net-setup static <iface> <a.b.c.d/len> [router <ip>] [dns <ip>]
//! net-setup off <iface>             no IPv4 on the interface
//! net-setup wifi                    network (from the scan list or typed) and passphrase (not shown), Wi-Fi on
//! net-setup wifi on|off             only switch Wi-Fi
//! net-setup wifi scan               the networks the Wi-Fi driver sees
//! ```
//!
//! The scan list comes from the Wi-Fi driver (`/scheme/wifi.wlan0`, #942),
//! which runs only while Wi-Fi is on; with Wi-Fi off the name is typed.
//!
//! Comments and the rest of the file stay; it is written readable by root
//! only. dhcpd and the Wi-Fi driver read the file when they start, so a
//! change takes effect at the next boot. The network name is shown, it is
//! not secret (#942); the passphrase is never printed, only its length.
//! `wifi-set`, which scripts drive over the serial console, still asks for
//! both without echo.

use std::fs;
use std::net::Ipv4Addr;
use std::process;

use net_setup::{
    ask_hidden, ask_line, check_wifi, edit, needs_dhcp, parse_scan, pick, quote, read_config, sections, write_config,
    Network, Section, CONFIG, WIFI_SCAN, WIFI_STATUS,
};

const USAGE: &str = "usage: net-setup
       net-setup dhcp <iface>
       net-setup static <iface> <a.b.c.d/len> [router <ip>] [dns <ip>]
       net-setup off <iface>
       net-setup wifi [on|off|scan]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let old = read_config().unwrap_or_else(|e| fail(&format!("{CONFIG}: {e} (run as root)"), 1));
    let (iface, set, remove): (&str, Vec<(&str, String)>, Vec<&str>) = match args.as_slice() {
        [] => {
            show(&old);
            return;
        }
        ["-h" | "--help" | "help"] => {
            println!("{USAGE}");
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
        ["wifi"] => {
            let current = current_ssid(&old);
            match &current {
                Some(name) => println!("net-setup: network now {name:?}"),
                None => println!("net-setup: no network set"),
            }
            let list = match scan() {
                Ok(list) => list,
                Err(e) => {
                    println!("net-setup: {e}; type the name");
                    Vec::new()
                }
            };
            if !list.is_empty() {
                print_networks(&list);
            }
            let question = match (list.is_empty(), current.is_some()) {
                (true, false) => "net-setup: network name",
                (true, true) => "net-setup: network name (Enter keeps it)",
                (false, false) => "net-setup: number or network name",
                (false, true) => "net-setup: number or network name (Enter keeps it)",
            };
            let Some(typed) = ask_line(question) else { fail("no input", 1) };
            let (ssid, open) = match (typed.is_empty(), current) {
                (true, Some(name)) => (name, false),
                _ => match pick(&typed, &list) {
                    Ok(n) => (n.name.clone(), n.open()),
                    Err(name) => (name.to_string(), false),
                },
            };
            let psk = if open {
                println!("net-setup: {ssid:?} is an open network, no passphrase");
                String::new()
            } else {
                let Some(psk) = ask_hidden("net-setup: passphrase (not shown, empty for an open network)") else {
                    fail("no input", 1)
                };
                psk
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
        println!("net-setup: {CONFIG} unchanged");
        return;
    }
    if let Err(e) = write_config(&new) {
        fail(&format!("{CONFIG}: {e}"), 1);
    }
    println!("net-setup: {CONFIG} written; it takes effect at the next boot");
    if let Some(s) = sections(&new).into_iter().find(|s| s.name == iface) {
        println!("  {}", describe(&s));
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

/// The networks the Wi-Fi driver sees, strongest first.
fn scan() -> Result<Vec<Network>, String> {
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
    println!("Setup ({CONFIG}, read at boot):");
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
        println!("  {}", wifi_status(&status));
    }
}

/// The Wi-Fi driver's `status` file as one line.
fn wifi_status(text: &str) -> String {
    let get = |key: &str| {
        text.lines().find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix('='))).unwrap_or("")
    };
    match get("state") {
        "joined" => format!("Wi-Fi  joined {:?}, link {}", get("network"), get("link")),
        "waiting" => "Wi-Fi  radio on, waiting for a network name".to_string(),
        other => format!("Wi-Fi  {other}"),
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
    fn driver_status() {
        assert_eq!(wifi_status("state=joined\nnetwork=Lab net\nlink=up\n"), "Wi-Fi  joined \"Lab net\", link up");
        assert_eq!(wifi_status("state=waiting\nlink=down\n"), "Wi-Fi  radio on, waiting for a network name");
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
    fn describes_name_not_passphrase() {
        let s = &sections("[interface.wlan0]\nipv4 = \"dhcp\"\nwifi = \"on\"\nssid = \"Lab net\"\npsk = \"12345678\"\n")[0];
        let line = describe(s);
        assert_eq!(line, "wlan0  IPv4 DHCP, Wi-Fi on, network \"Lab net\", passphrase set");
        assert!(!line.contains("1234"));
        let s = &sections("[interface.eth0]\nipv4 = \"static\"\naddress = \"10.0.0.2/24\"\nrouter = \"10.0.0.1\"\ndns = [\"10.0.0.1\"]\n")[0];
        assert_eq!(describe(s), "eth0   IPv4 static 10.0.0.2/24, router 10.0.0.1, DNS 10.0.0.1");
    }
}
