//! testchat (#1373): shows the Pi Tests agent's test steps and sends the
//! person's answers back, each stamped with the Pi's own clock. A window on
//! Orbital, or plain text on a console for an image without a desktop.
//!
//!     testchat [host] [port]        a window (Ja / Nein / jetzt buttons and a
//!                                   text field); steps scroll above
//!     testchat --console [host] [port]
//!                                   no window: steps printed, answers typed
//!
//! The host and port name the build host running `scripts/testchat.py serve`.
//! When they are left out they come from $TESTCHAT_HOST / $TESTCHAT_PORT, then
//! /etc/testchat.conf (one line "host port"), then the QEMU default
//! 10.0.2.2:7070. LAN only and unencrypted, like devshd.

mod console;
mod net;

use std::env;
use std::fs;
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use orbclient::{Color, EventOption, Renderer, Window, WindowFlag, K_ESC};

const DEFAULT_HOST: &str = "10.0.2.2";
const DEFAULT_PORT: u16 = 7070;

const W: u32 = 620;
const H: u32 = 420;
const MARGIN: i32 = 8;
const ROW: i32 = 16;
const BTN_H: i32 = 26;

const BG: Color = Color { data: 0xff1c_1e24 };
const FG: Color = Color { data: 0xffe6_e6e6 };
const DIM: Color = Color { data: 0xff8a_8f9a };
const LINE: Color = Color { data: 0xff3a_3d46 };
const FIELD: Color = Color { data: 0xff26_2932 };
const BTN: Color = Color { data: 0xff2f_5fa0 };
const BTN_FG: Color = Color { data: 0xffff_ffff };

/// Steps from the host, shared with the reader thread.
#[derive(Default)]
struct Log {
    steps: Vec<String>,
    dirty: bool,
}

fn text(window: &mut Window, x: i32, y: i32, s: &str, color: Color) {
    for (i, c) in s.chars().enumerate() {
        window.char(x + 8 * i as i32, y, c, color);
    }
}

/// Break a step into lines that fit `cols` characters.
fn wrap(s: &str, cols: usize) -> Vec<String> {
    if cols == 0 {
        return vec![s.to_string()];
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split(' ') {
        if line.is_empty() {
            line = word.to_string();
        } else if line.chars().count() + 1 + word.chars().count() <= cols {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        }
        // A single word longer than the line: hard-split it.
        while line.chars().count() > cols {
            let cut: String = line.chars().take(cols).collect();
            lines.push(cut);
            line = line.chars().skip(cols).collect();
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// The three quick-answer buttons, as (label, x, y, w, h), laid out across the
/// bottom row. The same function drives drawing and hit-testing.
fn buttons(w: u32, h: u32) -> [(&'static str, i32, i32, i32, i32); 3] {
    let labels = ["Ja", "Nein", "jetzt"];
    let gap = 6;
    let total = w as i32 - 2 * MARGIN;
    let bw = (total - 2 * gap) / 3;
    let y = h as i32 - MARGIN - BTN_H;
    let mut out = [("", 0, 0, 0, 0); 3];
    for (i, label) in labels.iter().enumerate() {
        out[i] = (label, MARGIN + i as i32 * (bw + gap), y, bw, BTN_H);
    }
    out
}

fn draw(window: &mut Window, log: &Log, input: &str, status: &str) {
    let (w, h) = (window.width(), window.height());
    window.set(BG);
    let cols = ((w as i32 - 2 * MARGIN) / 8).max(1) as usize;

    // The input row and the button row sit at the bottom.
    let btn_y = h as i32 - MARGIN - BTN_H;
    let input_y = btn_y - ROW - 6;
    let log_bottom = input_y - 8;

    // Steps, wrapped, newest at the bottom; show as many as fit.
    let mut lines: Vec<(String, bool)> = Vec::new();
    for step in &log.steps {
        for (i, l) in wrap(step, cols.saturating_sub(2)).into_iter().enumerate() {
            lines.push((if i == 0 { format!("• {l}") } else { format!("  {l}") }, true));
        }
    }
    let fit = ((log_bottom - MARGIN - ROW) / ROW).max(1) as usize;
    let start = lines.len().saturating_sub(fit);
    let mut y = MARGIN + ROW;
    text(window, MARGIN, 2, &format!("testchat — {status}"), DIM);
    for (line, _) in &lines[start..] {
        text(window, MARGIN, y, line, FG);
        y += ROW;
    }

    // Divider, input field, cursor.
    window.rect(MARGIN, log_bottom, w - 2 * MARGIN as u32, 1, LINE);
    window.rect(MARGIN, input_y - 3, w - 2 * MARGIN as u32, (ROW + 6) as u32, FIELD);
    let shown = format!("> {input}");
    text(window, MARGIN + 2, input_y, &shown, FG);
    let cursor_x = MARGIN + 2 + 8 * shown.chars().count() as i32;
    window.rect(cursor_x, input_y, 8, ROW as u32, DIM);

    // Buttons.
    for (label, bx, by, bw, bh) in buttons(w, h) {
        window.rect(bx, by, bw as u32, bh as u32, BTN);
        let lx = bx + (bw - 8 * label.len() as i32) / 2;
        text(window, lx.max(bx + 2), by + (bh - ROW) / 2, label, BTN_FG);
    }

    window.sync();
}

/// Resolve the build host and port from args, then the environment, then
/// /etc/testchat.conf, then the QEMU default.
fn target(positional: &[String]) -> (String, u16) {
    let host = positional
        .first()
        .cloned()
        .or_else(|| env::var("TESTCHAT_HOST").ok())
        .or_else(|| conf_field(0))
        .unwrap_or_else(|| DEFAULT_HOST.to_string());
    let port = positional
        .get(1)
        .cloned()
        .or_else(|| env::var("TESTCHAT_PORT").ok())
        .or_else(|| conf_field(1))
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_PORT);
    (host, port)
}

/// Field `n` of the first line of /etc/testchat.conf ("host port"), if any.
fn conf_field(n: usize) -> Option<String> {
    let text = fs::read_to_string("/etc/testchat.conf").ok()?;
    let line = text.lines().next()?;
    line.split_whitespace().nth(n).map(str::to_string)
}

fn node_name() -> String {
    env::var("HOSTNAME")
        .ok()
        .or_else(|| fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "pi".to_string())
}

fn gui(stream: TcpStream, host: &str, port: u16) {
    let log = Arc::new(Mutex::new(Log::default()));
    let reader_log = log.clone();
    net::read_steps(stream.try_clone().expect("clone"), move |step| {
        let mut l = reader_log.lock().unwrap();
        l.steps.push(step);
        l.dirty = true;
    });
    let mut sender = stream;

    let mut window = Window::new_flags(-1, -1, W, H, "Test chat", &[WindowFlag::Async, WindowFlag::Resizable])
        .unwrap_or_else(|| {
            eprintln!("testchat: no window (is Orbital running?); on a text console: testchat --console");
            std::process::exit(1);
        });
    let mut input = String::new();
    let mut status = format!("connected to {host}:{port}");
    let mut mouse = (0, 0);
    draw(&mut window, &log.lock().unwrap(), &input, &status);

    fn send(sender: &mut TcpStream, answer: &str, status: &mut String) {
        match crate::net::send_answer(sender, answer) {
            Ok(()) => *status = format!("sent: {answer}"),
            Err(err) => *status = format!("send failed: {err}"),
        }
    }

    'run: loop {
        let mut changed = false;
        // Drain the events first, so the handlers can call window.width().
        let options: Vec<EventOption> = window.events().map(|e| e.to_option()).collect();
        for option in options {
            match option {
                EventOption::Quit(_) => break 'run,
                EventOption::Mouse(m) => mouse = (m.x, m.y),
                EventOption::Resize(_) => changed = true,
                EventOption::Key(k) if k.pressed => {
                    if k.scancode == K_ESC {
                        input.clear();
                    } else if k.character == '\u{8}' || k.character == '\u{7f}' {
                        input.pop();
                    } else if k.character == '\n' || k.character == '\r' {
                        if !input.is_empty() {
                            let answer = input.clone();
                            send(&mut sender, &answer, &mut status);
                            input.clear();
                        }
                    } else if !k.character.is_control() && k.character != '\0' {
                        input.push(k.character);
                    }
                    changed = true;
                }
                EventOption::Button(b) if b.left => {
                    for (label, bx, by, bw, bh) in buttons(window.width(), window.height()) {
                        if mouse.0 >= bx && mouse.0 < bx + bw && mouse.1 >= by && mouse.1 < by + bh {
                            send(&mut sender, label, &mut status);
                            changed = true;
                        }
                    }
                }
                _ => {}
            }
        }
        {
            let mut l = log.lock().unwrap();
            if l.dirty {
                l.dirty = false;
                changed = true;
            }
            if changed {
                draw(&mut window, &l, &input, &status);
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn main() {
    let mut console_mode = false;
    let mut positional = Vec::new();
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--console" => console_mode = true,
            "--help" | "-h" => {
                println!("usage: testchat [--console] [host] [port]");
                return;
            }
            s if s.starts_with('-') => {
                eprintln!("usage: testchat [--console] [host] [port]   (unknown argument {s})");
                std::process::exit(2);
            }
            _ => positional.push(arg),
        }
    }
    let (host, port) = target(&positional);
    let stream = net::connect(&host, port, &node_name()).unwrap_or_else(|err| {
        eprintln!("testchat: cannot reach the host at {host}:{port}: {err}");
        eprintln!("testchat: start it on the build host with `scripts/testchat.py serve`");
        std::process::exit(1);
    });
    if console_mode {
        console::run(stream);
    } else {
        gui(stream, &host, port);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_breaks_on_width() {
        assert_eq!(wrap("one two three", 7), vec!["one two", "three"]);
        assert_eq!(wrap("", 10), vec![""]);
    }

    #[test]
    fn wrap_hard_splits_a_long_word() {
        assert_eq!(wrap("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn buttons_are_in_order_and_inside() {
        let b = buttons(620, 420);
        assert_eq!([b[0].0, b[1].0, b[2].0], ["Ja", "Nein", "jetzt"]);
        assert!(b[0].1 >= MARGIN && b[2].1 + b[2].3 <= 620 - MARGIN);
    }
}
