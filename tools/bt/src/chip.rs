//! Starts the chip: power, the UART's clock, reset and firmware.

use std::fs;
use std::io;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::hci::*;

pub fn spec_name(version: u8) -> &'static str {
    match version {
        6 => "4.0",
        7 => "4.1",
        8 => "4.2",
        9 => "5.0",
        10 => "5.1",
        11 => "5.2",
        12 => "5.3",
        13 => "5.4",
        _ => "?",
    }
}

/// The firmware build and one line about the version; the firmware build is in the low 12 bits of
/// the HCI revision (0 while the chip runs from ROM), as Linux's btbcm
/// prints it.
pub fn version(hci: &mut Hci) -> io::Result<(u16, String)> {
    local_version(hci).map(|(build, _, line)| (build, line))
}

/// The chip's name for its firmware file, from the subversion of Read Local
/// Version in ROM (Linux's `bcm_uart_subver_table`).
pub fn chip_name(subversion: u16) -> Option<&'static str> {
    match subversion {
        0x6119 => Some("BCM4345C0"), // Pi 3B+ (CYW43455)
        0x6606 => Some("BCM4345C5"), // Pi 400 (CYW43456)
        _ => None,
    }
}

/// The rates [`up`] tries after the firmware has started, fastest first
/// (redox-rpi #1497 step 1). The mini UART divides the core clock by
/// 8 × (divider + 1), so these come within 0.3 % at 250 and 500 MHz.
pub const FAST_BAUDS: &[u32] = &[921_600, 460_800];

/// The mini UART's baud rate now, as the driver set it.
pub fn baud() -> Option<u32> {
    fs::read_to_string(BAUD).ok()?.trim().parse().ok()
}

/// What [`set_speed`] did.
#[derive(Debug, PartialEq)]
pub enum Speed {
    /// Both sides run at this rate (the one the divider gives).
    Changed(u32),
    /// The chip answered the command with this status and kept its rate.
    Refused(u8),
}

/// The parameters of Update UART Baud Rate for `baud`.
pub fn baud_params(baud: u32) -> [u8; 6] {
    let b = baud.to_le_bytes();
    [0, 0, b[0], b[1], b[2], b[3]]
}

/// Switches the chip, then the mini UART, to `baud`, and checks that the
/// chip answers at the new rate. An error means the two sides may be at
/// different rates now: only a new start of the chip helps then.
pub fn set_speed(hci: &mut Hci, rate: u32) -> io::Result<Speed> {
    let ret = hci.command_timeout(UPDATE_UART_BAUD, &baud_params(rate), COMMAND_TIMEOUT)?;
    if let Some(&status) = ret.first().filter(|&&s| s != 0) {
        return Ok(Speed::Refused(status));
    }
    // The chip changes its rate after it has answered (Linux waits for the
    // answer, then sets the host side).
    sleep(Duration::from_millis(10));
    fs::write(BAUD, rate.to_string())?;
    sleep(Duration::from_millis(10));
    hci.drain();
    for _ in 0..3 {
        local_version(hci)?;
    }
    Ok(Speed::Changed(baud().unwrap_or(rate)))
}

/// Firmware build, subversion and the line of [`version`].
fn local_version(hci: &mut Hci) -> io::Result<(u16, u16, String)> {
    let v = hci.command(READ_LOCAL_VERSION, &[])?;
    if v.len() < 8 {
        return Err(error(format!("short version answer: {}", hex(&v))));
    }
    let revision = u16::from_le_bytes([v[1], v[2]]);
    let manufacturer = u16::from_le_bytes([v[4], v[5]]);
    let subversion = u16::from_le_bytes([v[6], v[7]]);
    let line = format!(
        "version: Bluetooth {} (HCI {}, LMP {}), manufacturer {manufacturer}{}, subversion {subversion:04x}, firmware build {}",
        spec_name(v[0]),
        v[0],
        v[3],
        if manufacturer == 15 { " (Broadcom)" } else { "" },
        revision & 0x0fff
    );
    Ok((revision & 0x0fff, subversion, line))
}

/// Switches the chip off and on, if this board lets us.
pub fn power_cycle(say: Say) {
    if fs::metadata(POWER).is_err() {
        say(&format!("power: no {POWER} (not a Pi 3B+?), leaving it as it is"));
        return;
    }
    // The chip starts only with the Wi-Fi half powered too (WL_ON), as Linux
    // does at boot: Pi test #109 step 7. Steps 10 and 11: `bt up` without
    // it got no answer, the same commands after `bt diag` (which switches
    // WL_ON on) did.
    match fs::read_to_string(WL_POWER).as_deref().map(str::trim) {
        Ok("1") => {}
        Ok(was) => match fs::write(WL_POWER, "1") {
            Ok(()) => {
                sleep(Duration::from_millis(200));
                say(&format!("power: wifi_power was {was}, switched on"));
            }
            Err(err) => say(&format!("power: wifi_power was {was}, cannot switch it on ({err}), going on")),
        },
        Err(err) => say(&format!("power: no {WL_POWER} ({err}), going on")),
    }
    let result = fs::write(POWER, "0").and_then(|()| {
        sleep(Duration::from_millis(50));
        // Setting the flow control empties both FIFOs: a command sent while
        // the chip was off still waits there for CTS, and would reach the
        // chip as it starts and put it out of step (Pi test 1121).
        let flow = fs::read_to_string(FLOW).unwrap_or_default();
        fs::write(FLOW, flow.trim())?;
        // After power-on the chip talks at its start rate again.
        fs::write(BAUD, START_BAUD.to_string())?;
        fs::write(POWER, "1")
    });
    match result {
        Ok(()) => {
            // The chip needs a moment before it answers on the UART: a
            // Reset 200 ms after power-on came back garbled, one about a
            // second later was right (Pi test #109 step 10).
            sleep(POWER_ON_WAIT);
            say("power: cycled");
        }
        Err(err) => say(&format!("power: cannot switch it ({err}), going on")),
    }
}

/// Tells the driver the core clock, which the baud rate depends on: the one
/// the firmware measures, else the one it reports. Pi test #109 step 8: the
/// chip answered at the divider for 400 MHz while the firmware reported
/// 250 MHz. A rate written to `/scheme/btuart/clock` by hand stays; the
/// driver ignores `firmware` rates then.
pub fn update_clock(say: Say) {
    let (core, from) = match measured_core() {
        Some(hz) => (Some(hz), "measures"),
        None => (reported_core(), "reports"),
    };
    if let Some(core) = &core {
        fs::write(CLOCK, format!("firmware {core}")).ok();
    }
    let clock = fs::read_to_string(CLOCK).unwrap_or_default();
    let mut lines = clock.lines();
    let (hz, by) = (lines.next().unwrap_or("?"), lines.next().unwrap_or("?"));
    let baud = fs::read_to_string("/scheme/btuart/baud").unwrap_or_default();
    let flow = fs::read_to_string(FLOW).unwrap_or_default();
    say(&format!(
        "uart: core clock {hz} Hz set by {by} (firmware {from} {}), {} baud, flow {}",
        core.as_deref().unwrap_or("?"),
        baud.trim(),
        flow.trim()
    ));
}

/// Loads the firmware: Download Minidriver, then the file's records (each
/// an HCI command, mostly Write RAM), the last being Launch RAM, after
/// which the chip restarts from RAM.
pub fn load_firmware(hci: &mut Hci, path: &str, say: Say) -> io::Result<()> {
    let image = fs::read(path).map_err(|err| error(format!("{path}: {err}")))?;
    hci.command(DOWNLOAD_MINIDRIVER, &[])?;
    sleep(Duration::from_millis(50));
    let (mut at, mut records) = (0, 0);
    let started = Instant::now();
    while at + 3 <= image.len() {
        let opcode = u16::from_le_bytes([image[at], image[at + 1]]);
        let len = image[at + 2] as usize;
        let params = image.get(at + 3..at + 3 + len).ok_or_else(|| error(format!("{path}: cut off at byte {at}")))?;
        if opcode == LAUNCH_RAM {
            // The chip may restart before it answers.
            let _ = hci.command_timeout(opcode, params, Duration::from_millis(500));
        } else {
            hci.command(opcode, params)?;
        }
        records += 1;
        at += 3 + len;
    }
    say(&format!("firmware: {path}, {records} records in {} ms", started.elapsed().as_millis()));
    sleep(Duration::from_millis(250));
    hci.drain();
    Ok(())
}

/// Power cycle and HCI Reset, up to three times. A chip that once got a
/// garbled byte takes the next commands apart at the wrong place; only a new
/// start helps it (Pi test 1121: Hardware Error for every later Reset).
pub fn start(say: Say) -> io::Result<Hci> {
    let mut attempt = 1;
    loop {
        power_cycle(say);
        update_clock(say);
        let mut hci = Hci::open(say)?;
        match hci.command(RESET, &[]) {
            Ok(_) => {
                say(&format!("reset: answered on try {attempt}"));
                return Ok(hci);
            }
            Err(err) if attempt == 1 => {
                say(&format!("reset: try {attempt}: {err}"));
                if let Some(hci) = reset_fast(hci, say) {
                    return Ok(hci);
                }
            }
            Err(err) if attempt < 3 => say(&format!("reset: try {attempt}: {err}, again")),
            Err(err) => return Err(err),
        }
        attempt += 1;
    }
}

/// A chip that still runs at a fast rate: BT_ON alone does not reset the
/// 3B+ chip while WL_ON stays on (Pi test 1279), so it keeps the firmware
/// and the rate of its last start. Reset at each fast rate; the one that
/// answers is set back to the start rate.
fn reset_fast(mut hci: Hci, say: Say) -> Option<Hci> {
    for &rate in FAST_BAUDS {
        fs::write(BAUD, rate.to_string()).ok()?;
        sleep(Duration::from_millis(10));
        hci.drain();
        if hci.command_timeout(RESET, &[], Duration::from_millis(500)).is_ok() {
            say(&format!("reset: the chip still ran at {rate} baud"));
            if let Ok(Speed::Changed(_)) = set_speed(&mut hci, START_BAUD) {
                return Some(hci);
            }
            break;
        }
    }
    fs::write(BAUD, START_BAUD.to_string()).ok();
    None
}

/// The chip of the board, from the firmware's revision code: for a chip in
/// autobaud mode, which does not say its version.
pub fn board_chip() -> Option<&'static str> {
    let board = fs::read_to_string(BOARD).ok()?;
    let revision = board.lines().find_map(|l| l.strip_prefix("revision 0x"))?;
    board_chip_of(u32::from_str_radix(revision.trim(), 16).ok()?)
}

/// New-style revision codes (bit 23) by board type (bits 4 to 11).
pub fn board_chip_of(revision: u32) -> Option<&'static str> {
    if revision & (1 << 23) == 0 {
        return None;
    }
    match (revision >> 4) & 0xff {
        0x0d => Some("BCM4345C0"), // Pi 3B+
        0x13 => Some("BCM4345C5"), // Pi 400
        _ => None,
    }
}

/// Power cycle, reset, load the firmware, reset, then the fastest of
/// [`FAST_BAUDS`] that works. Returns the chip, ready for use, and its
/// firmware build.
pub fn up(say: Say) -> io::Result<(Hci, u16)> {
    up_at(say, FAST_BAUDS)
}

/// [`up`] with the rates to try, fastest first; none keeps the start rate.
/// A rate that fails starts the chip again and tries the next one; a rate
/// the chip refuses keeps the start rate (the command is not there).
pub fn up_at(say: Say, bauds: &[u32]) -> io::Result<(Hci, u16)> {
    let (mut hci, build) = up_slow(say)?;
    for (i, &want) in bauds.iter().enumerate() {
        match set_speed(&mut hci, want) {
            Ok(Speed::Changed(got)) => {
                say(&format!("uart: {got} baud (asked for {want})"));
                return Ok((hci, build));
            }
            Ok(Speed::Refused(status)) => {
                say(&format!("uart: the chip refused {want} baud (status {status:02x}), staying at {START_BAUD}"));
                return Ok((hci, build));
            }
            Err(err) => {
                say(&format!("uart: {want} baud failed ({err}), starting the chip again"));
                drop(hci);
                return up_at(say, &bauds[i + 1..]);
            }
        }
    }
    // Without a power cycle (no bt_power) the chip may still run at a rate
    // of an earlier start: back to the start rate then.
    if baud().is_some_and(|b| b.abs_diff(START_BAUD) > START_BAUD / 50) {
        match set_speed(&mut hci, START_BAUD) {
            Ok(Speed::Changed(_)) => {}
            Ok(Speed::Refused(status)) => say(&format!("uart: the chip refused {START_BAUD} baud (status {status:02x})")),
            Err(err) => return Err(err),
        }
    }
    say(&format!("uart: {} baud", baud().unwrap_or(START_BAUD)));
    Ok((hci, build))
}

/// Power cycle, reset, load the firmware, reset, all at the start rate.
fn up_slow(say: Say) -> io::Result<(Hci, u16)> {
    let mut hci = start(say)?;
    let (before, subversion, line) = match local_version(&mut hci) {
        Ok(version) => version,
        // A chip in autobaud mode takes Reset and the firmware download,
        // but not Read Local Version until its firmware runs (Linux:
        // brcm,requires-autobaud-mode; Pi tests 1276 and 1280 on the Pi 400).
        Err(err) => {
            let name = board_chip().ok_or(err)?;
            say(&format!("version: no answer (autobaud mode?), loading the board's {name}"));
            load_firmware(&mut hci, &format!("{FIRMWARE_DIR}/{name}.hcd"), say)?;
            return finish(hci, say);
        }
    };
    say(&line);
    if before != 0 {
        say(&format!("firmware: already running build {before}, loading it again"));
    }
    // The subversion names the chip only while it runs from ROM. A chip
    // that runs a firmware already (no power control) keeps it, rather than
    // getting the file of another chip.
    match chip_name(subversion) {
        Some(name) => load_firmware(&mut hci, &format!("{FIRMWARE_DIR}/{name}.hcd"), say)?,
        None if before != 0 => say(&format!("firmware: subversion {subversion:04x} not known, keeping the running build")),
        None => return Err(error(format!("unknown chip (subversion {subversion:04x}): no firmware file for it"))),
    }
    finish(hci, say)
}

/// Reset after the firmware download, and its build.
fn finish(mut hci: Hci, say: Say) -> io::Result<(Hci, u16)> {
    hci.command(RESET, &[])?;
    let (build, line) = version(&mut hci)?;
    say(&line);
    if build == 0 {
        return Err(error("firmware build still 0 after loading".into()));
    }
    Ok((hci, build))
}

/// Switches the Bluetooth half off, if this board lets us. WL_ON stays: the
/// Wi-Fi driver may be using it.
pub fn power_off() {
    fs::write(POWER, "0").ok();
}

/// Switches the chip off at the start rate: BT_ON alone does not reset it
/// (Pi test 1279), so the next start finds it at the rate it was left at.
/// `answers` says whether the chip can still take a command; one that lost
/// its power is fresh at the start rate and must get nothing at the fast one.
pub fn power_down(answers: bool, say: Say) {
    if answers && baud().is_some_and(|b| b.abs_diff(START_BAUD) > START_BAUD / 50) {
        match Hci::open(say).and_then(|mut hci| set_speed(&mut hci, START_BAUD)) {
            Ok(Speed::Changed(_)) => {}
            Ok(Speed::Refused(status)) => say(&format!("uart: the chip refused {START_BAUD} baud (status {status:02x})")),
            Err(err) => say(&format!("uart: back to {START_BAUD} baud failed ({err})")),
        }
    }
    fs::write(BAUD, START_BAUD.to_string()).ok();
    power_off();
}

/// The core clock the firmware reports now, in Hz (`clocks`).
pub fn reported_core() -> Option<String> {
    fs::read_to_string(CLOCKS)
        .ok()
        .and_then(|text| text.lines().find_map(|l| l.strip_prefix("core ")?.split_whitespace().next().map(str::to_owned)))
}

/// The core clock the firmware measures now, in Hz (`core_clock`).
pub fn measured_core() -> Option<String> {
    fs::read_to_string(CORE_CLOCK).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn board_chips() {
        use super::board_chip_of;
        assert_eq!(board_chip_of(0x00a020d3), Some("BCM4345C0")); // 3B+
        assert_eq!(board_chip_of(0x00c03130), Some("BCM4345C5")); // Pi 400
        assert_eq!(board_chip_of(0x00a02082), None); // 3B
        assert_eq!(board_chip_of(0x0000000e), None); // old style
    }

    use super::*;

    #[test]
    fn update_baud_parameters() {
        assert_eq!(baud_params(921_600), [0, 0, 0x00, 0x10, 0x0e, 0x00]);
        assert_eq!(baud_params(115_200), [0, 0, 0x00, 0xc2, 0x01, 0x00]);
    }

    #[test]
    fn chip_names() {
        assert_eq!(chip_name(0x6119), Some("BCM4345C0"));
        assert_eq!(chip_name(0x6606), Some("BCM4345C5"));
        assert_eq!(chip_name(0x410c), None);
    }
}
