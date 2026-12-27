//! logsink: keeps the system log on the card and sends it to a syslog server
//! (#836).
//!
//! The kernel log (/scheme/sys/log, 1 MiB) holds the kernel's lines and every
//! line of logd, which copies each line to /scheme/debug. logsink reads it
//! every second and passes the new lines to two sinks:
//!
//! - file: /var/log/boot.log on the card root. At start the files move up
//!   one number (boot.log becomes boot.log.1, the previous boot); a file of
//!   MAX_FILE also moves up. Files older than KEEP_SECS and files beyond
//!   MAX_TOTAL are deleted, never boot.log and boot.log.1. Off on a RAM root
//!   (DISK_LIVE_ADDR, network or direct boot) and with LOG_FILE=off.
//! - syslog: RFC 5424 over UDP to LOG_SERVER=host[:port] (port 514), once a
//!   default route exists. Never blocks: a queue of MAX_QUEUE lines, the
//!   oldest dropped and counted while the server or the network is away.
//!   Off when LOG_SERVER is not set. netstack's lines about packets it
//!   dropped go to the file only: sent to the server they would be dropped
//!   and logged again, without end (#1268).
//!
//!   The HOSTNAME field is LOG_HOSTNAME if set, else /etc/hostname. In
//!   LOG_HOSTNAME, `{mac}` stands for the last six hex digits of eth0's
//!   address, so every board (and every QEMU run) sends under its own name
//!   (#842).
//!
//! LOG_SERVER, LOG_HOSTNAME and LOG_FILE come from the kernel environment
//! (cmdline.txt, through rpi-boot-stub) or from /etc/logsink.conf
//! (NAME=value lines); the environment wins. The repository names no server.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const KERNEL_LOG: &str = "/scheme/sys/log";
const KERNEL_LOG_SIZE: usize = 1024 * 1024;
const LOG_DIR: &str = "/var/log";
const LOG_NAME: &str = "boot.log";
const CONF: &str = "/etc/logsink.conf";
const ROUTES: &str = "/scheme/netcfg/route/list";
const MAC: &str = "/scheme/netcfg/ifaces/eth0/mac";

const POLL: Duration = Duration::from_secs(1);
/// One file at most this long; then it moves up a number.
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// All files together; the oldest go first (boot.log and boot.log.1 stay).
const MAX_TOTAL: u64 = 16 * 1024 * 1024;
/// About 48 hours, by the time a file was last written.
const KEEP_SECS: u64 = 48 * 3600;
/// Highest file number kept at all.
const MAX_FILES: u32 = 64;
const PRUNE_EVERY: Duration = Duration::from_secs(3600);
/// Before this the clock is not set yet (no RTC): no age-based deletion.
const CLOCK_VALID: u64 = 1_767_225_600; // 2026-01-01

const MAX_QUEUE: usize = 4096;
const MAX_DATAGRAM: usize = 1024;
const LOOKUP_EVERY: Duration = Duration::from_secs(10);
/// How much of the last read stays to find the place in the next one.
const TAIL: usize = 4096;

fn clock_ns(clock: libc::clockid_t) -> u128 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(clock, &mut ts) };
    ts.tv_sec as u128 * 1_000_000_000 + ts.tv_nsec as u128
}

fn now_ms() -> u128 {
    clock_ns(libc::CLOCK_REALTIME) / 1_000_000
}

fn uptime_ms() -> u128 {
    clock_ns(libc::CLOCK_MONOTONIC) / 1_000_000
}

/// "YYYY-MM-DDTHH:MM:SS.mmmZ" (days to civil date after Howard Hinnant).
fn rfc3339(ms: u128) -> String {
    let unix = (ms / 1000) as u64;
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60,
        ms % 1000
    )
}

// ---- settings ----

struct Settings {
    file: bool,
    server: Option<String>,
    hostname: Option<String>,
    why_no_file: Option<&'static str>,
}

fn parse_vars(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.starts_with('#') {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_string(), v.trim().trim_matches('"').to_string()))
        })
        .collect()
}

fn settings() -> Settings {
    let conf = parse_vars(&fs::read_to_string(CONF).unwrap_or_default());
    let env = parse_vars(&fs::read_to_string("/scheme/sys/env").unwrap_or_default());
    let get = |name: &str| -> Option<String> {
        env.iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .or_else(|| std::env::var(name).ok())
            .or_else(|| conf.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone()))
    };
    let ram_root = env.iter().any(|(k, v)| k == "DISK_LIVE_ADDR" && !v.trim_start_matches('0').is_empty());
    let off = matches!(get("LOG_FILE").as_deref(), Some("off" | "0" | "no"));
    let why_no_file = if ram_root {
        Some("the root filesystem is in RAM (DISK_LIVE_ADDR)")
    } else if off {
        Some("LOG_FILE=off")
    } else {
        None
    };
    Settings {
        file: why_no_file.is_none(),
        server: get("LOG_SERVER").filter(|s| !s.is_empty()),
        hostname: get("LOG_HOSTNAME").filter(|s| !s.is_empty()),
        why_no_file,
    }
}

// ---- reading the kernel log ----

struct KernelLog {
    /// The end of the consumed part, as the last read saw it.
    tail: Vec<u8>,
    /// Where that end was in the last read.
    end: usize,
    tail_max: usize,
    first: bool,
}

impl KernelLog {
    fn read_snapshot() -> io::Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(KERNEL_LOG_SIZE);
        File::open(KERNEL_LOG)?.read_to_end(&mut buf)?;
        Ok(buf)
    }

    /// Complete new lines since the last call, and whether lines were lost
    /// (more than the log's size written in between).
    fn new_lines(&mut self, snap: &[u8]) -> (Vec<String>, bool) {
        let mut lost = false;
        let start = if self.first {
            self.first = false;
            // A full ring lost its oldest bytes: begin at a whole line.
            if snap.len() + 2 >= KERNEL_LOG_SIZE {
                snap.iter().position(|&b| b == b'\n').map_or(snap.len(), |i| i + 1)
            } else {
                0
            }
        } else {
            match find_tail(snap, &self.tail, self.end) {
                Some(end) => end,
                None => {
                    lost = true;
                    snap.iter().position(|&b| b == b'\n').map_or(snap.len(), |i| i + 1)
                }
            }
        };
        let Some(last_nl) = snap[start..].iter().rposition(|&b| b == b'\n') else {
            // Nothing new: the old end moves with the front of the ring.
            self.end = start;
            return (Vec::new(), lost);
        };
        let end = start + last_nl + 1;
        self.tail = snap[end.saturating_sub(self.tail_max)..end].to_vec();
        self.end = end;
        let lines = String::from_utf8_lossy(&snap[start..end])
            .split('\n')
            .filter(|l| !l.is_empty())
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect();
        (lines, lost)
    }
}

/// Where the last consumed part ends in a new snapshot. The ring only drops
/// bytes at its front, so the old end (at `old_end` in the last read) can
/// only have moved to the left: the search starts there and goes left, so a
/// run of equal lines is not mistaken for the old end.
fn find_tail(snap: &[u8], tail: &[u8], old_end: usize) -> Option<usize> {
    if tail.is_empty() {
        return Some(0);
    }
    let from = old_end.min(snap.len()).checked_sub(tail.len())?;
    (0..=from).rev().find(|&i| &snap[i..i + tail.len()] == tail).map(|i| i + tail.len())
}

// ---- file sink ----

fn path(n: u32) -> String {
    path_in(LOG_DIR, n)
}

fn path_in(dir: &str, n: u32) -> String {
    if n == 0 {
        format!("{dir}/{LOG_NAME}")
    } else {
        format!("{dir}/{LOG_NAME}.{n}")
    }
}

/// boot.log -> boot.log.1 -> boot.log.2 ...
fn shift() {
    let _ = fs::remove_file(path(MAX_FILES));
    for n in (0..MAX_FILES).rev() {
        let _ = fs::rename(path(n), path(n + 1));
    }
}

/// Deletes files beyond 48 h and beyond MAX_TOTAL, never boot.log and
/// boot.log.1. Returns how many it deleted.
fn prune() -> usize {
    prune_in(LOG_DIR, (now_ms() / 1000) as u64, MAX_TOTAL)
}

fn prune_in(dir: &str, now: u64, max_total: u64) -> usize {
    let path = |n| path_in(dir, n);
    let mut deleted = 0;
    let mut total = 0;
    for n in 0..=MAX_FILES {
        let Ok(meta) = fs::metadata(path(n)) else { continue };
        // A file last written before the clock was set (a boot that ended
        // before timesync) has a time near 1970: its age is unknown, only
        // the size limit deletes it.
        let age = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .filter(|&t| t >= CLOCK_VALID)
            .map(|t| now.saturating_sub(t));
        let old = now >= CLOCK_VALID && age.is_some_and(|a| a > KEEP_SECS);
        if n >= 2 && old && fs::remove_file(path(n)).is_ok() {
            deleted += 1;
            continue;
        }
        total += meta.len();
        if n >= 2 && total > max_total && fs::remove_file(path(n)).is_ok() {
            deleted += 1;
        }
    }
    deleted
}

struct FileSink {
    out: BufWriter<File>,
    len: u64,
    dirty: bool,
}

impl FileSink {
    fn open(continued: bool) -> io::Result<FileSink> {
        fs::create_dir_all(LOG_DIR)?;
        shift();
        let file = OpenOptions::new().create(true).write(true).truncate(true).open(path(0))?;
        let mut sink = FileSink { out: BufWriter::with_capacity(64 * 1024, file), len: 0, dirty: false };
        let head = if continued {
            "logsink: continued from boot.log.1 (that file reached its size limit)".to_string()
        } else {
            format!(
                "logsink: boot log, logsink started {:.3} s after boot. The lines up to here \
                 come from the kernel log buffer: their time is when logsink read them.",
                uptime_ms() as f64 / 1000.0
            )
        };
        sink.line(&head)?;
        Ok(sink)
    }

    fn line(&mut self, line: &str) -> io::Result<()> {
        let stamped = format!(
            "{} [{:>10.3}] {}\n",
            rfc3339(now_ms()),
            uptime_ms() as f64 / 1000.0,
            line
        );
        self.out.write_all(stamped.as_bytes())?;
        self.len += stamped.len() as u64;
        self.dirty = true;
        Ok(())
    }

    /// Written and synced once per poll, so a hang loses at most about a
    /// second; nothing is written while the log is quiet.
    fn flush(&mut self) -> io::Result<()> {
        if self.dirty {
            self.out.flush()?;
            self.out.get_ref().sync_data()?;
            self.dirty = false;
        }
        Ok(())
    }
}

// ---- syslog sink ----

/// A line in which netstack says that it dropped a packet.
fn about_dropped_packet(line: &str) -> bool {
    line.contains("@netstack::")
        && ["ropped packet", "ropped outbound packet", "No route found", "] Device "].iter().any(|t| line.contains(t))
}

struct Syslog {
    spec: String,
    /// LOG_HOSTNAME, with `{mac}` still in it.
    hostname: Option<String>,
    host: String,
    queue: VecDeque<String>,
    dropped: u64,
    socket: Option<(UdpSocket, SocketAddr)>,
    lookup: Option<Receiver<io::Result<SocketAddr>>>,
    last_lookup: Option<Instant>,
}

fn default_route() -> bool {
    fs::read_to_string(ROUTES).is_ok_and(|r| r.lines().any(|l| l.starts_with("default")))
}

/// host, host:port, [v6] or [v6]:port; port 514 when none is given.
fn with_port(spec: &str) -> String {
    match (spec.starts_with('['), spec.matches(':').count()) {
        (true, _) if spec.contains("]:") => spec.to_string(),
        (true, _) => format!("{spec}:514"),
        (false, 0) => format!("{spec}:514"),
        (false, 1) => spec.to_string(),
        (false, _) => format!("[{spec}]:514"),
    }
}

impl Syslog {
    fn new(spec: String, hostname: Option<String>) -> Syslog {
        let host = hostname_field(hostname.as_deref(), None);
        Syslog { spec, hostname, host, queue: VecDeque::new(), dropped: 0, socket: None, lookup: None, last_lookup: None }
    }

    fn push(&mut self, line: String) {
        if self.queue.len() >= MAX_QUEUE {
            self.queue.pop_front();
            self.dropped += 1;
        }
        self.queue.push_back(line);
    }

    fn message(&self, line: &str) -> Vec<u8> {
        // "name: text" as logd writes it: name becomes the APP-NAME.
        let (app, text) = match line.split_once(": ") {
            Some((a, t))
                if !a.is_empty()
                    && a.len() <= 48
                    && a.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.@/".contains(&b)) =>
            {
                (a, t)
            }
            _ => ("-", line),
        };
        let lower = text.to_ascii_lowercase();
        let severity = if lower.contains("panic") || lower.contains("error") || lower.contains("fail") {
            3
        } else if lower.contains("warn") {
            4
        } else {
            6
        };
        let now = now_ms();
        let time = if (now / 1000) as u64 >= CLOCK_VALID { rfc3339(now) } else { "-".into() };
        // Facility 1 (user-level).
        let mut msg = format!("<{}>1 {} {} {} - - - {}", 8 + severity, time, self.host, app, text).into_bytes();
        if msg.len() > MAX_DATAGRAM {
            msg.truncate(MAX_DATAGRAM);
        }
        msg
    }

    fn resolve(&mut self) {
        if let Some(rx) = &self.lookup {
            match rx.try_recv() {
                Ok(Ok(addr)) => {
                    self.lookup = None;
                    match UdpSocket::bind(if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }) {
                        Ok(sock) => {
                            let _ = sock.set_nonblocking(true);
                            // The network is up now, so eth0's address is known.
                            let mac = fs::read_to_string(MAC).ok();
                            self.host = hostname_field(self.hostname.as_deref(), mac.as_deref());
                            eprintln!("logsink: sending the log to the syslog server {addr} (LOG_SERVER) as {}", self.host);
                            self.socket = Some((sock, addr));
                        }
                        Err(e) => eprintln!("logsink: no UDP socket: {e}"),
                    }
                }
                Ok(Err(e)) => {
                    self.lookup = None;
                    eprintln!("logsink: LOG_SERVER {}: {e}", self.spec);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.lookup = None,
            }
            return;
        }
        if self.last_lookup.is_some_and(|t| t.elapsed() < LOOKUP_EVERY) || !default_route() {
            return;
        }
        self.last_lookup = Some(Instant::now());
        let spec = with_port(&self.spec);
        let (tx, rx) = mpsc::channel();
        // A name lookup can take long; never in the loop that reads the log.
        thread::spawn(move || {
            let r = spec
                .to_socket_addrs()
                .and_then(|mut a| a.next().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no address")));
            let _ = tx.send(r);
        });
        self.lookup = Some(rx);
    }

    fn send(&mut self) {
        if self.socket.is_none() {
            self.resolve();
        }
        let Some((sock, addr)) = &self.socket else { return };
        let (sock, addr) = (sock.try_clone(), *addr);
        let Ok(sock) = sock else { return };
        if self.dropped > 0 {
            let note = format!("logsink: {} lines dropped while the syslog server could not be reached", self.dropped);
            if sock.send_to(&self.message(&note), addr).is_ok() {
                self.dropped = 0;
            }
        }
        while let Some(line) = self.queue.front() {
            match sock.send_to(&self.message(line), addr) {
                Ok(_) => {
                    self.queue.pop_front();
                }
                // Full send buffer or no route right now: keep the line, try
                // again next poll.
                Err(_) => break,
            }
        }
    }
}

/// The RFC 5424 HOSTNAME: `template` (LOG_HOSTNAME) with `{mac}` replaced by
/// the last six hex digits of `mac`, else /etc/hostname; "-" if neither is
/// usable. At most 255 printable ASCII characters.
fn hostname_field(template: Option<&str>, mac: Option<&str>) -> String {
    let name = match template {
        Some(t) => {
            let hex: String = mac.unwrap_or_default().chars().filter(|c| c.is_ascii_hexdigit()).collect();
            let tail = if hex.len() >= 6 { hex[hex.len() - 6..].to_ascii_lowercase() } else { "nomac".into() };
            t.replace("{mac}", &tail)
        }
        None => fs::read_to_string("/etc/hostname").unwrap_or_default(),
    };
    let name = name.trim();
    if !name.is_empty() && name.len() <= 255 && name.bytes().all(|b| b.is_ascii_graphic()) {
        name.to_string()
    } else {
        "-".into()
    }
}

fn main() {
    let settings = settings();
    let mut file = None;
    if settings.file {
        match FileSink::open(false) {
            Ok(f) => {
                let n = prune();
                eprintln!(
                    "logsink: writing the system log to {}{}",
                    path(0),
                    if n > 0 { format!(" ({n} old files deleted)") } else { String::new() }
                );
                file = Some(f);
            }
            Err(e) => eprintln!("logsink: no log file {}: {e}", path(0)),
        }
    } else if let Some(why) = settings.why_no_file {
        eprintln!("logsink: no log file: {why}");
    }
    let mut syslog = settings.server.map(|server| Syslog::new(server, settings.hostname));
    if file.is_none() && syslog.is_none() {
        return;
    }

    let mut klog = KernelLog { tail: Vec::new(), end: 0, tail_max: TAIL, first: true };
    let mut last_prune = Instant::now();
    loop {
        match KernelLog::read_snapshot() {
            Ok(snap) => {
                let (lines, lost) = klog.new_lines(&snap);
                let mut all = Vec::with_capacity(lines.len() + 1);
                if lost {
                    all.push("logsink: lines lost (more than the kernel log's 1 MiB in one second)".to_string());
                }
                all.extend(lines);
                for line in all {
                    if let Some(f) = &mut file {
                        if let Err(e) = f.line(&line) {
                            eprintln!("logsink: writing {} failed, file sink off: {e}", path(0));
                            file = None;
                        }
                    }
                    if let Some(s) = syslog.as_mut().filter(|_| !about_dropped_packet(&line)) {
                        s.push(line);
                    }
                }
            }
            Err(e) => eprintln!("logsink: reading {KERNEL_LOG}: {e}"),
        }
        if let Some(f) = &mut file {
            let full = f.len >= MAX_FILE;
            let result = f.flush().and_then(|()| if full { FileSink::open(true).map(Some) } else { Ok(None) });
            match result {
                Ok(Some(new)) => {
                    file = Some(new);
                    prune();
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("logsink: writing {} failed, file sink off: {e}", path(0));
                    file = None;
                }
            }
        }
        if file.is_some() && last_prune.elapsed() >= PRUNE_EVERY {
            last_prune = Instant::now();
            prune();
        }
        if let Some(s) = &mut syslog {
            s.send();
        }
        thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostname_from_template() {
        assert_eq!(hostname_field(Some("rpi-netboot-{mac}"), Some("B8-27-EB-12-AB-CD\n")), "rpi-netboot-12abcd");
        assert_eq!(hostname_field(Some("rpi-{mac}"), None), "rpi-nomac");
        assert_eq!(hostname_field(Some("homenode"), None), "homenode");
        assert_eq!(hostname_field(Some("two words"), None), "-");
    }

    #[test]
    fn date() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339(1_796_000_000_123), "2026-11-30T00:53:20.123Z");
    }

    #[test]
    fn new_lines_growing_and_wrapped() {
        let mut k = KernelLog { tail: Vec::new(), end: 0, tail_max: 4, first: true };
        let (l, lost) = k.new_lines(b"a\nb\npart");
        assert_eq!(l, ["a", "b"]);
        assert!(!lost);
        let (l, _) = k.new_lines(b"a\nb\npartial\nc\n");
        assert_eq!(l, ["partial", "c"]);
        // The front dropped (ring full): the place is found again.
        let (l, lost) = k.new_lines(b"b\npartial\nc\nd\n");
        assert_eq!(l, ["d"]);
        assert!(!lost);
        let (l, lost) = k.new_lines(b"x\ny\n");
        assert_eq!(l, ["y"]);
        assert!(lost);
    }

    #[test]
    fn repeated_lines_are_not_skipped() {
        let mut k = KernelLog { tail: Vec::new(), end: 0, tail_max: 10, first: true };
        k.new_lines(b"same\nsame\n");
        let (l, _) = k.new_lines(b"same\nsame\nsame\nsame\n");
        assert_eq!(l, ["same", "same"]);
        // Ring full: one line dropped at the front, one added. (A full ring
        // of equal lines that stays equal reads as nothing new.)
        let (l, lost) = k.new_lines(b"same\nsame\nsame\nnew\n");
        assert_eq!(l, ["new"]);
        assert!(!lost);
    }

    #[test]
    fn dropped_packets_stay_local() {
        for line in [
            "[smolnetd@netstack::link::ethernet:615 WARN] Dropped packet on eth0 because waiting queue was full (9 more since the last warning)",
            "[smolnetd@netstack::link::ethernet:290 ERROR] Dropped outbound packet on eth0 (write to the driver: I/O error)",
            "[smolnetd@netstack::link::loopback:35 WARN] loopback dropped packet because buffer was full",
            "[smolnetd@netstack::router:53 WARN] No route found for destination: 192.0.2.1",
            "[smolnetd@netstack::router:171 WARN] Device eth1 not found",
        ] {
            assert!(about_dropped_packet(line), "{line}");
        }
        for line in [
            "[smolnetd@netstack::adapters:83 WARN] cannot use adapter network.eth1: no such device",
            "netstack-watch: main loop stuck in read from the network device for 5 s",
            "nc: Dropped packet",
        ] {
            assert!(!about_dropped_packet(line), "{line}");
        }
    }

    #[test]
    fn syslog_message() {
        let s = Syslog::new("x".into(), None);
        let m = String::from_utf8(s.message("dhcpd: error: no lease")).unwrap();
        assert!(m.starts_with("<11>1 "), "{m}");
        assert!(m.ends_with(" dhcpd - - - error: no lease"), "{m}");
        let m = String::from_utf8(s.message("plain kernel text")).unwrap();
        assert!(m.ends_with(" - - - - plain kernel text"), "{m}");
    }

    #[test]
    fn prune_by_age_and_size() {
        let dir = std::env::temp_dir().join(format!("logsink-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let d = dir.to_str().unwrap();
        let now = CLOCK_VALID + 10 * 86_400;
        // boot.log .. boot.log.4, 100 bytes each; .1 and .3 three days old.
        for n in 0..5 {
            fs::write(path_in(d, n), [b'x'; 100]).unwrap();
            let age = if n == 1 || n == 3 { 3 * 86_400 } else { 3600 };
            let t = libc::timeval { tv_sec: (now - age) as libc::time_t, tv_usec: 0 };
            let c = std::ffi::CString::new(path_in(d, n)).unwrap();
            assert_eq!(unsafe { libc::utimes(c.as_ptr(), [t, t].as_ptr()) }, 0);
        }
        // Old .3 goes, old .1 stays; 350 bytes in all allowed: .4 goes too.
        assert_eq!(prune_in(d, now, 350), 2);
        let left: Vec<bool> = (0..5).map(|n| fs::metadata(path_in(d, n)).is_ok()).collect();
        assert_eq!(left, [true, true, true, false, false]);
        // A clock not set yet deletes nothing by age.
        assert_eq!(prune_in(d, 1000, u64::MAX), 0);
        // Nor does a file written before the clock was set.
        let t = libc::timeval { tv_sec: 3600, tv_usec: 0 };
        let c = std::ffi::CString::new(path_in(d, 2)).unwrap();
        assert_eq!(unsafe { libc::utimes(c.as_ptr(), [t, t].as_ptr()) }, 0);
        assert_eq!(prune_in(d, now, u64::MAX), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ports() {
        assert_eq!(with_port("logs"), "logs:514");
        assert_eq!(with_port("logs:1514"), "logs:1514");
        assert_eq!(with_port("fd00::1"), "[fd00::1]:514");
        assert_eq!(with_port("[fd00::1]:9"), "[fd00::1]:9");
    }

    #[test]
    fn vars() {
        let v = parse_vars("# c\nLOG_SERVER=\"h:1\"\nX = y\n");
        assert_eq!(v, [("LOG_SERVER".to_string(), "h:1".to_string()), ("X".into(), "y".into())]);
    }
}
