//! A service file as `init` reads it at boot (base, `init/src/service.rs`),
//! started later. The program runs in the namespace of this login: its scheme
//! is visible here and in programs started here, not in services that `init`
//! started, and not in other logins.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, PipeReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};

use serde::Deserialize;

const DIRS: [&str; 2] = ["/etc/init.d", "/usr/lib/init.d"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub cmd: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    envs: BTreeMap<String, String>,
    #[serde(default)]
    inherit_envs: BTreeSet<String>,
    #[serde(rename = "type")]
    type_: Type,
    #[serde(default)]
    priority: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Type {
    Notify,
    Scheme(String),
    Oneshot,
    OneshotAsync,
}

/// Reads a service by its file name. Only the two folders of `init` count, so
/// a path to another file is refused.
pub fn load(unit: &str) -> Result<Service, String> {
    if unit.contains("/") || !unit.ends_with(".service") {
        return Err(format!("{unit}: not the name of a service file"));
    }
    let path = DIRS
        .iter()
        .map(|dir| Path::new(dir).join(unit))
        .find(|path| path.exists())
        .ok_or(format!("{unit}: no such service file"))?;
    let text = std::fs::read_to_string(&path).map_err(|err| format!("{unit}: {err}"))?;
    parse(&text).map_err(|err| format!("{unit}: {err}"))
}

fn parse(text: &str) -> Result<Service, String> {
    #[derive(Deserialize)]
    struct File {
        service: Service,
    }
    toml::from_str::<File>(text).map(|file| file.service).map_err(|err| err.to_string())
}

/// Starts the service and waits until it is ready, as `init` does.
pub fn start(service: &Service) -> Result<String, String> {
    let (mut reader, writer) = io::pipe().map_err(|err| err.to_string())?;
    let mut command = command(service, writer.as_raw_fd());
    let mut child = command.spawn().map_err(|err| format!("{}: {err}", service.cmd))?;
    // Without our end closed, a program that ends early would never be seen.
    drop(writer);
    match &service.type_ {
        Type::Notify => reader.read_exact(&mut [0]).map_err(|_| "ended before it was ready")?,
        Type::Oneshot => wait(&mut child)?,
        Type::OneshotAsync => {}
        Type::Scheme(name) => register(&reader, name)?,
    }
    Ok(format!("started, process {}", child.id()))
}

fn command(service: &Service, ready: i32) -> Command {
    let mut command = Command::new(&service.cmd);
    command.args(&service.args).env_clear();
    for name in service.inherit_envs.iter().map(String::as_str).chain(["PATH"]) {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.envs(&service.envs).env("INIT_NOTIFY", ready.to_string());
    let priority = service.priority;
    // SAFETY: between fork and exec only two system calls run, with numbers
    // as arguments; the pipe stays open in the parent until after spawn.
    unsafe {
        command.pre_exec(move || {
            if libc::fcntl(ready, libc::F_SETFD, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            match priority {
                Some(value) if libc::setpriority(libc::PRIO_PROCESS, 0, value) == -1 => {
                    Err(io::Error::last_os_error())
                }
                _ => Ok(()),
            }
        });
    }
    command
}

fn wait(child: &mut Child) -> Result<(), String> {
    match child.wait() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("failed with {status}")),
        Err(err) => Err(err.to_string()),
    }
}

/// Takes the scheme from the program and gives it its name in this namespace.
#[cfg(target_os = "redox")]
fn register(reader: &PipeReader, name: &str) -> Result<(), String> {
    let mut buffer = usize::MAX.to_ne_bytes();
    let flags = syscall::CallFlags::FD | syscall::CallFlags::FD_UPPER;
    loop {
        match libredox::call::call_ro(reader.as_raw_fd() as usize, &mut buffer, flags, &[]) {
            Err(err) if err.is_interrupt() => continue,
            Ok(1) => break,
            Ok(_) => return Err("ended before it was ready".into()),
            Err(err) => return Err(err.to_string()),
        }
    }
    let namespace = libredox::call::getns().map_err(|err| err.to_string())?;
    libredox::call::register_scheme_to_ns(namespace, name, usize::from_ne_bytes(buffer))
        .map_err(|err| format!("scheme {name}: {err}"))
}

#[cfg(not(target_os = "redox"))]
fn register(_: &PipeReader, name: &str) -> Result<(), String> {
    Err(format!("scheme {name}: only on Redox"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_types_of_init() {
        let file =
            |kind| format!("[unit]\ndescription = \"d\"\n[service]\ncmd = \"x\"\ntype = {kind}\n");
        assert!(matches!(parse(&file("\"notify\"")).unwrap().type_, Type::Notify));
        assert!(matches!(parse(&file("\"oneshot_async\"")).unwrap().type_, Type::OneshotAsync));
        match parse(&file("{ scheme = \"btuart\" }")).unwrap().type_ {
            Type::Scheme(name) => assert_eq!(name, "btuart"),
            other => panic!("{other:?}"),
        }
        assert!(parse(&file("\"other\"")).is_err());
    }

    #[test]
    fn takes_only_names_of_service_files() {
        assert!(load("/tmp/x.service").unwrap_err().contains("not the name"));
        assert!(load("../x.service").unwrap_err().contains("not the name"));
        assert!(load("20_orbital").unwrap_err().contains("not the name"));
        assert!(load("no-such.service").unwrap_err().contains("no such"));
    }

    #[test]
    fn sees_a_failed_program() {
        let service = |cmd: &str, kind: &str| {
            parse(&format!("[service]\ncmd = \"{cmd}\"\ntype = \"{kind}\"\n")).unwrap()
        };
        assert!(start(&service("true", "oneshot")).is_ok());
        assert!(start(&service("false", "oneshot")).unwrap_err().contains("failed with"));
        assert!(start(&service("true", "notify")).unwrap_err().contains("before it was ready"));
    }
}
