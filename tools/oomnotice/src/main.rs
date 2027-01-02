//! oomnotice: tells the person at the desktop which program the kernel
//! ended because memory ran out (redox-rpi #791).
//!
//! procmgr writes one line `<seq> <pid> <uid> <name>` per kill to
//! /scheme/proc/oom (base patch 0136) and sends a read event to handles
//! that subscribed. A read returns the lines this handle has not read yet,
//! or 0 when there is nothing new; it never waits. oomnotice waits with
//! poll() and shows a small window for each kill.
//!
//! oomnotice           window and a line on stdout per kill
//! oomnotice --text    the line only, no window

use std::env;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::process;
use std::thread;
use std::time::{Duration, Instant};

use orbclient::{Color, EventOption, Renderer, Window, WindowFlag};

const OOM_PATH: &str = "/scheme/proc/oom";
/// How long a notice stays when nobody closes it.
const SHOW_FOR: Duration = Duration::from_secs(20);
/// Programs listed in one window; older ones drop out.
const MAX_ROWS: usize = 5;

const BG: Color = Color { data: 0xff30_2020 };
const FG: Color = Color { data: 0xfff0_f0f0 };
const HEAD: Color = Color { data: 0xffff_c060 };
const DIM: Color = Color { data: 0xffb0_a0a0 };

/// One kill as procmgr reports it.
#[derive(Debug, PartialEq)]
struct Kill {
    pid: u64,
    name: String,
}

/// Parses `<seq> <pid> <uid> <name>`; the name may hold spaces.
fn parse_line(line: &str) -> Option<Kill> {
    let mut parts = line.trim_end().splitn(4, ' ');
    let _seq: u64 = parts.next()?.parse().ok()?;
    let pid = parts.next()?.parse().ok()?;
    let _uid: u32 = parts.next()?.parse().ok()?;
    let name = parts.next()?.trim();
    if name.is_empty() {
        return None;
    }
    Some(Kill { pid, name: name.to_string() })
}

/// What the person reads: the file name, not the whole path.
fn short_name(name: &str) -> &str {
    name.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(name)
}

/// Reads every line not read yet. Lines come whole; `partial` keeps a rest
/// in case a read ever ends inside a line.
fn read_kills(file: &mut File, partial: &mut String) -> io::Result<Vec<Kill>> {
    let mut kills = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        partial.push_str(&String::from_utf8_lossy(&buf[..n]));
        while let Some(end) = partial.find('\n') {
            let line: String = partial.drain(..=end).collect();
            match parse_line(&line) {
                Some(kill) => kills.push(kill),
                None => eprintln!("oomnotice: line not understood: {:?}", line.trim_end()),
            }
        }
    }
    Ok(kills)
}

/// Waits until the handle has something to read or `timeout_ms` passed
/// (-1: no limit). An error of poll() is reported once and then treated as
/// "maybe readable" after a pause, so the read decides.
fn wait_readable(file: &File, timeout_ms: i32, warned: &mut bool) {
    let mut pfd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let ret = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    if ret < 0 {
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            if !*warned {
                eprintln!("oomnotice: poll on {OOM_PATH}: {err}; reading every 2 s instead");
                *warned = true;
            }
            let pause = if timeout_ms < 0 { 2000 } else { timeout_ms.min(2000) };
            thread::sleep(Duration::from_millis(pause as u64));
        }
    }
}

/// The programs in the open window, with how often each was ended.
#[derive(Default)]
struct Rows(Vec<(String, u32)>);

impl Rows {
    fn add(&mut self, name: &str) {
        if let Some(row) = self.0.iter_mut().find(|(n, _)| n == name) {
            row.1 += 1;
        } else {
            self.0.push((name.to_string(), 1));
            if self.0.len() > MAX_ROWS {
                self.0.remove(0);
            }
        }
    }

    fn lines(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|(name, count)| {
                if *count > 1 {
                    format!("{name} ({count}x) was closed.")
                } else {
                    format!("{name} was closed.")
                }
            })
            .collect()
    }
}

struct Notice {
    window: Window,
    rows: Rows,
    since: Instant,
}

const TITLE: &str = "Not enough memory";
const HINT: &str = "Close other programs and try again.";
const CLOSE: &str = "Click or press a key to close.";

fn text(window: &mut Window, x: i32, y: i32, s: &str, color: Color) {
    for (i, c) in s.chars().enumerate() {
        window.char(x + 8 * i as i32, y, c, color);
    }
}

impl Notice {
    fn size(rows: &Rows) -> (u32, u32) {
        let longest = rows
            .lines()
            .iter()
            .map(|l| l.chars().count())
            .chain([TITLE.len(), HINT.len(), CLOSE.len()])
            .max()
            .unwrap_or(0);
        let w = (longest as u32 * 8 + 32).max(320);
        let h = 16 + 24 + rows.0.len() as u32 * 18 + 8 + 2 * 18 + 12;
        (w, h)
    }

    fn open(rows: Rows) -> Option<Notice> {
        let (w, h) = Notice::size(&rows);
        let (sw, _) = orbclient::get_display_size().unwrap_or((640, 480));
        let x = (sw.saturating_sub(w) / 2) as i32;
        let window = Window::new_flags(x, 40, w, h, TITLE, &[WindowFlag::Async])?;
        let mut notice = Notice { window, rows, since: Instant::now() };
        notice.draw();
        Some(notice)
    }

    fn add(&mut self, name: &str) {
        self.rows.add(name);
        let (w, h) = Notice::size(&self.rows);
        if (w, h) != (self.window.width(), self.window.height()) {
            self.window.set_size(w, h);
        }
        self.since = Instant::now();
        self.draw();
    }

    fn draw(&mut self) {
        let lines = self.rows.lines();
        let w = &mut self.window;
        w.set(BG);
        text(w, 16, 12, TITLE, HEAD);
        let mut y = 40;
        for line in &lines {
            text(w, 16, y, line, FG);
            y += 18;
        }
        y += 8;
        text(w, 16, y, HINT, DIM);
        text(w, 16, y + 18, CLOSE, DIM);
        w.sync();
    }

    /// True when the person closed it or its time is up.
    fn done(&mut self) -> bool {
        for event in self.window.events() {
            match event.to_option() {
                EventOption::Key(k) if k.pressed => return true,
                EventOption::Button(b) if b.left || b.right => return true,
                EventOption::Quit(_) => return true,
                _ => {}
            }
        }
        self.since.elapsed() >= SHOW_FOR
    }
}

fn main() {
    let text_only = match env::args().nth(1).as_deref() {
        None => false,
        Some("--text") => true,
        Some(arg) => {
            eprintln!("usage: oomnotice [--text]   (unknown argument {arg})");
            process::exit(2);
        }
    };
    let mut file = File::open(OOM_PATH).unwrap_or_else(|err| {
        eprintln!("oomnotice: {OOM_PATH}: {err}");
        process::exit(1);
    });
    // Kills from before the start are old news: read them away.
    let mut partial = String::new();
    if let Err(err) = read_kills(&mut file, &mut partial) {
        eprintln!("oomnotice: read {OOM_PATH}: {err}");
        process::exit(1);
    }
    println!("oomnotice: waiting on {OOM_PATH}");
    let _ = io::stdout().flush();

    let mut notice: Option<Notice> = None;
    let mut warned = false;
    let mut no_window_said = false;
    loop {
        // With a window open, look at its events every 50 ms.
        wait_readable(&file, if notice.is_some() { 50 } else { -1 }, &mut warned);
        let kills = match read_kills(&mut file, &mut partial) {
            Ok(kills) => kills,
            Err(err) => {
                eprintln!("oomnotice: read {OOM_PATH}: {err}");
                thread::sleep(Duration::from_secs(2));
                Vec::new()
            }
        };
        for kill in &kills {
            let name = short_name(&kill.name);
            println!("oomnotice: {name} was closed: not enough memory (PID {})", kill.pid);
            let _ = io::stdout().flush();
            if text_only {
                continue;
            }
            match notice.as_mut() {
                Some(open) => open.add(name),
                None => {
                    let mut rows = Rows::default();
                    rows.add(name);
                    notice = Notice::open(rows);
                    if notice.is_none() && !no_window_said {
                        eprintln!("oomnotice: no window (is Orbital running?); printing only");
                        no_window_said = true;
                    }
                }
            }
        }
        if notice.as_mut().is_some_and(|n| n.done()) {
            notice = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lines() {
        assert_eq!(parse_line("3 44 0 /usr/bin/oomtest\n"), Some(Kill { pid: 44, name: "/usr/bin/oomtest".into() }));
        assert_eq!(parse_line("1 7 1000 /usr/bin/my app\n").unwrap().name, "/usr/bin/my app");
        assert_eq!(parse_line("x 7 0 a"), None);
        assert_eq!(parse_line("1 7 0 "), None);
        assert_eq!(parse_line("1 7"), None);
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name("/usr/bin/cosmic-files"), "cosmic-files");
        assert_eq!(short_name("oomtest"), "oomtest");
        assert_eq!(short_name("/usr/bin/"), "/usr/bin/");
    }

    #[test]
    fn rows_count_and_drop() {
        let mut rows = Rows::default();
        for name in ["a", "b", "a", "c", "d", "e", "f"] {
            rows.add(name);
        }
        assert_eq!(rows.0.len(), MAX_ROWS);
        assert_eq!(rows.lines()[0], "b was closed.");
        rows.add("e");
        assert!(rows.lines().contains(&"e (2x) was closed.".to_string()));
    }
}
