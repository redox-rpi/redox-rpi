//! `svc start|stop|restart <name.service>...`: starts a service that a
//! package brought, without a reboot. For tests, only for root.

use std::process::exit;

use testpkg::{need_root, process, service};

const USAGE: &str = "usage: svc start|stop|restart <name.service>...
For tests: starts a service file as init does at boot, but its scheme is
visible only in this login.";

fn run(action: &str, unit: &str) -> Result<String, String> {
    let service = service::load(unit)?;
    if action != "start" {
        let ran = process::stop(&service.cmd)?;
        if action == "stop" {
            return Ok(if ran { "stopped" } else { "was not running" }.into());
        }
    } else if let [pid, ..] = process::find(&service.cmd)?[..] {
        return Err(format!("already running, process {pid}"));
    }
    service::start(&service)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [action, units @ ..] = &args[..] else {
        eprintln!("{USAGE}");
        exit(2);
    };
    if !["start", "stop", "restart"].contains(&action.as_str()) || units.is_empty() {
        eprintln!("{USAGE}");
        exit(2);
    }
    for unit in units {
        match need_root().and_then(|()| run(action, unit)) {
            Ok(text) => println!("svc: {unit}: {text}"),
            Err(err) => {
                eprintln!("svc: {unit}: {err}");
                exit(1);
            }
        }
    }
}
