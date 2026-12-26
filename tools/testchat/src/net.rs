//! Talking to the host daemon (scripts/testchat.py): connect, read the steps
//! it sends, and send the person's answers back. Tab-separated lines, UTF-8,
//! one record per line; LAN only and unencrypted, like devshd.
//!
//!     Pi  -> host   HELLO\t<node>
//!     host -> Pi    MSG\t<seq>\t<ts_host>\t<text>
//!     Pi  -> host   ANS\t<ts_pi>\t<text>

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Seconds since the epoch on this machine, at the moment of the call. The
/// Pi stamps every answer with this, so a "jetzt" is timed by the Pi's own
/// clock and does not depend on Remote Control.
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// A step or an answer is one line: no tab or newline may break the protocol.
pub fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\t' || c == '\r' || c == '\n' { ' ' } else { c })
        .collect()
}

/// Connect to the host, retrying for a while so the person can start the app
/// before the agent's daemon is up. Sends the opening HELLO.
pub fn connect(host: &str, port: u16, node: &str) -> std::io::Result<TcpStream> {
    let mut last = None;
    for _ in 0..15 {
        match TcpStream::connect((host, port)) {
            Ok(mut stream) => {
                stream.write_all(format!("HELLO\t{}\n", one_line(node)).as_bytes())?;
                return Ok(stream);
            }
            Err(err) => {
                last = Some(err);
                thread::sleep(Duration::from_secs(2));
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "no connection")))
}

/// Send one answer, stamped with the Pi's clock now.
pub fn send_answer(stream: &mut TcpStream, text: &str) -> std::io::Result<()> {
    stream.write_all(format!("ANS\t{:.3}\t{}\n", now(), one_line(text)).as_bytes())
}

/// The text of a `MSG` line, or None for anything else.
pub fn step_text(line: &str) -> Option<String> {
    let mut parts = line.splitn(4, '\t');
    if parts.next()? != "MSG" {
        return None;
    }
    let _seq = parts.next()?;
    let _ts_host = parts.next()?;
    Some(parts.next()?.to_string())
}

/// Read lines from the host in a thread, handing each step's text to `on_step`
/// until the connection closes.
pub fn read_steps<F: FnMut(String) + Send + 'static>(stream: TcpStream, mut on_step: F) {
    thread::spawn(move || {
        let reader = BufReader::new(stream);
        for line in reader.lines() {
            match line {
                Ok(line) => {
                    if let Some(text) = step_text(&line) {
                        on_step(text);
                    }
                }
                Err(_) => break,
            }
        }
    });
}
