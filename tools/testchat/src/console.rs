//! Console fallback (--console): no window, for an image without a desktop
//! (the Zero). The agent's steps are printed as they arrive; each line typed
//! on stdin is sent back as an answer, stamped with the Pi's clock. Ctrl-D
//! (end of input) or the host closing the connection ends it.

use std::io::{self, BufRead, Write};
use std::net::TcpStream;

use crate::net;

pub fn run(stream: TcpStream) {
    let answers = match stream.try_clone() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("testchat: cannot use the connection: {err}");
            std::process::exit(1);
        }
    };
    println!("testchat: connected; the test steps appear here, type an answer and press Enter.");
    println!("testchat: quick answers are the words Ja, Nein or jetzt.");
    let _ = io::stdout().flush();

    net::read_steps(stream, |text| {
        println!("\nSTEP: {text}");
        print!("> ");
        let _ = io::stdout().flush();
    });

    let mut sender = answers;
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        let answer = line.trim();
        if answer.is_empty() {
            continue;
        }
        if let Err(err) = net::send_answer(&mut sender, answer) {
            eprintln!("testchat: cannot send the answer: {err}");
            break;
        }
        print!("> ");
        let _ = io::stdout().flush();
    }
    println!("\ntestchat: done.");
}
