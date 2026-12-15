//! Takes private values out of the report before it is written anywhere.
//!
//! - the network name and the passphrase of `/etc/net/config.toml`, read
//!   only to find them in the text, also in their escaped forms;
//! - MAC addresses, with `:` or `-`, and without separators if the same
//!   address is in the text in one of the other forms;
//! - IPv6 addresses (an interface part can hold the MAC), except `::`,
//!   `::1` and the well-known multicast groups;
//! - public IPv4 addresses, except the ones the tests ping.

use std::net::{Ipv4Addr, Ipv6Addr};

/// Public addresses that say nothing about the tester.
const KNOWN: [Ipv4Addr; 2] = [Ipv4Addr::new(9, 9, 9, 9), Ipv4Addr::new(1, 1, 1, 1)];
/// Its four-part version number looks like an IPv4 address.
const VERSION_LINE: &str = "bcm2835-sdiod: firmware version";

pub struct Masker {
    /// What to look for and what to write instead, longest first.
    secrets: Vec<(String, &'static str)>,
}

impl Masker {
    /// From the text of `/etc/net/config.toml`.
    pub fn new(config: &str) -> Self {
        let mut m = Masker { secrets: Vec::new() };
        for line in config.lines() {
            let Some((key, raw)) = line.trim().trim_start_matches('#').split_once('=') else { continue };
            let with = match key.trim() {
                "ssid" => "<network>",
                "psk" => "<passphrase>",
                _ => continue,
            };
            if let Some((inner, value)) = toml_string(raw.trim()) {
                m.add(&inner, with);
                m.add(&value, with);
                m.add(&value.escape_debug().to_string(), with);
            }
        }
        m
    }

    pub fn add(&mut self, secret: &str, with: &'static str) {
        if !secret.is_empty() && !self.secrets.iter().any(|(s, _)| s == secret) {
            self.secrets.push((secret.to_string(), with));
            self.secrets.sort_by_key(|(s, _)| std::cmp::Reverse(s.len()));
        }
    }

    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (secret, with) in &self.secrets {
            out = replace(&out, secret, with);
        }
        let (mut out, macs) = macs(&out);
        for mac in macs {
            out = replace_bare(&out, &mac);
        }
        out.split_inclusive('\n').map(addresses).collect()
    }
}

/// The contents of a one-line TOML string: as written and unescaped.
fn toml_string(raw: &str) -> Option<(String, String)> {
    let quote = raw.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (mut inner, mut value) = (String::new(), String::new());
    let mut chars = raw[1..].chars();
    while let Some(c) = chars.next() {
        if c == quote {
            return Some((inner, value));
        }
        inner.push(c);
        if c != '\\' || quote == '\'' {
            value.push(c);
            continue;
        }
        let e = chars.next()?;
        inner.push(e);
        match e {
            'n' => value.push('\n'),
            't' => value.push('\t'),
            'r' => value.push('\r'),
            'u' | 'U' => {
                let hex: String = chars.by_ref().take(if e == 'u' { 4 } else { 8 }).collect();
                inner.push_str(&hex);
                value.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)?);
            }
            other => value.push(other),
        }
    }
    None
}

/// Replaces `what`; one of up to three characters only as a word of its own,
/// so a network called "a" does not take every "a" out of the report.
fn replace(text: &str, what: &str, with: &str) -> String {
    if what.chars().count() > 3 {
        return text.replace(what, with);
    }
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in text.match_indices(what) {
        let end = i + what.len();
        if !word(text[..i].chars().next_back()) && !word(text[end..].chars().next()) {
            out.push_str(&text[last..i]);
            out.push_str(with);
            last = end;
        }
    }
    out + &text[last..]
}

/// Takes out `aa:bb:cc:dd:ee:ff` and `aa-bb-cc-dd-ee-ff`; also returns the
/// addresses found, as twelve small hex digits.
fn macs(text: &str) -> (String, Vec<String>) {
    let b = text.as_bytes();
    let hex = |i: usize| b.get(i).is_some_and(u8::is_ascii_hexdigit);
    let joins = |i: usize| hex(i) || matches!(b.get(i), Some(b':' | b'-'));
    let (mut out, mut found) = (String::with_capacity(text.len()), Vec::new());
    let (mut i, mut last) = (0, 0);
    while i + 17 <= b.len() {
        let sep = b[i + 2];
        let mac = matches!(sep, b':' | b'-')
            && (0..6).all(|k| hex(i + 3 * k) && hex(i + 3 * k + 1))
            && (0..5).all(|k| b[i + 3 * k + 2] == sep)
            && (i == 0 || !joins(i - 1))
            && !hex(i + 17)
            && !(joins(i + 17) && hex(i + 18));
        if mac {
            out.push_str(&text[last..i]);
            out.push_str("<mac>");
            let bare: String = text[i..i + 17].chars().filter(char::is_ascii_hexdigit).collect();
            let bare = bare.to_lowercase();
            if !found.contains(&bare) {
                found.push(bare);
            }
            i += 17;
            last = i;
        } else {
            i += 1;
        }
    }
    (out + &text[last..], found)
}

fn replace_bare(text: &str, mac: &str) -> String {
    let low = text.to_ascii_lowercase(); // same byte positions
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in low.match_indices(mac) {
        out.push_str(&text[last..i]);
        out.push_str("<mac>");
        last = i + mac.len();
    }
    out + &text[last..]
}

/// IPv6 and public IPv4 addresses of one line.
fn addresses(line: &str) -> String {
    let version = line.contains(VERSION_LINE);
    let part = |c: char| c.is_alphanumeric() || matches!(c, ':' | '.' | '_');
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find(part) {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find(|c| !part(c)).unwrap_or(tail.len());
        out.push_str(&address(&tail[..end], version));
        rest = &tail[end..];
    }
    out + rest
}

fn address(token: &str, version: bool) -> String {
    let core = token.trim_end_matches(['.', ':']);
    // `fe80::` ends in colons itself.
    for t in [token, core] {
        if let Some(m) = v6(t) {
            return format!("{m}{}", &token[t.len()..]);
        }
    }
    if core.matches(':').count() >= 2 {
        // An address with a port after it, then `x:2001:db8::1`.
        if let Some((m, i)) = core.rfind(':').and_then(|i| Some((v6(&core[..i])?, i))) {
            return format!("{m}{}", &token[i..]);
        }
        for (i, _) in core.match_indices(':') {
            if let Some(m) = v6(&core[i + 1..]) {
                return format!("{}{m}{}", &token[..i + 1], &token[core.len()..]);
            }
        }
    }
    if !version {
        for piece in core.split(':') {
            if let Ok(ip) = piece.parse::<Ipv4Addr>() {
                if public(ip) {
                    return token.replace(piece, "<public ip>");
                }
            }
        }
    }
    token.to_string()
}

fn v6(t: &str) -> Option<String> {
    let ip: Ipv6Addr = t.parse().ok()?;
    let s = ip.segments();
    let group = s[0] >> 8 == 0xff && s[1..7] == [0; 6] && s[7] < 0x200;
    Some(match s[0] {
        _ if ip.is_unspecified() || ip.is_loopback() || group => t.to_string(),
        0xfe80..=0xfebf => "fe80::<masked>".into(),
        _ if s[0] >> 8 == 0xff => "<ipv6 group>".into(),
        0xfc00..=0xfeff => "<ipv6 local>".into(),
        _ => "<ipv6 global>".into(),
    })
}

fn public(ip: Ipv4Addr) -> bool {
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.octets()[0] == 0
        || ip.octets()[0] == 255
        || KNOWN.contains(&ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: &str) -> String {
        Masker::new("").apply(s)
    }

    #[test]
    fn names_and_passphrases() {
        let m = Masker::new("[interface.wlan0]\nwifi = \"on\"\nssid = \"Canary Net\"\npsk = \"canary-pass-1\"\n");
        assert_eq!(m.apply("joined Canary Net, canary-pass-1."), "joined <network>, <passphrase>.");
        // Escapes: as written in the file, as read, and as a log prints it.
        let m = Masker::new("ssid = \"Ca\\\"fé\\u0021\"\n  psk='li\\t'\n");
        assert_eq!(m.apply("[Ca\"fé!] [Ca\\\"fé!] [Ca\\\"fé\\u0021] [li\\t]"), "[<network>] [<network>] [<network>] [<passphrase>]");
        // A short name only as a word.
        let m = Masker::new("ssid = \"a\"");
        assert_eq!(m.apply("a cat, \"a\" wlan0"), "<network> cat, \"<network>\" wlan0");
        // The passphrase may contain the name.
        let m = Masker::new("ssid = \"Canary\"\npsk = \"Canary123\"");
        assert_eq!(m.apply("Canary123 Canary"), "<passphrase> <network>");
        // A setting that is commented out counts too.
        let m = Masker::new("# ssid = \"OldNet\"");
        assert_eq!(m.apply("OldNet"), "<network>");
    }

    #[test]
    fn mac_addresses() {
        assert_eq!(plain("mac B8-27-EB-12-34-56 up"), "mac <mac> up");
        assert_eq!(plain("MAC b8:27:eb:12:34:56"), "MAC <mac>");
        assert_eq!(plain("MAC b8:27:eb:12:34:56: ok"), "MAC <mac>: ok");
        assert_eq!(plain("b8:27:eb:12:34:56 id B827EB123456"), "<mac> id <mac>");
        for keep in ["12:34:56", "2026-12-15 08:54:58", "00000000", "é b8:27:eb:12:34"] {
            assert_eq!(plain(keep), keep);
        }
    }

    #[test]
    fn ipv6_addresses() {
        assert_eq!(plain("via fe80::ba27:ebff:fe12:3456 dev"), "via fe80::<masked> dev");
        assert_eq!(plain("2001:db8::ba27:ebff:fe12:3456/64"), "<ipv6 global>/64");
        assert_eq!(plain("[2001:db8::1]:443"), "[<ipv6 global>]:443");
        assert_eq!(plain("addr:2001:db8::1, fd00::5."), "addr:<ipv6 global>, <ipv6 local>.");
        assert_eq!(plain("2001:db8:1:2:3:4:5:6:53"), "<ipv6 global>:53");
        assert_eq!(plain("2001:db8::"), "<ipv6 global>");
        assert_eq!(plain("ff02::1:ff12:3456"), "<ipv6 group>");
        for keep in ["::1/128 ::/0", "ff02::1", "ff00::/8", "netstack::scheme::udp:154", "eth0: up"] {
            assert_eq!(plain(keep), keep);
        }
    }

    #[test]
    fn ipv4_addresses() {
        assert_eq!(plain("to 198.51.100.7:443."), "to <public ip>:443.");
        assert_eq!(plain("100.64.1.2/10"), "<public ip>/10");
        for keep in ["192.168.1.20/24 via 192.168.1.1", "9.9.9.9:53", "127.0.0.0/8", "224.0.0.0/4", "v0.9.0", "255.255.255.0"] {
            assert_eq!(plain(keep), keep);
        }
        let version = "bcm2835-sdiod: firmware version: wl0: version 7.45.98.118 (r1)";
        assert_eq!(plain(version), version);
    }
}
