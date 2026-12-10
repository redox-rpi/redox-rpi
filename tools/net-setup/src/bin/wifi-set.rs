//! `wifi-set`: puts the Wi-Fi settings into the network setup file
//! `/etc/net/config.toml` (experiment `wifi`, redox-rpi #26, #927); the
//! same as `net-setup wifi`, kept for scripts (`wifi-config.py --serial`).
//!
//! `wifi-set` asks for the network name and the passphrase with the
//! terminal echo off and writes `wifi = "on"`, `ssid` and `psk` into
//! `[interface.wlan0]`; it prints only the lengths. `wifi-set on` and
//! `wifi-set off` only switch Wi-Fi. It only writes the file: the change
//! takes effect at the next boot, or at once with `net-setup apply` (or any
//! `net-setup` change, which reloads even when the file is unchanged, #994).

use std::process;

use net_setup::{ask_hidden, check_wifi, edit, needs_dhcp, quote, read_config, write_config, CONFIG};

fn main() {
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
