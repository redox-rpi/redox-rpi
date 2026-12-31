//! Login records in the user accounting database, through relibc's
//! `<utmpx.h>` (redox-rpi #1719). The same file is in init, getty and
//! userutils' login; the struct must match relibc's `struct utmpx`.

#![allow(dead_code)]

use std::ffi::{c_char, c_int, c_short};
use std::time::{SystemTime, UNIX_EPOCH};

pub const BOOT_TIME: c_short = 2;
pub const LOGIN_PROCESS: c_short = 6;
pub const USER_PROCESS: c_short = 7;
pub const DEAD_PROCESS: c_short = 8;

/// The database init empties at boot and getty and login write.
pub const PATH: &str = "/var/run/utmp";

#[repr(C)]
struct Timeval {
    tv_sec: i64,
    // suseconds_t is an int on Redox.
    tv_usec: c_int,
}

#[repr(C)]
struct Utmpx {
    ut_type: c_short,
    ut_pid: c_int,
    ut_line: [c_char; 32],
    ut_id: [c_char; 4],
    ut_user: [c_char; 32],
    ut_host: [c_char; 256],
    ut_exit: [c_short; 2],
    ut_session: c_int,
    ut_tv: Timeval,
    ut_addr_v6: [c_int; 4],
    reserved: [c_char; 20],
}

unsafe extern "C" {
    fn pututxline(ut: *const Utmpx) -> *mut Utmpx;
    fn endutxent();
}

fn copy(dst: &mut [c_char], src: &str) {
    for (d, s) in dst.iter_mut().zip(src.bytes()) {
        *d = s as c_char;
    }
}

/// The line of a terminal path, as `ut_line` holds it: `/scheme/pty/3`
/// gives `pty/3`.
pub fn line_of(tty: &str) -> &str {
    tty.strip_prefix("/scheme/")
        .or_else(|| tty.strip_prefix("/dev/"))
        .unwrap_or(tty)
}

/// Write a record for `tty`; `ut_id` is the end of its line, so getty's and
/// login's records of one terminal replace each other. Returns false if
/// the database could not be written.
pub fn write(kind: c_short, pid: u32, tty: &str, user: &str) -> bool {
    // SAFETY: Utmpx is plain data; all zeroes is a valid record.
    let mut ut: Utmpx = unsafe { std::mem::zeroed() };
    ut.ut_type = kind;
    ut.ut_pid = pid as c_int;
    let line = line_of(tty);
    copy(&mut ut.ut_line, line);
    copy(&mut ut.ut_id, &line[line.len().saturating_sub(4)..]);
    copy(&mut ut.ut_user, user);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    ut.ut_tv.tv_sec = now.as_secs() as i64;
    ut.ut_tv.tv_usec = now.subsec_micros() as c_int;
    // SAFETY: ut is a valid record that lives across the call.
    let ok = unsafe { !pututxline(&ut).is_null() };
    unsafe { endutxent() };
    ok
}

/// Empty the database and write the boot record (init, once per boot).
pub fn boot() -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(PATH)?;
    // As on Linux: line "~", id "~~", user "reboot".
    if write(BOOT_TIME, 0, "~~", "reboot") {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
