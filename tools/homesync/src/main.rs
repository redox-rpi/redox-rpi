//! homesync: back up the home directory to a home server with rsync over
//! SSH (redox-rpi #712, stage 1 of docs/home-server-storage.md).
//!
//! ```text
//! homesync setup '<user>@<host>[:<port>]:<dir>'   key, test login, remember the server
//! homesync push                                copy changes from here to the server
//! homesync pull [<path>]                       restore into ~/restore-<date>/
//! homesync status                              server, last push, what would change
//! homesync daily [on [HH:MM] [<user>] | off | apply]   optional daily push (#1038)
//! ```
//!
//! Push is a backup: the home directory goes to `<dir>/current/`, and files
//! deleted or changed here are kept on the server in `<dir>/deleted/<date>/`.
//! Pull never writes over local files. No two-way sync, so no conflicts.
//!
//! The daily push is off by default. `/etc/homesync.toml` switches it
//! (`daily`, `time` in local time, `user`); `homesync daily on|off|apply`
//! (as root) writes or removes the timerd timer `/etc/timer.d/homesync.toml`,
//! which runs `homesync daily run`: a push as that user. Its lines go to the
//! log through timerd, like the other daemons' lines.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{self, Command, ExitStatus, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where the server is, from `setup`.
#[derive(Debug, PartialEq)]
struct Server {
    user: String,
    host: String,
    port: u16,
    dir: String,
}

impl Server {
    /// `<user>@<host>[:<port>]:<dir>`.
    fn parse(spec: &str) -> Result<Server, String> {
        let bad = || format!("{spec:?}: expected <user>@<host>[:<port>]:<dir>");
        let (user, rest) = spec.split_once('@').ok_or_else(bad)?;
        let (host, rest) = rest.split_once(':').ok_or_else(bad)?;
        let (port, dir) = match rest.split_once(':') {
            Some((p, d)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
                (p.parse().map_err(|_| bad())?, d)
            }
            _ => (22, rest),
        };
        if user.is_empty() || host.is_empty() || dir.is_empty() {
            return Err(bad());
        }
        let dir = dir.trim_end_matches('/');
        let dir = if dir.is_empty() { "/" } else { dir };
        Ok(Server { user: user.into(), host: host.into(), port, dir: dir.into() })
    }

    fn spec(&self) -> String {
        format!("{}@{}:{}:{}", self.user, self.host, self.port, self.dir)
    }

    fn login(&self) -> String {
        format!("{}@{}", self.user, self.host)
    }

    /// `<user>@<host>:<dir>/<sub>` for rsync.
    fn remote(&self, sub: &str) -> String {
        format!("{}:{}/{}", self.login(), self.dir, sub)
    }

    /// ssh options: no questions in a batch run, the host key pinned on
    /// first use, a short timeout when the server is away.
    fn ssh_opts(&self) -> Vec<String> {
        vec![
            "-p".into(),
            self.port.to_string(),
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "StrictHostKeyChecking=accept-new".into(),
            "-o".into(),
            "ConnectTimeout=10".into(),
        ]
    }

    /// The `-e` value for rsync.
    fn rsh(&self) -> String {
        format!("ssh {}", self.ssh_opts().join(" "))
    }

    fn ssh(&self, command: &str) -> Command {
        let mut cmd = Command::new("ssh");
        cmd.args(self.ssh_opts()).arg(self.login()).arg(command);
        cmd
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

fn config_dir() -> PathBuf {
    home().join(".config/homesync")
}

/// The last push's result; under `.cache`, so a push does not back it up.
fn last_file() -> PathBuf {
    home().join(".cache/homesync/last")
}

fn load_server() -> Result<Server, String> {
    let path = config_dir().join("server");
    let text = fs::read_to_string(&path)
        .map_err(|_| "no server yet: run homesync setup '<user>@<host>[:<port>]:<dir>'".to_string())?;
    Server::parse(text.trim())
}

/// The default exclude list, written by `setup` if there is none.
const EXCLUDE: &str = "# Not backed up by homesync push (rsync filter patterns).\n.cache/\n/restore-*/\n";

/// The exclude list; the default one is written if there is none, so a
/// missing file never stops a push.
fn exclude_file() -> PathBuf {
    let path = config_dir().join("exclude");
    if !path.exists() {
        let _ = fs::create_dir_all(config_dir());
        let _ = fs::write(&path, EXCLUDE);
    }
    path
}

/// Local time is not known on Redox without a time zone; dates are UTC.
fn stamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil(days as i64);
    format!("{y:04}-{m:02}-{d:02}-{:02}{:02}{:02}", rem / 3600, rem / 60 % 60, rem % 60)
}

/// Days since 1970-01-01 to year, month, day (H. Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn run(cmd: &mut Command) -> Result<(ExitStatus, String), String> {
    let out = cmd
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot run {:?}: {e}", cmd.get_program()))?;
    Ok((out.status, String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// ssh exits with 255 when the connection fails.
fn unreachable(status: ExitStatus) -> bool {
    status.code() == Some(255)
}

/// rsync gives 255 when its ssh cannot connect, but sometimes 12 (protocol
/// stream error) if it notices the closed pipe before ssh's exit status: then
/// a plain ssh login decides.
fn server_away(server: &Server, status: ExitStatus) -> bool {
    match status.code() {
        Some(255) => true,
        Some(12) => server
            .ssh("true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_or(false, unreachable),
        _ => false,
    }
}

/// A number from rsync's `--stats` output, e.g. "Number of regular files
/// transferred: 3".
fn stat(out: &str, label: &str) -> u64 {
    out.lines()
        .find_map(|l| l.trim().strip_prefix(label))
        .and_then(|v| v.trim_start_matches(':').trim().split_whitespace().next().map(|n| n.replace(',', "")))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn setup(spec: &str) -> Result<(), String> {
    let server = Server::parse(spec)?;
    let ssh_dir = home().join(".ssh");
    let key = ssh_dir.join("id_ed25519");
    if !key.exists() {
        fs::create_dir_all(&ssh_dir).map_err(|e| format!("{}: {e}", ssh_dir.display()))?;
        let status = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .status()
            .map_err(|e| format!("cannot run ssh-keygen: {e}"))?;
        if !status.success() {
            return Err("ssh-keygen failed".into());
        }
    }
    let dir = config_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    fs::write(dir.join("server"), server.spec() + "\n").map_err(|e| e.to_string())?;
    exclude_file();
    let public = fs::read_to_string(key.with_extension("pub")).unwrap_or_default();
    println!("homesync: this Pi's key (add it to ~/.ssh/authorized_keys of {} on the server):", server.user);
    println!("{}", public.trim());
    let dirs = format!("mkdir -p '{0}/current' '{0}/deleted'", server.dir.replace('\'', ""));
    let (status, _) = run(server.ssh(&dirs).stdin(Stdio::null()))?;
    if status.success() {
        println!("homesync: login to {} works, backups go to {}/current", server.login(), server.dir);
        Ok(())
    } else if unreachable(status) {
        Err(format!("cannot log in to {} port {} yet: add the key above, then run setup again", server.login(), server.port))
    } else {
        Err(format!("could not create {} on the server", server.dir))
    }
}

fn push() -> Result<(), String> {
    let server = load_server()?;
    let when = stamp();
    let mut cmd = Command::new("rsync");
    cmd.args(["-a", "--delete", "--stats", "--backup"])
        .arg(format!("--backup-dir=../deleted/{when}"))
        .arg(format!("--exclude-from={}", exclude_file().display()))
        .arg("-e")
        .arg(server.rsh())
        .arg(format!("{}/", home().display()))
        .arg(server.remote("current/"));
    let (status, out) = run(&mut cmd)?;
    let result = if status.success() {
        let files = stat(&out, "Number of regular files transferred");
        let bytes = stat(&out, "Total transferred file size");
        format!("pushed {files} files ({bytes} bytes) to {}", server.remote("current"))
    } else if server_away(&server, status) {
        format!("server {} port {} not reachable, nothing changed", server.host, server.port)
    } else {
        format!("rsync failed ({status})")
    };
    let line = format!("{when} {} {result}\n", if status.success() { "ok" } else { "failed" });
    let _ = fs::create_dir_all(home().join(".cache/homesync"));
    let _ = fs::write(last_file(), &line);
    if status.success() {
        println!("homesync: {result}");
        Ok(())
    } else {
        Err(result)
    }
}

fn pull(path: Option<&str>) -> Result<(), String> {
    let server = load_server()?;
    let sub = path.unwrap_or("").trim_start_matches('/');
    let target = home().join(format!("restore-{}", stamp()));
    fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    let mut cmd = Command::new("rsync");
    cmd.args(["-a", "--stats", "-e"])
        .arg(server.rsh())
        .arg(server.remote(&format!("current/{sub}")))
        .arg(format!("{}/", target.display()));
    let (status, out) = run(&mut cmd)?;
    if status.success() {
        println!(
            "homesync: restored {} files into {}",
            stat(&out, "Number of regular files transferred"),
            target.display()
        );
        Ok(())
    } else if server_away(&server, status) {
        let _ = fs::remove_dir(&target);
        Err(format!("server {} port {} not reachable", server.host, server.port))
    } else {
        Err(format!("rsync failed ({status})"))
    }
}

fn status() -> Result<(), String> {
    let server = load_server()?;
    println!("server: {}", server.remote("current"));
    match fs::read_to_string(last_file()) {
        Ok(last) => print!("last push: {last}"),
        Err(_) => println!("last push: never"),
    }
    let mut cmd = Command::new("rsync");
    cmd.args(["-a", "-n", "--delete", "--itemize-changes"])
        .arg(format!("--exclude-from={}", exclude_file().display()))
        .arg("-e")
        .arg(server.rsh())
        .arg(format!("{}/", home().display()))
        .arg(server.remote("current/"));
    let (st, out) = run(&mut cmd)?;
    if st.success() {
        let changes = out.lines().filter(|l| !l.starts_with(".d")).count();
        println!("reachable: yes\nwould change: {changes}");
        Ok(())
    } else if server_away(&server, st) {
        println!("reachable: no");
        Err("server not reachable".into())
    } else {
        Err(format!("rsync failed ({st})"))
    }
}

/// The daily push's switch (#1038), the same pattern as Wi-Fi in
/// /etc/net/config.toml.
const DAILY_CONF: &str = "/etc/homesync.toml";
/// The timerd timer that `homesync daily apply` writes from DAILY_CONF.
const DAILY_TIMER: &str = "/etc/timer.d/homesync.toml";
/// DAILY_CONF as the experiment installs it; also used when it is missing.
const DAILY_DEFAULT: &str = "# homesync daily push (#1038). Off by default.\n\
# daily = \"on\": push the home directory of `user` once a day at `time`\n\
# (local time, HH:MM). After an edit by hand run homesync daily apply as\n\
# root; homesync daily on/off edits and applies at once.\n\
daily = \"off\"\ntime = \"03:30\"\nuser = \"user\"\n";

#[derive(Debug, PartialEq)]
struct Daily {
    on: bool,
    hour: u32,
    minute: u32,
    user: String,
}

/// The value of `key = "value"` in a small TOML file (no tables needed).
fn conf_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        if k.trim() != key || k.trim_start().starts_with('#') {
            return None;
        }
        let v = v.trim();
        let v = v.strip_prefix('"').and_then(|v| v.split_once('"')).map_or(v, |(inner, _)| inner);
        Some(v)
    })
}

/// `text` with `key = "value"` set: the first such line replaced, else added.
fn conf_set(text: &str, key: &str, value: &str) -> String {
    let mut done = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|line| {
            let is_key = !line.trim_start().starts_with('#')
                && line.split_once('=').is_some_and(|(k, _)| k.trim() == key);
            if is_key && !done {
                done = true;
                format!("{key} = \"{value}\"")
            } else {
                line.to_string()
            }
        })
        .collect();
    if !done {
        out.push(format!("{key} = \"{value}\""));
    }
    out.join("\n") + "\n"
}

fn parse_time(text: &str) -> Result<(u32, u32), String> {
    let bad = || format!("time {text:?}: HH:MM, for example 03:30");
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    if h.len() != 2 || m.len() != 2 {
        return Err(bad());
    }
    let (h, m): (u32, u32) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
    if h < 24 && m < 60 {
        Ok((h, m))
    } else {
        Err(bad())
    }
}

impl Daily {
    fn parse(text: &str) -> Result<Daily, String> {
        let on = match conf_value(text, "daily").unwrap_or("off") {
            "on" => true,
            "off" => false,
            other => return Err(format!("{DAILY_CONF}: daily = {other:?}, \"on\" or \"off\"")),
        };
        let (hour, minute) = parse_time(conf_value(text, "time").unwrap_or("03:30"))
            .map_err(|e| format!("{DAILY_CONF}: {e}"))?;
        let user = conf_value(text, "user").unwrap_or("user").to_string();
        if user.is_empty() || user.contains(char::is_whitespace) {
            return Err(format!("{DAILY_CONF}: user {user:?}"));
        }
        Ok(Daily { on, hour, minute, user })
    }

    /// The timerd timer file for this setting.
    fn timer(&self) -> String {
        format!(
            "# Written by homesync daily apply from {DAILY_CONF} (#1038): edit that\n\
             # file and run homesync daily apply, not this one.\n\
             [timer]\n\
             description = \"homesync: daily push of {user}'s home\"\n\
             schedule = \"{m} {h} * * *\"\n\
             persistent = true\n\n\
             [service]\n\
             cmd = \"homesync\"\n\
             args = [\"daily\", \"run\"]\n",
            user = self.user,
            m = self.minute,
            h = self.hour
        )
    }
}

/// A user from /etc/passwd (Redox: `name;uid;gid;gecos;home;shell`).
#[derive(Debug, PartialEq)]
struct Account {
    uid: u32,
    gid: u32,
    home: String,
}

fn find_account(passwd: &str, name: &str) -> Option<Account> {
    passwd.lines().find_map(|line| {
        let sep = if line.contains(';') { ';' } else { ':' };
        let f: Vec<&str> = line.split(sep).collect();
        // Redox has no password field; the Unix format has one after the name.
        let (uid, gid, home) = if sep == ';' { (f.get(1)?, f.get(2)?, f.get(4)?) } else { (f.get(2)?, f.get(3)?, f.get(5)?) };
        (f.first() == Some(&name)).then(|| Some(Account { uid: uid.parse().ok()?, gid: gid.parse().ok()?, home: home.to_string() }))?
    })
}

fn account(name: &str) -> Result<Account, String> {
    let passwd = fs::read_to_string("/etc/passwd").map_err(|e| format!("/etc/passwd: {e}"))?;
    find_account(&passwd, name).ok_or_else(|| format!("no user {name:?} in /etc/passwd"))
}

fn daily_text() -> String {
    fs::read_to_string(DAILY_CONF).unwrap_or_else(|_| DAILY_DEFAULT.to_string())
}

fn daily_apply(d: &Daily) -> Result<(), String> {
    if d.on {
        let acc = account(&d.user)?;
        if !PathBuf::from(&acc.home).join(".config/homesync/server").exists() {
            println!("homesync: note: {} has no server yet (homesync setup as {})", d.user, d.user);
        }
        fs::create_dir_all("/etc/timer.d").map_err(|e| format!("/etc/timer.d: {e}"))?;
        fs::write(DAILY_TIMER, d.timer()).map_err(|e| format!("{DAILY_TIMER}: {e}"))?;
        println!("homesync: daily push of {}'s home at {:02}:{:02} (timer {DAILY_TIMER})", d.user, d.hour, d.minute);
    } else {
        match fs::remove_file(DAILY_TIMER) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{DAILY_TIMER}: {e}")),
        }
        println!("homesync: daily push off");
    }
    Ok(())
}

fn daily_write(text: &str) -> Result<Daily, String> {
    let d = Daily::parse(text)?;
    fs::write(DAILY_CONF, text).map_err(|e| format!("{DAILY_CONF}: {e} (as root?)"))?;
    Ok(d)
}

/// The push of `homesync daily run`, as the configured user.
fn daily_run() -> Result<(), String> {
    let d = Daily::parse(&daily_text())?;
    if !d.on {
        println!("homesync: daily push is off in {DAILY_CONF}");
        return Ok(());
    }
    let acc = account(&d.user)?;
    let exe = std::env::current_exe().unwrap_or_else(|_| "homesync".into());
    let mut cmd = Command::new(exe);
    cmd.arg("push").env("HOME", &acc.home).env("USER", &d.user).env("LOGNAME", &d.user);
    if acc.uid != 0 {
        use std::os::unix::process::CommandExt;
        cmd.uid(acc.uid).gid(acc.gid);
    }
    let status = cmd.status().map_err(|e| format!("homesync push as {}: {e}", d.user))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("daily push of {}'s home failed ({status})", d.user))
    }
}

fn daily(args: &[&str]) -> Result<(), String> {
    match args {
        [] => {
            let d = Daily::parse(&daily_text())?;
            let state = if d.on { "on" } else { "off" };
            println!("daily: {state}, {:02}:{:02} local time, user {} ({DAILY_CONF})", d.hour, d.minute, d.user);
            let timer = if PathBuf::from(DAILY_TIMER).exists() { "present" } else { "none" };
            println!("timer: {timer} ({DAILY_TIMER})");
            Ok(())
        }
        ["apply"] => daily_apply(&Daily::parse(&daily_text())?),
        ["off"] => daily_apply(&daily_write(&conf_set(&daily_text(), "daily", "off"))?),
        ["on", rest @ ..] if rest.len() <= 2 => {
            let mut text = conf_set(&daily_text(), "daily", "on");
            if let Some(time) = rest.first() {
                parse_time(time)?;
                text = conf_set(&text, "time", time);
            }
            if let Some(user) = rest.get(1) {
                account(user)?;
                text = conf_set(&text, "user", user);
            }
            daily_apply(&daily_write(&text)?)
        }
        ["run"] => daily_run(),
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: homesync setup '<user>@<host>[:<port>]:<dir>' | push | pull [<path>] | status\n\
         \x20      homesync daily [on [HH:MM] [<user>] | off | apply]"
    );
    process::exit(2)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["setup", spec] => setup(spec),
        ["push"] => push(),
        ["pull"] => pull(None),
        ["pull", path] => pull(Some(path)),
        ["status"] => status(),
        ["daily", rest @ ..] => daily(rest),
        _ => usage(),
    };
    let _ = io::stdout().flush();
    if let Err(err) = result {
        eprintln!("homesync: {err}");
        process::exit(1);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn parse_server() {
        let s = Server::parse("pi@nas:2222:/backup/pi/").unwrap();
        assert_eq!(s, Server { user: "pi".into(), host: "nas".into(), port: 2222, dir: "/backup/pi".into() });
        assert_eq!(s.spec(), "pi@nas:2222:/backup/pi");
        assert_eq!(Server::parse(&s.spec()).unwrap(), s);
        let d = Server::parse("pi@nas:backup").unwrap();
        assert_eq!((d.port, d.dir.as_str()), (22, "backup"));
        assert_eq!(d.remote("current/"), "pi@nas:backup/current/");
        for bad in ["nas:/x", "pi@nas", "@nas:/x", "pi@:/x", "pi@nas:"] {
            assert!(Server::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn daily_settings() {
        let d = Daily::parse(DAILY_DEFAULT).unwrap();
        assert_eq!(d, Daily { on: false, hour: 3, minute: 30, user: "user".into() });
        let on = conf_set(&conf_set(DAILY_DEFAULT, "daily", "on"), "time", "21:05");
        let d = Daily::parse(&on).unwrap();
        assert_eq!((d.on, d.hour, d.minute), (true, 21, 5));
        assert!(on.contains("# daily = \"on\": push"), "comments stay");
        assert_eq!(on.matches("daily = ").count(), 2, "one setting line and the comment");
        assert_eq!(conf_set("", "user", "root"), "user = \"root\"\n");
        assert_eq!(conf_value("time = \"07:00\"  # morning\n", "time"), Some("07:00"));
        assert!(Daily::parse("daily = \"yes\"\n").is_err());
        for bad in ["3:30", "24:00", "12:60", "1230", "ab:cd"] {
            assert!(parse_time(bad).is_err(), "{bad}");
        }
        let t = d.timer();
        assert!(t.contains("schedule = \"5 21 * * *\""), "{t}");
        assert!(t.contains("args = [\"daily\", \"run\"]"), "{t}");
        assert!(t.contains("persistent = true"), "{t}");
    }

    #[test]
    fn passwd_accounts() {
        let redox = "root;0;0;root;/home/root;/usr/bin/ion\nuser;1000;1000;user;/home/user;/usr/bin/ion\n";
        assert_eq!(find_account(redox, "user"), Some(Account { uid: 1000, gid: 1000, home: "/home/user".into() }));
        assert_eq!(find_account(redox, "root").map(|a| a.uid), Some(0));
        assert_eq!(find_account(redox, "nobody"), None);
        let unix = "pi:x:1001:1002:Pi:/home/pi:/bin/sh\n";
        assert_eq!(find_account(unix, "pi"), Some(Account { uid: 1001, gid: 1002, home: "/home/pi".into() }));
    }

    #[test]
    fn dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_597), (2026, 5, 24));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn rsync_stats() {
        let out = "Number of files: 104 (reg: 100, dir: 4)\nNumber of regular files transferred: 1\nTotal transferred file size: 524,288 bytes\n";
        assert_eq!(stat(out, "Number of regular files transferred"), 1);
        assert_eq!(stat(out, "Total transferred file size"), 524_288);
        assert_eq!(stat(out, "Missing"), 0);
    }
}
