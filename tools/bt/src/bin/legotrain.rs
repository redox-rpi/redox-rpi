//! legotrain: drives a LEGO Powered Up train through btd (redox-rpi #1331).
//!
//! ```text
//! legotrain scan [seconds]       the train hubs nearby (default 5 s)
//! legotrain                      connect the hub, then type: a speed from
//!                                -100 to 100, s (stop), b (battery), q (quit)
//! legotrain run <speed> <seconds>  drive this long, then brake
//! legotrain battery              the hub's battery in per cent
//! ```
//!
//! Press the hub's button first, so that its light flashes. The train brakes
//! and the hub is let go when legotrain ends, also with Ctrl-C: btd does
//! that when the program closes its `control`.

use std::fs::File;
use std::io::{self, BufRead, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::process;
use std::sync::mpsc::{self, TryRecvError};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

const CONTROL: &str = "/scheme/bt/control";
/// How long btd may take to clean up after the last one.
const CLEAN_UP: Duration = Duration::from_secs(5);
/// Starting the chip (the firmware is loaded at 115200 baud), the scan,
/// connecting and asking the hub: btd's own limits are lower.
const CONNECT: Duration = Duration::from_secs(120);
/// An answer of the hub, or the chip's start and a scan.
const ANSWER: Duration = Duration::from_secs(60);
const HELP: &str = "Type a speed from -100 to 100 and Enter, s to stop, b for the battery, q to quit (the train brakes).";

fn error(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

struct Btd {
    control: File,
    text: Vec<u8>,
}

impl Btd {
    fn open() -> io::Result<Btd> {
        let started = Instant::now();
        loop {
            match File::options().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(CONTROL) {
                Ok(control) => return Ok(Btd { control, text: Vec::new() }),
                Err(err) if err.raw_os_error() == Some(libc::EBUSY) && started.elapsed() < CLEAN_UP => sleep(Duration::from_millis(100)),
                Err(err) if err.raw_os_error() == Some(libc::EBUSY) => return Err(error("btd is busy: another bt or legotrain is using it")),
                Err(err) if err.kind() == ErrorKind::PermissionDenied => return Err(error("only root and the group bluetooth may use Bluetooth")),
                Err(err) if err.kind() == ErrorKind::NotFound => return Err(error("btd is not running")),
                Err(err) => return Err(err),
            }
        }
    }

    fn send(&mut self, request: &str) -> io::Result<()> {
        self.control.write_all(format!("{request}\n").as_bytes())
    }

    /// The next line of btd's answer, `None` after `wait`. `done` and
    /// `error` end the answer: the first comes back as it is, the second as
    /// an error.
    fn line(&mut self, wait: Duration) -> io::Result<Option<String>> {
        let end = Instant::now() + wait;
        let mut buf = [0; 512];
        loop {
            if let Some(at) = self.text.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.text.drain(..=at).collect();
                let line = String::from_utf8_lossy(&line[..at]).into_owned();
                return match line.strip_prefix("error ") {
                    Some(err) => Err(error(err)),
                    None => Ok(Some(line)),
                };
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            match self.control.read(&mut buf) {
                Ok(0) => return Err(error("btd ended")),
                Ok(len) => self.text.extend_from_slice(&buf[..len]),
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    let mut fd = libc::pollfd { fd: self.control.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                    let ms = left.as_millis().min(100) as libc::c_int;
                    // SAFETY: `fd` is one pollfd that lives through the call.
                    unsafe { libc::poll(&mut fd, 1, ms) };
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// Prints btd's lines until one is `until`, within `wait`.
    fn print_until(&mut self, until: impl Fn(&str) -> bool, wait: Duration) -> io::Result<()> {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.line(left)? {
                Some(line) if line == "done" => return Err(error("btd ended the drive")),
                Some(line) => {
                    let last = until(&line);
                    println!("{line}");
                    if last {
                        return Ok(());
                    }
                }
                None => return Err(error("btd does not answer")),
            }
        }
    }

    /// Finds and connects the hub.
    fn train() -> io::Result<Btd> {
        let mut btd = Btd::open()?;
        println!("Looking for the train hub: press its button so that its light flashes ...");
        btd.send("train")?;
        btd.print_until(|line| line == "ready", CONNECT)?;
        Ok(btd)
    }
}

fn scan(seconds: u64) -> io::Result<()> {
    let mut btd = Btd::open()?;
    println!("Looking for train hubs for {seconds} s ...");
    btd.send(&format!("hubs {seconds}"))?;
    loop {
        match btd.line(Duration::from_secs(seconds) + ANSWER)? {
            Some(line) if line == "done" => return Ok(()),
            Some(line) => println!("{line}"),
            None => return Err(error("btd does not answer")),
        }
    }
}

fn battery() -> io::Result<()> {
    let mut btd = Btd::train()?;
    btd.send("battery")?;
    btd.print_until(|line| line.starts_with("battery "), ANSWER)
}

fn run(speed: i8, seconds: u64) -> io::Result<()> {
    let mut btd = Btd::train()?;
    btd.send(&format!("speed {speed}"))?;
    let end = Instant::now() + Duration::from_secs(seconds);
    // What the hub says meanwhile.
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        if let Some(line) = btd.line(left)? {
            println!("{line}");
        }
    }
    btd.send("stop")?;
    btd.print_until(|line| line == "stopped", ANSWER)
}

/// What a line that was typed asks for.
fn typed(line: &str) -> Option<Option<String>> {
    let line = line.trim();
    Some(Some(match line {
        "q" | "quit" => return Some(None),
        "s" | "stop" | "0" => "stop".into(),
        "b" | "battery" => "battery".into(),
        _ => format!("speed {}", line.parse::<i8>().ok().filter(|speed| (-100..=100).contains(speed))?),
    }))
}

fn drive() -> io::Result<()> {
    let mut btd = Btd::train()?;
    println!("{HELP}");
    let (lines, typed_lines) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    loop {
        match typed_lines.try_recv() {
            // The end of the input ends it too.
            Err(TryRecvError::Disconnected) => return Ok(()),
            Ok(line) => match typed(&line?) {
                Some(Some(request)) => btd.send(&request)?,
                Some(None) => return Ok(()),
                None => println!("{HELP}"),
            },
            Err(TryRecvError::Empty) => {}
        }
        match btd.line(Duration::from_millis(100))? {
            Some(line) if line == "done" => return Ok(()),
            Some(line) => println!("{line}"),
            None => {}
        }
    }
}

fn usage() -> ! {
    eprintln!("usage: legotrain [scan [seconds] | run <speed> <seconds> | battery]");
    process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words[..] {
        [] | ["drive"] => drive(),
        ["scan"] => scan(5),
        ["scan", seconds] => match seconds.parse::<u64>() {
            Ok(seconds @ 1..=60) => scan(seconds),
            _ => usage(),
        },
        ["battery"] => battery(),
        ["run", speed, seconds] => match (speed.parse::<i8>(), seconds.parse::<u64>()) {
            (Ok(speed @ -100..=100), Ok(seconds @ 1..=600)) => run(speed, seconds),
            _ => usage(),
        },
        _ => usage(),
    };
    if let Err(err) = result {
        eprintln!("legotrain: {err}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::typed;

    #[test]
    fn typing() {
        assert_eq!(typed("50\n"), Some(Some("speed 50".into())));
        assert_eq!(typed("-100"), Some(Some("speed -100".into())));
        assert_eq!(typed("0"), Some(Some("stop".into())));
        assert_eq!(typed("s"), Some(Some("stop".into())));
        assert_eq!(typed("b"), Some(Some("battery".into())));
        assert_eq!(typed("q"), Some(None));
        assert_eq!(typed("101"), None);
        assert_eq!(typed("fast"), None);
        assert_eq!(typed(""), None);
    }
}
