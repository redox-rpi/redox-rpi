//! sysupdate: stage the next release's system next to the running one
//! (redox-rpi#1515, docs/topics/system-update.md, step 4).
//!
//!   sysupdate status
//!   sysupdate check <system.toml | URL>
//!   sysupdate stage <system.toml | URL>
//!   sysupdate try
//!   sysupdate confirm
//!   sysupdate rollback
//!
//! `stage` installs the system set with `pkg --root` into
//! /var/lib/sysupdate/next, checks every package against the hashes of
//! system.toml, fills the free boot slot on the FAT and writes
//! tryboot.txt for it. Nothing in the running root or the active slot
//! changes. `reboot --try` (#1519) then starts the new slot once; sysswap
//! (#1516) moves the staged files in on that boot.
//!
//! `try` starts the staged slot once. `confirm` runs at the end of every
//! boot (init unit 90_sysupdate-confirm, #1517): on the try boot it checks
//! the system and, if it is good, makes the new slot the default; if not,
//! it records why and restarts into the old slot. On the old slot after a
//! try that did not confirm, it records the outcome and clears the try.
//! `rollback` makes the previous slot the default again by hand.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::thread;
use std::time::Duration;

use sysupdate::*;

struct Opts {
    /// The running system's root: / on the Pi, a directory in tests.
    root: PathBuf,
    /// The FAT boot partition, served by fatfsd.
    boot: PathBuf,
    /// The disk fatfsd serves at `boot` when it is not running yet.
    boot_device: String,
    /// The pkg binary, so a test can point to another.
    pkg: String,
    /// This boot's slot; default: BOOT_SLOT from the kernel command line.
    slot: Option<char>,
    /// This boot's log and the process list, for the health check.
    log: PathBuf,
    context: PathBuf,
    /// try, confirm, rollback: do not restart (tests).
    no_reboot: bool,
}

fn usage() -> ! {
    eprintln!(
        "usage: sysupdate [--root DIR] [--boot DIR] [--boot-device DISK] [--pkg PATH] COMMAND\n\
         \n\
         commands:\n\
         \x20 status                     running version, boot slots, staged system\n\
         \x20 check <system.toml|URL>    compare a release's system version with the running one\n\
         \x20 stage <system.toml|URL>    install that system next to the running one and fill the free slot\n\
         \x20 try                        start the staged slot once (reboot --try)\n\
         \x20 confirm                    at the end of a boot: confirm a try boot, or record why it failed\n\
         \x20 rollback                   make the previous system the default again and restart\n\
         \n\
         more options: --slot a|b (this boot's slot, default BOOT_SLOT), --log FILE, --context FILE,\n\
         \x20 --no-reboot (try, confirm, rollback: do not restart)\n\
         defaults: --root /  --boot /scheme/boot  --boot-device /scheme/disk.mmc/0p0  --pkg pkg"
    );
    process::exit(2)
}

fn main() {
    let mut opts = Opts {
        root: PathBuf::from("/"),
        boot: PathBuf::from("/scheme/boot"),
        boot_device: "/scheme/disk.mmc/0p0".into(),
        pkg: "pkg".into(),
        slot: std::env::var("BOOT_SLOT").ok().and_then(|s| slot_char(&s)),
        log: PathBuf::from("/scheme/sys/log"),
        context: PathBuf::from("/scheme/sys/context"),
        no_reboot: false,
    };
    let mut args = std::env::args().skip(1);
    let mut rest = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => opts.root = args.next().unwrap_or_else(|| usage()).into(),
            "--boot" => opts.boot = args.next().unwrap_or_else(|| usage()).into(),
            "--boot-device" => opts.boot_device = args.next().unwrap_or_else(|| usage()),
            "--pkg" => opts.pkg = args.next().unwrap_or_else(|| usage()),
            "--slot" => opts.slot = Some(args.next().and_then(|s| slot_char(&s)).unwrap_or_else(|| usage())),
            "--log" => opts.log = args.next().unwrap_or_else(|| usage()).into(),
            "--context" => opts.context = args.next().unwrap_or_else(|| usage()).into(),
            "--no-reboot" => opts.no_reboot = true,
            "-h" | "--help" => usage(),
            _ => rest.push(a),
        }
    }
    let result = match rest.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["status"] => status(&opts),
        ["check", src] => check(&opts, src),
        ["stage", src] => stage(&opts, src),
        ["try"] => try_boot(&opts),
        ["confirm"] => confirm(&opts),
        ["rollback"] => rollback(&opts),
        _ => usage(),
    };
    if let Err(e) = result {
        eprintln!("sysupdate: {e}");
        process::exit(1);
    }
}

type Res<T> = Result<T, String>;

fn ctx<T>(r: io::Result<T>, what: impl std::fmt::Display) -> Res<T> {
    r.map_err(|e| format!("{what}: {e}"))
}

fn slot_char(s: &str) -> Option<char> {
    match s.trim() {
        "a" => Some('a'),
        "b" => Some('b'),
        _ => None,
    }
}

fn sysupdate_dir(o: &Opts) -> PathBuf {
    o.root.join("var/lib/sysupdate")
}

/// Makes sure the FAT is reachable, starting fatfsd if needed.
fn boot_dir(o: &Opts) -> Res<&Path> {
    if o.boot.join("config.txt").exists() {
        return Ok(&o.boot);
    }
    if let Some(name) = o.boot.strip_prefix("/scheme").ok().and_then(|p| p.to_str()) {
        if !o.boot.exists() {
            eprintln!("sysupdate: starting fatfsd {} {name}", o.boot_device);
            ctx(
                Command::new("fatfsd").arg(&o.boot_device).arg(name).spawn(),
                "fatfsd",
            )?;
            for _ in 0..50 {
                if o.boot.join("config.txt").exists() {
                    return Ok(&o.boot);
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    Err(format!("no config.txt in {}: is the boot partition there?", o.boot.display()))
}

fn read(path: &Path) -> Res<String> {
    ctx(fs::read_to_string(path), path.display())
}

/// The running system version: the root's own file once releases install
/// it (#1518), else the active slot's.
fn running_version(o: &Opts, boot: &Path, slot: char) -> Res<String> {
    let own = o.root.join("usr/lib/redox-rpi/system-version");
    let path = if own.exists() {
        own
    } else {
        boot.join(format!("slots/{slot}/system-version"))
    };
    Ok(read(&path)?.trim().to_string())
}

fn load_system(o: &Opts, src: &str) -> Res<(SystemToml, String)> {
    let text = if src.starts_with("http://") || src.starts_with("https://") {
        let tmp = o.root.join("tmp/sysupdate-system.toml");
        let st = ctx(
            Command::new("curl").args(["-fsSL", "-o"]).arg(&tmp).arg(src).status(),
            "curl",
        )?;
        if !st.success() {
            return Err(format!("could not download {src}"));
        }
        let t = read(&tmp)?;
        let _ = fs::remove_file(&tmp);
        t
    } else {
        read(Path::new(src))?
    };
    let sys = SystemToml::parse(&text).map_err(|e| format!("{src}: {e}"))?;
    Ok((sys, text))
}

fn status(o: &Opts) -> Res<()> {
    let boot = boot_dir(o)?;
    let config = read(&boot.join("config.txt"))?;
    let slot = active_slot(&config)?;
    println!("running: {}", running_version(o, boot, slot)?);
    for s in ['a', 'b'] {
        let v = fs::read_to_string(boot.join(format!("slots/{s}/system-version")))
            .map(|v| v.trim().to_string())
            .unwrap_or_else(|_| "(empty)".into());
        let mark = if s == slot { "  default" } else { "" };
        println!("slot {s}: {v}{mark}");
    }
    if let Ok(t) = fs::read_to_string(boot.join("tryboot.txt")) {
        if let Ok(s) = active_slot(&t) {
            println!("try boot: slot {s} on the next reboot --try");
        }
    }
    let dir = sysupdate_dir(o);
    match fs::read_to_string(dir.join("next/system-version")) {
        Ok(v) => println!("staged: {}", v.trim()),
        Err(_) => println!("staged: nothing"),
    }
    if let Some(v) = read_opt(&dir.join("trying")) {
        println!("trying: {v}, not confirmed yet");
    }
    if let Some(v) = read_opt(&dir.join("prev/system-version")) {
        println!("previous: {v} (sysupdate rollback)");
    }
    if let Ok(t) = fs::read_to_string(dir.join("status")) {
        print!("last: {t}");
    }
    Ok(())
}

fn check(o: &Opts, src: &str) -> Res<()> {
    let (sys, _) = load_system(o, src)?;
    let boot = boot_dir(o)?;
    let slot = active_slot(&read(&boot.join("config.txt"))?)?;
    let running = running_version(o, boot, slot)?;
    if running == sys.version {
        println!("up to date: {running}");
    } else {
        println!("update: {running} -> {}", sys.version);
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path, skip: &[&str]) -> Res<u64> {
    let mut bytes = 0;
    ctx(fs::create_dir_all(to), to.display())?;
    for entry in ctx(fs::read_dir(from), from.display())? {
        let entry = ctx(entry, from.display())?;
        let name = entry.file_name();
        if skip.iter().any(|s| name == *s) {
            continue;
        }
        let src = entry.path();
        let dst = to.join(&name);
        if ctx(entry.file_type(), src.display())?.is_dir() {
            bytes += copy_tree(&src, &dst, &[])?;
        } else {
            bytes += copy_file(&src, &dst)?;
        }
    }
    Ok(bytes)
}

/// Copies a file and reads it back, because the FAT write goes through
/// fatfsd and a short card write must not pass unnoticed.
fn copy_file(src: &Path, dst: &Path) -> Res<u64> {
    let data = ctx(fs::read(src), src.display())?;
    ctx(fs::write(dst, &data), dst.display())?;
    let back = ctx(fs::read(dst), dst.display())?;
    if back != data {
        return Err(format!("{}: read back differs from {}", dst.display(), src.display()));
    }
    Ok(data.len() as u64)
}

fn write_checked(path: &Path, text: &str) -> Res<()> {
    ctx(fs::write(path, text), path.display())?;
    if read(path)? != text {
        return Err(format!("{}: read back differs", path.display()));
    }
    Ok(())
}

fn stage(o: &Opts, src: &str) -> Res<()> {
    let (sys, sys_text) = load_system(o, src)?;
    let boot = boot_dir(o)?.to_path_buf();
    let config = read(&boot.join("config.txt"))?;
    let active = active_slot(&config)?;
    let free = other_slot(active);
    if boot.join("tryboot.txt").exists() {
        return Err("tryboot.txt exists: a try boot is pending or was not confirmed; \
                    finish it first (sysupdate confirm, #1517)"
            .into());
    }
    let dir = sysupdate_dir(o);
    if dir.join("journal").exists() {
        return Err(format!(
            "{}: a swap (sysswap, #1516) is not finished; boot once more",
            dir.join("journal").display()
        ));
    }
    let running = running_version(o, &boot, active)?;
    if running == sys.version {
        println!("up to date: {running}, nothing to stage");
        return Ok(());
    }
    println!("staging {} next to {running}: slot {free} (running from slot {active})", sys.version);

    // 1. The system set in next/root/, a pkg root of its own (the
    // contract with sysswap: tools/sysupdate/README.md). An old next/ goes,
    // also one a fallback left behind.
    let next = dir.join("next");
    if next.exists() {
        ctx(fs::remove_dir_all(&next), next.display())?;
    }
    let new_root = next.join("root");
    let pkgd = new_root.join("etc/pkg.d");
    ctx(fs::create_dir_all(&pkgd), pkgd.display())?;
    match &sys.repository {
        Some(line) => write_checked(&pkgd.join("10_sysupdate"), &format!("{line}\n"))?,
        None => {
            copy_tree(&o.root.join("etc/pkg.d"), &pkgd, &[])?;
        }
    }
    let names: Vec<&str> = sys.packages.keys().map(String::as_str).collect();
    println!("pkg --root {} install {}", new_root.display(), names.join(" "));
    let st = ctx(
        Command::new(&o.pkg)
            .arg("--root")
            .arg(&new_root)
            .args(["--yes", "install"])
            .args(&names)
            .status(),
        &o.pkg,
    )?;
    if !st.success() {
        let _ = fs::remove_dir_all(&next);
        return Err(format!("pkg install into {} failed ({st})", new_root.display()));
    }
    let installed = installed_hashes(&read(&new_root.join("etc/pkg/packages.toml"))?);
    let bad = hash_mismatches(&sys.packages, &installed);
    if !bad.is_empty() {
        let _ = fs::remove_dir_all(&next);
        return Err(format!(
            "the repository does not have {}'s packages:\n  {}",
            sys.version,
            bad.join("\n  ")
        ));
    }
    let extra = outside_set(&sys.packages, &installed);
    if !extra.is_empty() {
        let _ = fs::remove_dir_all(&next);
        return Err(format!(
            "the system set of {} is not closed: it needs {}, which system.toml does not name",
            sys.version,
            extra.join(", ")
        ));
    }
    for f in ["usr/lib/boot/rpi/kernel8.img", "usr/lib/boot/initfs"] {
        if !new_root.join(f).is_file() {
            let _ = fs::remove_dir_all(&next);
            return Err(format!("the staged system has no {f}"));
        }
    }
    write_checked(&next.join("system.toml"), &sys_text)?;
    let lists = match set_lists(&o.root, &new_root, &names) {
        Ok(l) => l,
        Err(e) => {
            let _ = fs::remove_dir_all(&next);
            return Err(e);
        }
    };
    write_checked(&next.join("files"), &lines(&lists.files))?;
    write_checked(&next.join("absent"), &lines(&lists.absent))?;
    println!(
        "set: {} files change, {} of them go away, {} stay as they are",
        lists.files.len(),
        lists.absent.len(),
        lists.same.len()
    );

    // 2. The free slot. Its system-version goes first and comes back last,
    // so a slot cut short by a power loss never claims a version.
    let from = boot.join(format!("slots/{active}"));
    let to = boot.join(format!("slots/{free}"));
    ctx(fs::create_dir_all(&to), to.display())?;
    let version_file = to.join("system-version");
    if version_file.exists() {
        ctx(fs::remove_file(&version_file), version_file.display())?;
    }
    let mut bytes = copy_tree(&from, &to, SLOT_OWN_FILES)?;
    // A boot file the new set does not change was left out of next/root:
    // the running root has the same one.
    let boot_file = |p: &str| {
        let staged = new_root.join(p);
        if staged.exists() {
            staged
        } else {
            o.root.join(p)
        }
    };
    bytes += copy_file(&boot_file("usr/lib/boot/rpi/kernel8.img"), &to.join("kernel8.img"))?;
    bytes += copy_file(&boot_file("usr/lib/boot/initfs"), &to.join("initramfs"))?;
    write_checked(
        &to.join("cmdline.txt"),
        &staged_cmdline(&read(&from.join("cmdline.txt"))?, free, &sys.version),
    )?;
    write_checked(&version_file, &format!("{}\n", sys.version))?;
    println!("slot {free}: {} written ({} KiB)", sys.version, bytes / 1024);

    // 3. tryboot.txt, read by the firmware only after reboot --try.
    write_checked(&boot.join("tryboot.txt"), &tryboot_config(&config, free))?;

    // 4. Done: sysswap (#1516) takes next/ only with this file.
    write_checked(&next.join("system-version"), &format!("{}\n", sys.version))?;
    println!("staged {}: start it once with `sysupdate try`", sys.version);
    Ok(())
}

fn lines(paths: &[String]) -> String {
    paths.iter().map(|p| format!("{p}\n")).collect()
}

/// Paths of the set in a root: each package's files from its
/// var/lib/packages/<name>.pkgar_head (with blake3 and mode), plus its
/// var/lib/packages/<name>.* files themselves (with their bytes).
fn set_paths(root: &Path, names: &[&str]) -> Res<SetPaths> {
    let mut out = SetPaths::new();
    let dir = root.join("var/lib/packages");
    let entries = match fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    for entry in entries {
        let entry = ctx(entry, dir.display())?;
        let file = entry.file_name().to_string_lossy().into_owned();
        let Some((name, _)) = file.split_once('.') else { continue };
        if !names.contains(&name) {
            continue;
        }
        let bytes = ctx(fs::read(entry.path()), entry.path().display())?;
        if file.ends_with(".pkgar_head") {
            let entries =
                pkgar_head_entries(&bytes).map_err(|e| format!("{}: {e}", entry.path().display()))?;
            out.extend(entries);
        }
        out.insert(format!("var/lib/packages/{file}"), bytes);
    }
    Ok(out)
}

/// The lists for next/files and next/absent: the new set's paths in
/// next/root, the old set's in the running root. Files that do not change
/// are removed from next/root: they need not move, and the swap gets
/// shorter (#1516).
fn set_lists(root: &Path, new_root: &Path, names: &[&str]) -> Res<SwapLists> {
    let new = set_paths(new_root, names)?;
    for name in names {
        if !new.contains_key(&format!("var/lib/packages/{name}.pkgar_head")) {
            return Err(format!("the staged system has no file list for {name}"));
        }
    }
    let old = set_paths(root, names)?;
    let lists = swap_lists(&new, &old);
    for p in &lists.same {
        let path = new_root.join(p);
        if fs::symlink_metadata(&path).is_ok() {
            ctx(fs::remove_file(&path), path.display())?;
        }
    }
    Ok(lists)
}

/// A file's first line, trimmed; None without the file or with an empty one.
fn read_opt(path: &Path) -> Option<String> {
    let t = fs::read_to_string(path).ok()?;
    let l = t.lines().next()?.trim().to_string();
    (!l.is_empty()).then_some(l)
}

fn remove_opt(path: &Path) -> Res<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// The outcome of the last try, for `status`; printed too.
fn set_status(o: &Opts, text: &str) -> Res<()> {
    println!("sysupdate: {text}");
    write_checked(&sysupdate_dir(o).join("status"), &format!("{text}\n"))
}

fn restart(o: &Opts, args: &[&str]) -> Res<()> {
    if o.no_reboot {
        println!("sysupdate: (--no-reboot) would run: reboot {}", args.join(" "));
        return Ok(());
    }
    let st = ctx(Command::new("reboot").args(args).status(), "reboot")?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("reboot {} failed ({st})", args.join(" ")))
    }
}

/// Writes config.txt padded to whole sectors. When it already has that
/// size, in place: the switch changes one byte, so one sector, the only
/// write that changes the default slot.
fn write_config(boot: &Path, text: &str) -> Res<()> {
    let text = pad_config(text);
    let path = boot.join("config.txt");
    let size = ctx(fs::metadata(&path), path.display())?.len();
    if size == text.len() as u64 {
        let mut f = ctx(OpenOptions::new().write(true).open(&path), path.display())?;
        ctx(f.write_all(text.as_bytes()), path.display())?;
        ctx(f.sync_all(), path.display())?;
    } else {
        ctx(fs::write(&path, &text), path.display())?;
    }
    if read(&path)? != text {
        return Err(format!("{}: read back differs", path.display()));
    }
    Ok(())
}

/// `sysupdate try`: start the staged slot once.
fn try_boot(o: &Opts) -> Res<()> {
    let dir = sysupdate_dir(o);
    let version = read_opt(&dir.join("next/system-version")).ok_or("nothing staged: run sysupdate stage first")?;
    let boot = boot_dir(o)?;
    let tryboot = read(&boot.join("tryboot.txt")).map_err(|_| "no tryboot.txt: stage again")?;
    let slot = active_slot(&tryboot)?;
    let slot_version = read_opt(&boot.join(format!("slots/{slot}/system-version")));
    if slot_version.as_deref() != Some(version.as_str()) {
        return Err(format!("slot {slot} does not hold the staged {version}: stage again"));
    }
    write_checked(&dir.join("trying"), &format!("{version}\n"))?;
    remove_opt(&dir.join("try-failed"))?;
    println!("sysupdate: trying {version} from slot {slot} once; it becomes the default only after a good boot");
    if let Err(e) = restart(o, &["--try"]) {
        let _ = fs::remove_file(dir.join("trying"));
        return Err(e);
    }
    Ok(())
}

/// Is this a good boot? Err with the reason when not.
fn health(o: &Opts) -> Result<(), String> {
    if std::env::var_os("SYSUPDATE_TEST_FAIL").is_some() {
        return Err("forced by SYSUPDATE_TEST_FAIL (tests only)".into());
    }
    if !o.root.join("usr/lib/init.d").is_dir() {
        return Err("the root file system is not there".into());
    }
    match Command::new(&o.pkg).arg("--version").output() {
        Ok(out) if out.status.success() => {}
        Ok(out) => return Err(format!("pkg does not run ({})", out.status)),
        Err(e) => return Err(format!("pkg does not start: {e}")),
    }
    let procs = fs::read_to_string(&o.context).map_err(|e| format!("{}: {e}", o.context.display()))?;
    if !procs.contains("getty") {
        return Err("no getty runs: there is no login".into());
    }
    let log = fs::read_to_string(&o.log).unwrap_or_default();
    if let Some(line) = panic_lines(&log).first() {
        return Err(format!("this boot's log has a panic: {line}"));
    }
    Ok(())
}

/// `sysupdate confirm`, at the end of every boot.
fn confirm(o: &Opts) -> Res<()> {
    let dir = sysupdate_dir(o);
    let trying = read_opt(&dir.join("trying"));
    // Without a pending try, a normal boot: leave the FAT alone.
    if trying.is_none() {
        return Ok(());
    }
    let boot = boot_dir(o)?.to_path_buf();
    let config = read(&boot.join("config.txt"))?;
    let default = active_slot(&config)?;
    let root_version = read_opt(&o.root.join("usr/lib/redox-rpi/system-version"));
    match confirm_action(default, o.slot, trying.as_deref(), root_version.as_deref()) {
        Confirm::Nothing => Ok(()),
        Confirm::Check { version } => {
            // Tests only: a system that hangs before its confirm. bootwatch
            // then stops feeding and the watchdog resets (#1513).
            if std::env::var("SYSUPDATE_TEST_FAIL").is_ok_and(|v| v == "hang") {
                println!("sysupdate: hanging before the confirm (SYSUPDATE_TEST_FAIL=hang, tests only)");
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            }
            let running = o.slot.unwrap_or(default);
            match health(o) {
                Ok(()) => commit(o, &boot, &config, running, &version),
                Err(reason) => failed(o, &version, &reason),
            }
        }
        Confirm::NotSwapped { version, root } => {
            failed(o, &version, &format!("the root is at {root}, not {version}: the swap did not happen"))
        }
        Confirm::FellBack { version } => {
            let reason = read_opt(&dir.join("try-failed"))
                .unwrap_or_else(|| "no confirm: a hang, a panic or a power cut during the try boot".into());
            let running = root_version.unwrap_or_else(|| "unknown".into());
            set_status(o, &format!("the try of {version} failed: {reason}; running {running} from slot {default}"))?;
            remove_opt(&boot.join("tryboot.txt"))?;
            remove_opt(&dir.join("trying"))?;
            remove_opt(&dir.join("try-failed"))
        }
    }
}

fn commit(o: &Opts, boot: &Path, config: &str, running: char, version: &str) -> Res<()> {
    let dir = sysupdate_dir(o);
    write_config(boot, &switch_config(config, running))?;
    remove_opt(&boot.join("tryboot.txt"))?;
    remove_opt(&dir.join("trying"))?;
    remove_opt(&dir.join("try-failed"))?;
    let old = read_opt(&dir.join("prev/system-version")).unwrap_or_else(|| "the old system".into());
    let mut text = format!(
        "confirmed {version} on slot {running}; {old} stays in slot {} and prev/ for sysupdate rollback",
        other_slot(running)
    );
    // The other packages should follow the new release, so they match its
    // relibc. That is `pkg update`, when the user starts it: at boot it
    // would download unasked, from whatever /etc/pkg.d names.
    let installed = installed_hashes(&fs::read_to_string(o.root.join("etc/pkg/packages.toml")).unwrap_or_default());
    if !user_packages(&installed).is_empty() {
        text.push_str("; run `pkg update` to bring the other packages to this release");
    }
    set_status(o, &text)
}

fn failed(o: &Opts, version: &str, reason: &str) -> Res<()> {
    write_checked(&sysupdate_dir(o).join("try-failed"), &format!("{reason}\n"))?;
    println!("sysupdate: the try of {version} failed: {reason}; restarting into the old system");
    restart(o, &[])
}

/// `sysupdate rollback`: the previous system becomes the default again.
fn rollback(o: &Opts) -> Res<()> {
    let dir = sysupdate_dir(o);
    if dir.join("trying").exists() {
        return Err("a try is pending: let it finish first".into());
    }
    let prev = read_opt(&dir.join("prev/system-version")).ok_or("no previous system in prev/")?;
    let boot = boot_dir(o)?.to_path_buf();
    let config = read(&boot.join("config.txt"))?;
    let default = active_slot(&config)?;
    if let Some(s) = o.slot.filter(|s| *s != default) {
        return Err(format!("running from slot {s}, not the default slot {default}"));
    }
    let old = other_slot(default);
    if read_opt(&boot.join(format!("slots/{old}/system-version"))).as_deref() != Some(prev.as_str()) {
        return Err(format!("slot {old} no longer holds {prev}"));
    }
    write_config(&boot, &switch_config(&config, old))?;
    set_status(o, &format!("rollback to {prev}: slot {old} is the default again; the next boot moves the root back"))?;
    restart(o, &[])
}
