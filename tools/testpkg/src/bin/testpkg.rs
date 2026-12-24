//! `testpkg on <address>`: installs the packages of a pull request on this
//! image and starts their services. `testpkg off`: back to what was there.
//! For tests, only for root. Talks to `pkg` and to the build host.

use std::fs;
use std::process::{exit, Command};

use serde::{Deserialize, Serialize};
use testpkg::channel::{parse_index, Channel};
use testpkg::installed::{self, changes, Changes, Packages};
use testpkg::{http, need_root, process, service};

const USAGE: &str = "usage: testpkg on [--force] <address of the channel>
       testpkg off
       testpkg status
For tests: the packages of an open pull request on a standard image.
--force: also on an image they were not built for, or without a way back.";
const RELEASE: &str = "/etc/redox-rpi-release";
/// Read before the other repositories; `pkg` takes a package from the first.
const LINE: &str = "/etc/pkg.d/10_testpkg";
const STATE: &str = "/etc/testpkg.toml";

/// What `off` needs. Written before anything changes, so that `off` also
/// cleans up after an `on` that failed half way.
#[derive(Deserialize, Serialize)]
struct State {
    name: String,
    commit: String,
    address: String,
    back: Option<String>,
    services: Vec<String>,
    /// Services that ran before and have to run again.
    running: Vec<String>,
    before: Packages,
}

fn on(address: &str, force: bool) -> Result<(), String> {
    let address = address.trim_end_matches("/");
    let channel = Channel::parse(&http::get(&format!("{address}/channel.toml"))?)?;
    let index = parse_index(&http::get(&format!("{address}/aarch64-unknown-redox/repo.toml"))?)?;
    let release = fs::read_to_string(RELEASE).map_err(|err| format!("{RELEASE}: {err}"))?;
    allow(channel.check_image(&release), force)?;
    check_key(address)?;
    if fs::exists(STATE).unwrap_or(false) {
        off()?;
    }
    let before = installed::read()?;
    let (present, absent): (Vec<&String>, Vec<&String>) =
        channel.packages.iter().partition(|name| before.contains_key(*name));
    if !present.is_empty() && channel.back.is_none() {
        let text = format!("the image has {present:?} already, and the channel names no way back");
        allow(Err(text), force)?;
    }

    let running = stop(&channel.services)?;
    let state = State {
        name: channel.name,
        commit: channel.commit,
        address: address.to_owned(),
        back: channel.back,
        services: channel.services,
        running,
        before,
    };
    let text = toml::to_string(&state).map_err(|err| err.to_string())?;
    write(STATE, &text)?;
    repository(address)?;
    pkg("update", &present)?;
    pkg("install", &absent)?;
    // The exit status of pkg is not enough (#1251): compare with the index.
    let now = installed::read()?;
    for name in &channel.packages {
        if !now.contains_key(name) || now.get(name) != index.get(name) {
            return Err(format!("{name} is not the one of {address}; `testpkg off` cleans up"));
        }
    }
    start(&state.services)?;
    println!("testpkg: {} ({}) is on", state.name, state.commit);
    Ok(())
}

fn off() -> Result<(), String> {
    let state = state()?.ok_or("nothing is on")?;
    stop(&state.services)?;
    let found = changes(&state.before, &installed::read()?);
    if !found.replaced.is_empty() {
        let back = state.back.as_deref().ok_or(format!(
            "no way back for {:?}; with the root in RAM a restart brings them back",
            found.replaced
        ))?;
        repository(back)?;
        pkg("update", &found.replaced)?;
    }
    remove(&state.before, found.added)?;
    let left = changes(&state.before, &installed::read()?);
    if left != Changes::default() {
        return Err(format!("not as before: {left:?}"));
    }
    delete(LINE)?;
    start(&state.running)?;
    delete(STATE)?;
    println!("testpkg: {} is off, the packages are as before", state.name);
    Ok(())
}

/// Removes one by one: pkg also takes away what only the removed one needed.
fn remove(before: &Packages, added: Vec<String>) -> Result<(), String> {
    for name in added {
        if changes(before, &installed::read()?).added.contains(&name) {
            pkg("remove", &[&name])?;
        }
    }
    Ok(())
}

fn status() -> Result<(), String> {
    let Some(state) = state()? else {
        println!("testpkg: nothing is on");
        return Ok(());
    };
    let found = changes(&state.before, &installed::read()?);
    println!("testpkg: {} ({}) from {}", state.name, state.commit, state.address);
    println!("added: {:?}\nreplaced: {:?}", found.added, found.replaced);
    Ok(())
}

fn state() -> Result<Option<State>, String> {
    match fs::read_to_string(STATE) {
        Ok(text) => toml::from_str(&text).map(Some).map_err(|err| format!("{STATE}: {err}")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{STATE}: {err}")),
    }
}

/// With `--force` a refusal is only a warning.
fn allow(check: Result<(), String>, force: bool) -> Result<(), String> {
    match check {
        Err(text) if force => {
            eprintln!("testpkg: {text}; going on (--force)");
            Ok(())
        }
        other => other,
    }
}

/// Makes `address` the first repository.
fn repository(address: &str) -> Result<(), String> {
    write(LINE, &format!("{address}\n"))
}

/// pkg remembers one key per host. With another key it would install nothing
/// and still report success, so say it before anything changes.
fn check_key(address: &str) -> Result<(), String> {
    let host = http::host_name(address)?;
    let Some(known) = installed::known_key(host)? else { return Ok(()) };
    let key = installed::parse_key(&http::get(&format!("{address}/id_ed25519.pub.toml"))?)?;
    if key == known {
        return Ok(());
    }
    Err(format!("{address} is signed with another key than the packages installed from {host} before"))
}

fn pkg(action: &str, names: &[impl AsRef<str>]) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    let mut command = Command::new("pkg");
    command.args(["--yes", action]).args(names.iter().map(AsRef::as_ref));
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("pkg {action}: {status}")),
        Err(err) => Err(format!("pkg: {err}")),
    }
}

/// Ends the services that run, the last one first, and names them in the
/// order to start them again. One without a service file is not here yet.
fn stop(units: &[String]) -> Result<Vec<String>, String> {
    let mut ran = Vec::new();
    for unit in units.iter().rev() {
        if let Ok(service) = service::load(unit) {
            if process::stop(&service.cmd)? {
                ran.insert(0, unit.clone());
            }
        }
    }
    Ok(ran)
}

fn start(units: &[String]) -> Result<(), String> {
    for unit in units {
        let text = service::load(unit).and_then(|it| service::start(&it));
        println!("testpkg: {unit}: {}", text.map_err(|err| format!("{unit}: {err}"))?);
    }
    Ok(())
}

fn write(path: &str, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|err| format!("{path}: {err}"))
}

fn delete(path: &str) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("{path}: {err}")),
        _ => Ok(()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["on", address] if !address.starts_with("-") => {
            need_root().and_then(|()| on(address, false))
        }
        ["on", "--force", address] => need_root().and_then(|()| on(address, true)),
        ["off"] => need_root().and_then(|()| off()),
        ["status"] => status(),
        _ => {
            eprintln!("{USAGE}");
            exit(2);
        }
    };
    if let Err(err) = result {
        eprintln!("testpkg: {err}");
        exit(1);
    }
}
