//! Tests a Raspberry Pi 3 Model B from inside the image and leaves one
//! report file (redox-rpi #1030).
//!
//! ```text
//! net-setup wifi        first: the tester sets the Wi-Fi network
//! pi3b-test             all tests, as root
//! ```
//!
//! Each test has a time limit and gives one PASS, FAIL or SKIP line; the
//! next one runs whatever the last one gave. The report is written again
//! after every test, so a test that takes the system down leaves the
//! results before it. It goes into `PI3BTEST.TXT` on the card's boot
//! partition (see `fat`), and into `/home/root/pi3b-test.txt`.
//!
//! The network name and the passphrase are read only to take them out of
//! the report (see `mask`); they are never asked for, printed or stored.
//! Nothing is sent anywhere.

mod fat;
mod mask;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use mask::Masker;

const CONFIG: &str = "/etc/net/config.toml";
const WIFI_STATUS: &str = "/scheme/wifi.wlan0/status";
const BOOT_LOG: &str = "/var/log/boot.log";
const KERNEL_LOG: &str = "/scheme/sys/log";
const BOOT_PARTITION: &str = "/scheme/disk.mmc/0p0";
const REPORT_83: &[u8; 11] = b"PI3BTESTTXT";
const REPORT: &str = "/home/root/pi3b-test.txt";
const WORK: &str = "/tmp/pi3b-test";
/// Larger than RedoxFS's cache, so reading it back reads the card.
const SD_FILE: &str = "/home/root/pi3b-test.bin";
const SD_MIB: usize = 32;
const PING: &str = "9.9.9.9";
const HOST: &str = "redox-os.org";
const DOWNLOAD_HOST: &str = "github.com";
const DOWNLOAD: &str = "https://github.com/redox-rpi/pkg/releases/download/v0.9.0/coreutils.pkgar";
const DOWNLOAD_SHA256: &str = "1e8bfe47f15d5565e00f85102b1721a50f1746492d220bf68b75e77d751f739e";
const STARTS: usize = 300;
const MAX_LINES: usize = 400;

#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    Pass,
    Fail,
    Skip,
}
use Verdict::{Fail, Pass, Skip};

type Outcome = (Verdict, String);

fn pass(s: impl Into<String>) -> Outcome {
    (Pass, s.into())
}
fn failed(s: impl Into<String>) -> Outcome {
    (Fail, s.into())
}
fn skip(s: impl Into<String>) -> Outcome {
    (Skip, s.into())
}

struct Run {
    results: Vec<(&'static str, Verdict, String, Duration)>,
    card: Result<(), String>,
}

fn main() {
    if std::env::args().len() > 1 {
        println!("usage: pi3b-test\nTests this Pi and writes PI3BTEST.TXT on the boot partition of the card.");
        println!("Run `net-setup wifi` first, with the Ethernet cable plugged in.");
        return;
    }
    if let Err(e) = fs::read(CONFIG) {
        eprintln!("pi3b-test: {CONFIG}: {e}. Log in as root.");
        std::process::exit(1);
    }
    let _ = fs::create_dir_all(WORK);
    println!("Raspberry Pi 3 Model B test, about 5 minutes. Please leave the cable and");
    println!("the keyboard alone until it asks.\n");

    let mut run = Run { results: Vec::new(), card: Ok(()) };
    run.test("board", 15, board);
    run.test("cpu-memory", 15, cpu_memory);
    run.test("temperature", 15, temperature);
    run.test("sd-card", 180, sd_card);
    run.test("usb", 15, usb);
    run.test("eth0-link", 30, || link("eth0"));
    let eth = run.after("eth0-link", "eth0-address", 45, || address("eth0"));
    run.when(eth, "eth0-ping", 60, || ping_out("eth0"));
    run.when(eth, "dns", 45, dns);
    run.test("starts", 300, starts);
    run.test("wifi-chip", 30, wifi_chip);
    // Not only after a PASS: what the driver says counts, not its log lines.
    let on = wifi_wanted(&text(CONFIG)) && !matches!(wifi_state().0.as_str(), "" | "off");
    let joined = run.when(on, "wifi-join", 90, wifi_join);
    let wlan = run.when(joined, "wlan0-address", 60, || address("wlan0"));
    // From here on only Wi-Fi may carry the packets.
    let before = if wlan { fs::read(CONFIG).ok() } else { None };
    let alone = run.when(wlan, "cable-out", 220, cable_out);
    // Three questions apart: does Wi-Fi carry packets, does the router let
    // this device out, does a longer transfer arrive whole (Test 1072).
    run.when(alone, "wlan0-router", 60, wifi_router);
    let out = run.when(alone, "wlan0-internet", 110, wifi_internet);
    run.when(out, "wlan0-download", 200, download);
    run.when(alone, "wifi-rejoin", 240, wifi_rejoin);
    if let Some(before) = before {
        // eth0 as it was, also if cable-out had to switch it off.
        if fs::read(CONFIG).is_ok_and(|now| now != before) && fs::write(CONFIG, &before).is_ok() {
            command("net-setup", &["apply"], 60);
        }
    }
    run.test("log", 30, log);

    println!("\nCollecting the system state ...");
    let text = run.report(None, true);
    run.save(&text);
    println!("\n{}", run.summary());
    match &run.card {
        Ok(()) => {
            println!("Report: PI3BTEST.TXT on the boot partition of the card (REDOXBOOT).");
            println!("Type `shutdown`, wait 10 seconds, switch the Pi off and read the card on a PC.");
        }
        Err(e) => {
            println!("The report could not be put on the boot partition: {e}.");
            println!("Please send a photo of this screen. The report is also in {REPORT}.");
        }
    }
}

impl Run {
    /// One test in its own thread: if it does not come back in time, it
    /// fails and the next one starts.
    fn test(&mut self, name: &'static str, limit: u64, f: impl FnOnce() -> Outcome + Send + 'static) -> bool {
        // First on the card: if this test hangs the Pi, the report says so.
        let text = self.report(Some(name), false);
        self.save(&text);
        print!("      {name} ...\r");
        let _ = io::stdout().flush();
        let start = Instant::now();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(f());
        });
        let (verdict, detail) = receive(&rx, limit).unwrap_or_else(|e| match e {
            mpsc::TryRecvError::Empty => failed(format!("no result in {limit} s")),
            mpsc::TryRecvError::Disconnected => failed("the test itself crashed"),
        });
        self.add(name, verdict, detail, start.elapsed());
        verdict == Pass
    }

    fn when(&mut self, go: bool, name: &'static str, limit: u64, f: impl FnOnce() -> Outcome + Send + 'static) -> bool {
        if go {
            return self.test(name, limit, f);
        }
        self.add(name, Skip, "an earlier test it needs did not pass".into(), Duration::ZERO);
        false
    }

    fn after(&mut self, needs: &str, name: &'static str, limit: u64, f: impl FnOnce() -> Outcome + Send + 'static) -> bool {
        let go = self.results.iter().any(|r| r.0 == needs && r.1 == Pass);
        self.when(go, name, limit, f)
    }

    fn add(&mut self, name: &'static str, verdict: Verdict, detail: String, took: Duration) {
        let detail = masker().apply(&detail.replace('\n', " "));
        println!("{}", line(name, verdict, &detail));
        self.results.push((name, verdict, detail, took));
    }

    /// Fits one 80x25 screen, for a photo.
    fn summary(&self) -> String {
        let count = |v| self.results.iter().filter(|r| r.1 == v).count();
        let mut s: String = self.results.iter().map(|(n, v, d, _)| line(n, *v, d) + "\n").collect();
        s += &format!("{} passed, {} failed, {} skipped\n", count(Pass), count(Fail), count(Skip));
        s
    }

    /// The report, masked. `now` is the test about to run.
    fn report(&self, now: Option<&str>, full: bool) -> String {
        let m = masker();
        let mut body = String::new();
        for (name, verdict, detail, took) in &self.results {
            body += &format!("{} {name:<15} {detail} ({:.1} s)\n", word(*verdict), took.as_secs_f32());
        }
        if let Some(name) = now {
            body += &format!("....  {name:<15} started; if this is the last line, the test run ended here\n");
        }
        if full {
            body += "\n== Driver lines of this boot\n";
            let log = boot_log();
            let lines = driver_lines(&log);
            let cut = lines.len().saturating_sub(MAX_LINES);
            if cut > 0 {
                body += &format!("({cut} older lines left out)\n");
            }
            body += &(lines[cut..].join("\n") + "\n\n");
            body += &bugreport();
        }
        format!("{}\n{}", fat::MARK, m.apply(&body))
    }

    fn save(&mut self, text: &str) {
        let _ = fs::write(REPORT, text);
        let text = text.to_string();
        // With a limit, as the card or its driver may be what is broken.
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(to_card(&text).map_err(|e| e.to_string()));
        });
        self.card = receive(&rx, 30).unwrap_or(Err("no answer from the card in 30 s".into()));
    }
}

fn to_card(text: &str) -> io::Result<()> {
    let mut dev = OpenOptions::new().read(true).write(true).open(BOOT_PARTITION)?;
    let at = fat::find(&mut dev, REPORT_83)?;
    fat::write(&mut dev, &at, text)
}

fn word(v: Verdict) -> &'static str {
    match v {
        Pass => "PASS ",
        Fail => "FAIL ",
        Skip => "SKIP ",
    }
}

/// One result on one screen line.
fn line(name: &str, v: Verdict, detail: &str) -> String {
    format!("{} {name:<15} {detail}", word(v)).chars().take(79).collect()
}

/// Read again for every use: the settings can change during the run.
fn masker() -> Masker {
    let mut m = Masker::new(&text(CONFIG));
    // The name in use, as the driver shows it.
    if let Some(name) = value(&text(WIFI_STATUS), "network") {
        m.add(&name, "<network>");
    }
    // The board serial number holds the MAC address.
    for word in text("/scheme/rpi-firmware/board").split(|c: char| !c.is_ascii_hexdigit()) {
        if word.len() == 16 && !word.ends_with("00000000") {
            m.add(word, "<serial>");
            m.add(&word[8..], "<serial>");
        }
    }
    m
}

// Helpers

/// Waits for a message by looking again and again: a thread asleep in
/// `recv_timeout` is not woken once the process has started a program in the
/// meantime, and comes back only at the end of its time.
fn receive<T>(rx: &mpsc::Receiver<T>, limit: u64) -> Result<T, mpsc::TryRecvError> {
    let start = Instant::now();
    loop {
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) if start.elapsed().as_secs() < limit => thread::sleep(Duration::from_millis(5)),
            other => return other,
        }
    }
}

/// A file's text; empty if it cannot be read or does not answer in 10 s.
fn text(path: &str) -> String {
    let path = path.to_string();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default());
    });
    receive(&rx, 10).unwrap_or_default()
}

/// This boot's log: logsink's file on a card; with the root in RAM there is
/// none, and the kernel's buffer has the same lines (Test 1071).
fn boot_log() -> String {
    let log = text(BOOT_LOG);
    if log.is_empty() { text(KERNEL_LOG) } else { log }
}

fn value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=').map(|v| v.trim().to_string()))
}

/// A command's exit status and its output; killed after `limit` seconds.
fn command(cmd: &str, args: &[&str], limit: u64) -> (Option<i32>, String) {
    let child = Command::new(cmd)
        .args(args)
        .env("HOME", WORK)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return (None, format!("{cmd}: {e}")),
    };
    let (tx, rx) = mpsc::channel();
    let pipes: [Option<Box<dyn Read + Send>>; 2] =
        [child.stdout.take().map(|p| Box::new(p) as _), child.stderr.take().map(|p| Box::new(p) as _)];
    for mut p in pipes.into_iter().flatten() {
        let tx = tx.clone();
        thread::spawn(move || {
            let mut b = Vec::new();
            let _ = p.read_to_end(&mut b);
            let _ = tx.send(String::from_utf8_lossy(&b).into_owned());
        });
    }
    let start = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code(),
            Ok(None) if start.elapsed().as_secs() < limit => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return (None, format!("{cmd} did not end in {limit} s"));
            }
        }
    };
    let out = (0..2).filter_map(|_| receive(&rx, 2).ok()).collect();
    (code, out)
}

fn wait_for<T>(secs: u64, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return Some(v);
        }
        if start.elapsed().as_secs() >= secs {
            return None;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn last_line(s: &str) -> &str {
    s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no output").trim()
}

/// Gateway and interface of the IPv4 default route, the first one listed.
fn default_route(routes: &str) -> Option<(Ipv4Addr, String)> {
    routes.lines().find_map(|l| {
        let mut w = l.strip_prefix("default via ")?.split_whitespace();
        let ip = w.next()?.parse().ok()?;
        (w.next()? == "dev").then(|| w.next().map(|d| (ip, d.to_string())))?
    })
}

fn route() -> Option<(Ipv4Addr, String)> {
    default_route(&text("/scheme/netcfg/route/list"))
}

fn link_up(iface: &str) -> bool {
    text(&format!("/scheme/netcfg/ifaces/{iface}/link")).trim() == "1"
}

fn ipv4(iface: &str) -> Option<String> {
    let list = text(&format!("/scheme/netcfg/ifaces/{iface}/addr/list"));
    let a = list.lines().find(|l| l.contains('.') && !l.contains(':') && !l.starts_with("0."))?;
    Some(a.trim().to_string())
}

// Tests

fn board() -> Outcome {
    let dtb = fs::read("/scheme/kernel.dtb").unwrap_or_default();
    let model = model(&dtb).unwrap_or("unknown board".into());
    let release = text("/etc/redox-rpi-release");
    let build = value(&release, "BUILD_ID").unwrap_or("without an ID".into());
    let what = format!("{model}, build {}", build.trim_matches('"'));
    if model.starts_with("Raspberry Pi 3 Model B") && !model.contains("Plus") && !model.contains("B+") { pass(what) } else { failed(what) }
}

/// The board's name in the devicetree, its first text of that form.
fn model(dtb: &[u8]) -> Option<String> {
    let at = dtb.windows(12).position(|w| w == b"Raspberry Pi")?;
    let name = dtb[at..].split(|&b| b == 0).next()?;
    Some(String::from_utf8_lossy(name).into_owned())
}

fn cpu_memory() -> Outcome {
    let cpus = text("/scheme/sys/cpu").lines().find_map(|l| l.strip_prefix("CPUs:")?.trim().parse::<u32>().ok()).unwrap_or(0);
    let kib = memory_kib(&command("free", &[], 10).1).unwrap_or(0);
    let what = format!("{cpus} CPUs, {} MiB memory", kib / 1024);
    if cpus == 4 && kib >= 700 * 1024 { pass(what) } else { failed(what) }
}

fn memory_kib(free: &str) -> Option<u64> {
    free.lines().find_map(|l| l.trim().strip_prefix("Mem:")?.split_whitespace().next()?.parse().ok())
}

fn temperature() -> Outcome {
    let t = text("/scheme/rpi-firmware/temperature").trim().parse::<u32>().ok();
    let raw = text("/scheme/rpi-firmware/throttled");
    let flags = u32::from_str_radix(raw.trim().trim_start_matches("0x"), 16).ok();
    let (Some(t), Some(flags)) = (t, flags) else { return failed("no values from the firmware") };
    // Bits 0-3: now; bits 16-19: since power-on.
    let power = if flags & 0x1_0001 != 0 { ", supply voltage too low" } else { "" };
    let what = format!("{}.{} C, throttled 0x{flags:x}{power}", t / 1000, t % 1000 / 100);
    if t < 85_000 && flags & 0xf == 0 { pass(what) } else { failed(what) }
}

/// Numbers that depend on the block, so blocks that change places show up.
fn pattern(block: usize) -> Vec<u8> {
    let mut x = block as u64 ^ 0x9e37_79b9_7f4a_7c15;
    let mut out = Vec::with_capacity(1 << 20);
    while out.len() < 1 << 20 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

fn sd_card() -> Outcome {
    let r = sd_test();
    let gone = fs::remove_file(SD_FILE).and_then(|()| match fs::metadata(SD_FILE) {
        Err(_) => Ok(()),
        Ok(_) => Err(io::Error::other("still there after deleting")),
    });
    match (r, gone) {
        (Ok(s), Ok(())) => pass(s),
        (Err(e), _) | (_, Err(e)) => failed(e.to_string()),
    }
}

fn sd_test() -> io::Result<String> {
    let start = Instant::now();
    let mut f = File::create(SD_FILE)?;
    for i in 0..SD_MIB {
        f.write_all(&pattern(i))?;
    }
    f.sync_all()?;
    drop(f);
    let write = start.elapsed().as_secs_f32();
    let mut f = File::open(SD_FILE)?;
    let mut buf = vec![0; 1 << 20];
    let mut time = Duration::ZERO;
    for i in 0..SD_MIB {
        let t = Instant::now();
        f.read_exact(&mut buf)?;
        time += t.elapsed();
        if buf != pattern(i) {
            return Err(io::Error::other(format!("MiB {i} reads back differently")));
        }
    }
    let mib = SD_MIB as f32;
    Ok(format!("{SD_MIB} MiB same, write {:.1} MiB/s, read {:.1} MiB/s", mib / write, mib / time.as_secs_f32()))
}

fn usb() -> Outcome {
    let log = boot_log();
    let count = |w: &str| log.lines().filter(|l| l.contains("dwc2d: ") && l.contains(w)).count();
    let net = ["LAN9514", "LAN7800", "CDC Ethernet", "RTL815x"].into_iter().find(|n| count(&format!("{n} at address")) > 0);
    let what = format!("{} hubs, {} keyboards, Ethernet {}", count("hub at address"), count("keyboard at address"), net.unwrap_or("none"));
    if net.is_some() { pass(what) } else { failed(what) }
}

fn link(iface: &'static str) -> Outcome {
    match wait_for(15, || link_up(iface).then_some(())) {
        Some(()) => pass("up"),
        None => failed("no link; is the cable plugged in?"),
    }
}

fn address(iface: &'static str) -> Outcome {
    match wait_for(30, || ipv4(iface)) {
        Some(a) => pass(a),
        None => failed("no IPv4 address from DHCP"),
    }
}

fn replies(ping: &str) -> usize {
    ping.lines().filter(|l| l.contains(" time=")).count()
}

/// Echo replies to `count` pings.
fn answers(to: &str, count: u32) -> u32 {
    let out = command("ping", &["-c", &count.to_string(), to], 3 * u64::from(count) + 10).1;
    replies(&out) as u32
}

/// The default route's router, if it is on `iface`.
fn router_on(iface: &str) -> Result<String, String> {
    match route() {
        None => Err("no default route".into()),
        Some((_, dev)) if dev != iface => Err(format!("the default route is on {dev}")),
        Some((gateway, _)) => Ok(gateway.to_string()),
    }
}

fn ping_out(iface: &'static str) -> Outcome {
    let gateway = match router_on(iface) {
        Ok(g) => g,
        Err(e) => return failed(e),
    };
    match (answers(&gateway, 3) > 0, answers(PING, 3) > 0) {
        (true, true) => pass(format!("router and {PING} answer")),
        // Some routers do not answer; the way out works.
        (false, true) => pass(format!("{PING} answers, the router does not")),
        (true, false) => failed(format!("router answers, {PING} does not")),
        (false, false) => failed(format!("neither the router nor {PING} answers")),
    }
}

/// Whether Wi-Fi itself carries packets, whatever is behind the router.
fn wifi_router() -> Outcome {
    const COUNT: u32 = 10;
    let gateway = match router_on("wlan0") {
        Ok(g) => g,
        Err(e) => return failed(e),
    };
    match answers(&gateway, COUNT) {
        // It may just not answer pings.
        0 if answers(PING, 3) > 0 => pass(format!("the router does not answer, {PING} does")),
        0 => failed("Wi-Fi joined, but no packet comes back"),
        n if n + 1 >= COUNT => pass(format!("router answers {n} of {COUNT} pings")),
        n => failed(format!("router answers only {n} of {COUNT} pings")),
    }
}

/// Some networks drop pings, some let only web traffic out, some want a start
/// page accepted first. A ping or the download's port is enough for a PASS.
fn wifi_internet() -> Outcome {
    let pings = answers(PING, 5);
    if pings > 0 {
        return internet(pings, None, None);
    }
    let web = |scheme: &str| {
        let url = format!("{scheme}://{DOWNLOAD_HOST}/");
        command("curl", &["-sSI", "--connect-timeout", "15", "--max-time", "25", "-o", "/dev/null", &url], 30).0
    };
    let https = web("https");
    let http = if https == Some(0) { None } else { web("http") };
    internet(0, https, http)
}

/// From the answered pings and curl's exit status for port 443 and port 80.
fn internet(pings: u32, https: Option<i32>, http: Option<i32>) -> Outcome {
    const NO_NAME: Option<i32> = Some(6);
    match (pings, https, http) {
        (1.., _, _) => pass(format!("{PING} answers {pings} of 5 pings")),
        (_, Some(0), _) => pass(format!("no ping answer, but {DOWNLOAD_HOST} port 443 does")),
        (_, _, Some(0)) => failed("router works, only port 80 answers: a start page to accept?"),
        (_, NO_NAME, _) => failed("router works, no ping answer and no name lookup behind it"),
        _ => failed("router works, no internet behind it (ping, ports 443 and 80)"),
    }
}

fn dns() -> Outcome {
    match (HOST, 443).to_socket_addrs().map(|a| a.count()) {
        Ok(n) if n > 0 => pass(format!("{HOST} found")),
        Ok(_) => failed(format!("{HOST}: no address")),
        Err(e) => failed(format!("{HOST}: {e}")),
    }
}

fn starts() -> Outcome {
    let start = Instant::now();
    let mut bad = Vec::new();
    for i in 0..STARTS {
        let cmd = ["/usr/bin/ls", "/usr/bin/pwd"][i % 2];
        let (code, out) = command(cmd, &[], 10);
        if code != Some(0) {
            bad.push(format!("{cmd}: {}", code.map_or(last_line(&out).to_string(), |c| format!("status {c}"))));
        }
    }
    match bad.first() {
        None => pass(format!("{STARTS} programs in {:.0} s", start.elapsed().as_secs_f32())),
        Some(b) => failed(format!("{} of {STARTS} failed, first {b}", bad.len())),
    }
}

fn wifi_state() -> (String, String) {
    let s = text(WIFI_STATUS);
    (value(&s, "state").unwrap_or_default(), value(&s, "error").unwrap_or_default())
}

/// `wifi = "on"` in the setup file.
fn wifi_wanted(config: &str) -> bool {
    config.lines().any(|l| l.split_once('=').is_some_and(|(k, v)| k.trim() == "wifi" && v.trim().starts_with("\"on\"")))
}

fn wifi_chip() -> Outcome {
    if !wifi_wanted(&text(CONFIG)) {
        return skip("Wi-Fi is off; run `net-setup wifi` first");
    }
    let (state, error) = wifi_state();
    if state.is_empty() {
        return failed("the Wi-Fi driver does not answer");
    }
    if state == "off" {
        return failed(format!("chip off: {}", if error.is_empty() { "no reason given" } else { &error }));
    }
    let log = boot_log();
    let last = |w: &str| log.lines().rev().find_map(|l| Some(l.split_once(w)?.1.trim().to_string()));
    let file = last("bcm2835-sdiod: firmware /").map(|f| f.split(',').next().unwrap_or("").rsplit('/').next().unwrap_or("").to_string());
    let id = last("chip ID OK ");
    match (file, last("bcm2835-sdiod: firmware version:")) {
        (Some(f), Some(_)) => pass(format!("chip {}, {f} runs", id.unwrap_or("?".into()))),
        _ => failed("no firmware version in the log"),
    }
}

fn wifi_join() -> Outcome {
    match wait_for(75, || (wifi_state().0 == "joined").then_some(())) {
        Some(()) => pass("joined"),
        None => {
            let (state, error) = wifi_state();
            failed(format!("{state}{}{error}", if error.is_empty() { "" } else { ": " }))
        }
    }
}

/// Asks for the cable; without an answer in two minutes eth0 is switched off
/// instead, which takes its route away just as well.
fn cable_out() -> Outcome {
    println!("\x07\n>>> Now unplug the Ethernet cable from the Pi (you have 2 minutes). <<<");
    let only_wifi = || (!link_up("eth0") || ipv4("eth0").is_none()) && route().is_some_and(|(_, d)| d == "wlan0");
    if wait_for(120, || (!link_up("eth0")).then_some(())).is_some() {
        return match wait_for(30, || only_wifi().then_some(())) {
            Some(()) => pass("cable out, default route on wlan0"),
            None => failed("cable out, but no default route on wlan0"),
        };
    }
    command("net-setup", &["off", "eth0"], 30);
    match wait_for(20, || only_wifi().then_some(())) {
        Some(()) => pass("cable left in, eth0 switched off instead"),
        None => failed("cable left in, and no default route on wlan0"),
    }
}

fn download() -> Outcome {
    let path = format!("{WORK}/download");
    let start = Instant::now();
    let (code, out) = command("curl", &["-sSL", "--max-time", "150", "-o", &path, DOWNLOAD], 160);
    let took = start.elapsed().as_secs_f32();
    let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let sum = command("sha256sum", &[&path], 30).1;
    let _ = fs::remove_file(&path);
    if code != Some(0) {
        return failed(last_line(&out));
    }
    if !sum.starts_with(DOWNLOAD_SHA256) {
        return failed(format!("{size} bytes with a wrong checksum"));
    }
    pass(format!("{} KiB in {took:.1} s, checksum right", size / 1024))
}

fn wifi_rejoin() -> Outcome {
    command("net-setup", &["wifi", "off"], 40);
    if wait_for(20, || (wifi_state().0 == "off").then_some(())).is_none() {
        command("net-setup", &["wifi", "on"], 60);
        return failed("Wi-Fi did not switch off");
    }
    let start = Instant::now();
    command("net-setup", &["wifi", "on"], 60);
    if wait_for(60, || (wifi_state().0 == "joined").then_some(())).is_none() {
        let (state, error) = wifi_state();
        return failed(format!("not joined again: {state} {error}"));
    }
    let up = start.elapsed().as_secs();
    if wait_for(30, || ipv4("wlan0").and(route())).is_none() {
        return failed("joined again, but no address or route");
    }
    let (v, detail) = wifi_router();
    (v, format!("joined again after {up} s, {detail}"))
}

/// The kernel's and relibc's words for a panic, an ended or crashed program.
const BAD: [&str; 5] = ["KERNEL PANIC", "RELIBC PANIC", "OUT OF MEMORY", "UNHANDLED EXCEPTION", "main loop stuck"];

fn bad_lines(log: &str) -> (Vec<&str>, usize) {
    let bad = log.lines().filter(|l| BAD.iter().any(|b| l.contains(b))).collect();
    let errors = log.lines().filter(|l| l.contains("ERROR") || l.to_lowercase().contains("error:")).count();
    (bad, errors)
}

fn log() -> Outcome {
    let log = boot_log();
    if log.is_empty() {
        return failed("no log of this boot");
    }
    let (bad, errors) = bad_lines(&log);
    let lines = log.lines().count();
    match bad.first() {
        None => pass(format!("{lines} lines, no panic or crash, {errors} error lines")),
        Some(b) => failed(format!("{} bad lines, first: {b}", bad.len())),
    }
}

// Report

fn driver_lines(log: &str) -> Vec<&str> {
    let from = ["bcm2835-sdiod: ", "bcm2835-sdhostd: ", "rpi-firmwared: ", "dwc2d: ", "DHCP: ", "dhcpd: ", "timesync: ", "init: "];
    log.lines()
        .filter(|l| from.iter().any(|f| l.contains(f)) || BAD.iter().any(|b| l.contains(b)) || l.contains("ERROR"))
        .collect()
}

/// The system state, by `bugreport` (#759).
fn bugreport() -> String {
    let (code, out) = command("bugreport", &["--no-upload", "pi3b-test"], 150);
    let file = fs::read_dir(WORK).ok().into_iter().flatten().flatten().map(|e| e.path()).find(|p| {
        p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("bugreport-"))
    });
    let Some(file) = file else {
        return format!("== bugreport gave no file (status {code:?}): {}\n", last_line(&out));
    };
    let s = text(&file.to_string_lossy());
    // Not masked yet, so it does not stay.
    let _ = fs::remove_file(file);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        let list = "default via fe80::2 dev eth0 src fec0::1\ndefault via 10.0.2.2 dev eth0 src 10.0.2.15\n10.0.2.0/24  dev eth0\n";
        assert_eq!(default_route(list), Some((Ipv4Addr::new(10, 0, 2, 2), "eth0".into())));
        assert_eq!(default_route("10.0.2.0/24  dev eth0\n"), None);
    }

    #[test]
    fn output_of_other_programs() {
        assert_eq!(memory_kib("             total      used      free\nMem:        968040     78804    889236\n"), Some(968040));
        assert_eq!(replies("From 10.0.2.2 icmp_seq=0 time=3.098ms\nFrom 10.0.2.2 icmp_seq=1 timeout\n"), 1);
        assert_eq!(replies("2 packets transmitted, 0 packets received"), 0);
        assert_eq!(value("state=joined\nnetwork=a=b\n", "network").as_deref(), Some("a=b"));
        assert!(wifi_wanted("[interface.wlan0]\nwifi = \"on\"\n"));
        assert!(!wifi_wanted("# wifi = \"on\"\nwifi = \"off\"\n"));
    }

    #[test]
    fn internet_behind_the_router() {
        let passes = |p, https, http| internet(p, https, http).0 == Verdict::Pass;
        assert!(passes(1, None, None));
        assert!(passes(0, Some(0), None));
        assert!(!passes(0, Some(28), Some(0)));
        assert!(!passes(0, Some(6), Some(6)));
        assert!(!passes(0, None, None));
        assert!(internet(0, Some(28), Some(0)).1.contains("start page"));
        assert!(internet(0, Some(6), Some(6)).1.contains("name lookup"));
    }

    #[test]
    fn log_lines() {
        let log = "dwc2d: ready\nUNHANDLED EXCEPTION, CPU #1, PID 9, NAME x\n[a ERROR] b\nls: c\n";
        assert_eq!(bad_lines(log), (vec!["UNHANDLED EXCEPTION, CPU #1, PID 9, NAME x"], 1));
        assert_eq!(driver_lines(log).len(), 3);
    }

    #[test]
    fn screen_lines() {
        assert_eq!(line("usb", Pass, "ok"), "PASS  usb             ok");
        assert_eq!(line("usb", Fail, &"é".repeat(200)).chars().count(), 79);
    }

    #[test]
    fn board_name() {
        assert_eq!(model(b"\0\x03\0\0\0\x1bRaspberry Pi 3 Model B Rev 1.2\0\0x").as_deref(), Some("Raspberry Pi 3 Model B Rev 1.2"));
        assert_eq!(model(b"other"), None);
    }

    #[test]
    fn receiving() {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || tx.send(7));
        assert_eq!(receive(&rx, 5), Ok(7));
        assert_eq!(receive(&rx, 5), Err(mpsc::TryRecvError::Disconnected));
        let (_tx, rx) = mpsc::channel::<u8>();
        assert_eq!(receive(&rx, 0), Err(mpsc::TryRecvError::Empty));
    }

    #[test]
    fn sd_pattern() {
        assert_eq!(pattern(0).len(), 1 << 20);
        assert_ne!(pattern(1), pattern(2));
    }
}
