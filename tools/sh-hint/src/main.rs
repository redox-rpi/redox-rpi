//! sh-hint (#1231): the image's `/usr/bin/sh`.
//!
//! bash and sed are packages, not part of the image. When bash is installed,
//! this runs bash with argv[0] `sh` and the same arguments, so bash starts in
//! its sh (POSIX) mode, as when it is installed as /bin/sh, and `#!/bin/sh`
//! scripts such as wcurl run. (Until redox-rpi #1595, fixed by #1601, the
//! dynamic loader loaded the program argv[0] names, so this used
//! `bash --posix`.) Without bash it says how to install it and exits 127, as
//! a shell does for a command it cannot find.
//!
//! Called as `sh-hint <name>` (from ion's COMMAND_NOT_FOUND handler in
//! /etc/xdg/ion/initrc) it only prints the hint for that name.

use std::env;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{exit, Command};

const BASH: &str = "/usr/bin/bash";
const INSTALL: &str = "pkg install bash sed";

fn main() {
    let mut args = env::args_os();
    let arg0 = args.next().unwrap_or_default();
    let name = Path::new(&arg0).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let rest: Vec<_> = args.collect();

    if name == "sh-hint" {
        let what = rest.first().map(|a| a.to_string_lossy().into_owned()).unwrap_or_else(|| "sh".into());
        eprintln!("{what} is not installed. Install it with: {INSTALL}");
        exit(127);
    }

    if Path::new(BASH).exists() {
        let err = Command::new(BASH).arg0("sh").args(&rest).exec();
        eprintln!("sh: cannot run {BASH}: {err}");
        exit(126);
    }

    // `#!/bin/sh` scripts come here with the script as the first argument.
    match rest.iter().find(|a| !a.to_string_lossy().starts_with('-')) {
        Some(script) => eprintln!(
            "sh: cannot run {}: /bin/sh needs bash, which is not installed.\nInstall it with: {INSTALL}",
            script.to_string_lossy()
        ),
        None => eprintln!("sh: /bin/sh needs bash, which is not installed.\nInstall it with: {INSTALL}"),
    }
    exit(127);
}
