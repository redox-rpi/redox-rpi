//! `audio-output`: show and switch the sound output of the Raspberry Pi
//! driver `bcm2835-audiohwd` (#617).
//!
//! ```text
//! audio-output          the output that plays, the outputs and the boot default
//! audio-output jack     switch to the headphone jack and keep the choice
//! audio-output hdmi     switch to HDMI and keep the choice
//! audio-output restore  set the kept choice (startup sound, at boot)
//! ```
//!
//! Switching needs root. The choice is kept in `/etc/audio-output`; on
//! network and direct boot, where `/` lives in RAM, in
//! `/scheme/data/audio-output` when the data partition is there. A kept
//! choice wins over the driver's boot default (`audio=` in `cmdline.txt`,
//! `/etc/audio-output`, HDMI); a board without the kept output keeps its
//! default and `restore` says so in one line.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::ExitCode;

const SCHEME: &str = "/scheme/audiohw/output";
const USAGE: &str = "usage: audio-output [jack | hdmi | restore]";

/// Where the choice is kept: the data partition on images that have one
/// (they run / from RAM), else /etc.
fn saved_path() -> &'static str {
    if Path::new("/usr/lib/init.d/60_data.service").exists() && Path::new("/scheme/data").is_dir() {
        "/scheme/data/audio-output"
    } else {
        "/etc/audio-output"
    }
}

fn read_state() -> Result<String, String> {
    fs::read_to_string(SCHEME).map_err(|err| format!("{SCHEME}: {err} (no sound driver?)"))
}

fn switch(name: &str) -> Result<(), String> {
    fs::write(SCHEME, name).map_err(|err| match err.kind() {
        ErrorKind::PermissionDenied => format!("switching needs root: sudo audio-output {name}"),
        _ if err.raw_os_error() == Some(19) => format!("{name}: not on this board, or the driver was stopped"),
        _ if err.raw_os_error() == Some(16) => {
            format!("{name}: a program uses PWM on the pin header, which needs the same hardware (/scheme/gpio/status)")
        }
        _ => format!("{SCHEME}: {err}"),
    })
}

fn run(arg: Option<&str>) -> Result<(), String> {
    let Some(arg) = arg else {
        print!("{}", read_state()?);
        return Ok(());
    };
    if arg == "restore" {
        let path = saved_path();
        let Ok(text) = fs::read_to_string(path) else {
            return Ok(());
        };
        let name = text.split_whitespace().next().unwrap_or("");
        if !matches!(name, "jack" | "hdmi") {
            return Err(format!("{path}: not jack or hdmi: {name}"));
        }
        let state = read_state()?;
        let active = state.lines().next().and_then(|line| line.strip_prefix("output ")).unwrap_or("?");
        if active == name {
            return Ok(());
        }
        let outputs = state.lines().find_map(|line| line.strip_prefix("outputs ")).unwrap_or("");
        if !outputs.split_whitespace().any(|o| o == name) {
            println!("audio-output: {path} says {name}, not on this board; staying on {active}");
            return Ok(());
        }
        switch(name)?;
        println!("audio-output: {name} from {path}");
        return Ok(());
    }
    if !matches!(arg, "jack" | "hdmi") {
        return Err(USAGE.to_string());
    }
    switch(arg)?;
    let path = saved_path();
    if let Err(err) = fs::write(path, format!("{arg}\n")) {
        eprintln!("audio-output: not kept, {path}: {err}");
    }
    println!("{arg}");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() > 1 || matches!(args.first().map(String::as_str), Some("-h" | "--help")) {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    }
    match run(args.first().map(String::as_str)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("audio-output: {err}");
            ExitCode::FAILURE
        }
    }
}
