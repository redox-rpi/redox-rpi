//! Parts of `testpkg` and `svc` (redox-rpi #1344): packages of an open pull
//! request on a standard image, and services started without a reboot.
//! For tests only, and only for root.

pub mod channel;
pub mod http;
pub mod installed;
pub mod process;
pub mod service;

/// Both programs change the system for everyone, so they stop early for a
/// normal user. This is a clear message, not the protection: that is in the
/// file permissions and in the namespace, which these programs do not widen.
pub fn need_root() -> Result<(), String> {
    // SAFETY: geteuid has no arguments and cannot fail.
    match unsafe { libc::geteuid() } {
        0 => Ok(()),
        _ => Err("only root may do this".into()),
    }
}
