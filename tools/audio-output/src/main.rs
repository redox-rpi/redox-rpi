//! `audio-output`: show and switch the sound output of the Raspberry Pi
//! driver `bcm2835-audiohwd` (#617).
//!
//! ```text
//! audio-output          the output that plays, the outputs and the boot default
//! audio-output jack     switch to the headphone jack and keep the choice
//! audio-output hdmi     switch to HDMI and keep the choice
//! audio-output restore  set the kept choice (startup sound, at boot)
//! audio-output bt       switch to Bluetooth headphones and keep the choice
//! ```
//!
//! `bt` sends `audiod`'s sound to `/scheme/btaudio` (btd) whenever
//! headphones stream. While they are away the wired output plays, and audiod
//! switches over by itself when btd starts their stream again. `jack` and
//! `hdmi` leave the headphones (redox-rpi #1497).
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
/// `hw` or `bt`: where audiod sends the sound.
const ROUTE: &str = "/scheme/audio/output";
const USAGE: &str = "usage: audio-output [jack | hdmi | bt | restore]";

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

/// Sends audiod's sound to the sound card (`hw`) or the headphones (`bt`).
/// An audiod without the file only knows the sound card.
fn route(to: &str) -> Result<(), String> {
    match fs::write(ROUTE, to) {
        Ok(()) => Ok(()),
        Err(err) if to == "hw" && err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(match err.kind() {
            ErrorKind::PermissionDenied => format!("switching needs root: sudo audio-output {to}"),
                        _ if err.kind() == ErrorKind::NotFound => {
                format!("{ROUTE}: not there, audiod too old for Bluetooth headphones")
            }
            _ => format!("{ROUTE}: {err}"),
        }),
    }
}

fn switch(name: &str) -> Result<(), String> {
    fs::write(SCHEME, name).map_err(|err| match err.kind() {
        ErrorKind::PermissionDenied => format!("switching needs root: sudo audio-output {name}"),
        _ if err.raw_os_error() == Some(19) => format!("{name}: not on this board, or the driver was stopped"),
        _ => format!("{SCHEME}: {err}"),
    })
}

fn run(arg: Option<&str>) -> Result<(), String> {
    let Some(arg) = arg else {
        match fs::read_to_string(ROUTE).as_deref().map(str::trim) {
            Ok("bt") => println!("route bt (Bluetooth headphones)"),
            Ok("bt waiting") => println!("route bt waiting (no headphones playing, sound card meanwhile)"),
            Ok(_) => println!("route hw (sound card)"),
            Err(_) => {}
        }
        print!("{}", read_state()?);
        return Ok(());
    };
    if arg == "bt" {
        route("bt")?;
        // Keep the wired choice behind it: "bt jack".
        let path = saved_path();
        let wired = fs::read_to_string(path).ok().and_then(|text| {
            text.split_whitespace().find(|w| matches!(*w, "jack" | "hdmi")).map(str::to_string)
        });
        let kept = match wired {
            Some(wired) => format!("bt {wired}\n"),
            None => "bt\n".to_string(),
        };
        if let Err(err) = fs::write(path, kept) {
            eprintln!("audio-output: not kept, {path}: {err}");
        }
        println!("bt");
        return Ok(());
    }
    if arg == "restore" {
        let path = saved_path();
        let Ok(text) = fs::read_to_string(path) else {
            return Ok(());
        };
        let mut words = text.split_whitespace();
        let mut name = words.next().unwrap_or("");
        if name == "bt" {
            route("bt")?;
            println!("audio-output: bt from {path}");
            name = match words.next() {
                Some(wired) => wired,
                None => return Ok(()),
            };
        }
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
    route("hw")?;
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
