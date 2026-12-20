//! `wifi-set`: puts the Wi-Fi settings into the network setup file
//! `/etc/net/config.toml` (experiment `wifi`, redox-rpi #26, #927); the
//! same as `net-setup wifi`, kept for scripts (`wifi-config.py --serial`).
//!
//! On the Pi's own screen `wifi-set` starts `net-setup wifi`: it lists the
//! networks, shows the name while it is typed and applies the change
//! (#1267). Anywhere else, above all on the serial console, whose output ends
//! up in logs, it asks for the network name and the passphrase with the
//! terminal echo off and writes `wifi = "on"`, `ssid` and `psk` into
//! `[interface.wlan0]`; it prints only the lengths. `wifi-set on` and
//! `wifi-set off` only switch Wi-Fi. It only writes the file: the change
//! takes effect at the next boot, or at once with `net-setup apply` (or any
//! `net-setup` change, which reloads even when the file is unchanged, #994).

use std::os::unix::process::CommandExt;
use std::process;

use net_setup::{ask_hidden, check_wifi, edit, needs_dhcp, on_screen, quote, read_config, write_config, CONFIG};

fn main() {
    if std::env::args().len() == 1 && on_screen(|name| std::env::var(name).ok()) {
        let err = process::Command::new("net-setup").arg("wifi").exec();
        fail(&format!("net-setup: {err}"), 1);
    }
    let old = read_config().unwrap_or_else(|e| fail(&format!("{CONFIG}: {e}"), 1));
    let (keys, done) = match std::env::args().nth(1).as_deref() {
        Some(state @ ("on" | "off")) => (
            vec![("wifi", quote(state))],
            format!("wifi-set: Wi-Fi {state} in {CONFIG}; run net-setup apply to use it now"),
        ),
        Some(other) => fail(&format!("unknown argument {other:?}; use no argument, on or off"), 2),
        None => {
            let (ssid, psk) = ask_wifi("wifi-set");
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
    let mut keys = keys;
    if keys.contains(&("wifi", quote("on"))) && needs_dhcp(&old) {
        println!("wifi-set: wlan0 had no IPv4; DHCP switched on with Wi-Fi");
        keys.push(("ipv4", quote("dhcp")));
    }
    if let Err(err) = write_config(&edit(&old, "wlan0", &keys, &[])) {
        fail(&format!("{CONFIG}: {err}"), 1);
    }
    println!("{done}");
}

/// Network name and passphrase, asked without echo and checked.
fn ask_wifi(tool: &str) -> (String, String) {
    println!("{tool}: nothing typed here is shown; `net-setup wifi` shows the name and lists the networks");
    let Some(ssid) = ask_hidden(&format!("{tool}: network name (not shown)")) else {
        fail("no input", 1)
    };
    let Some(psk) = ask_hidden(&format!("{tool}: passphrase (not shown, empty for an open network)")) else {
        fail("no input", 1)
    };
    if let Err(err) = check_wifi(ssid.as_bytes(), psk.as_bytes()) {
        fail(&err, 2);
    }
    (ssid, psk)
}

fn fail(msg: &str, code: i32) -> ! {
    eprintln!("wifi-set: {msg}");
    process::exit(code);
}
