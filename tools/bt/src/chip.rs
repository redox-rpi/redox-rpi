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
        0x410c => Some("BCM43430B0"), // Pi Zero 2 W (CYW43436, #1329)
        // Pi 3B and Zero W; also the lab Zero 2 W (Pi test 1293), whose
        // board takes Synaptics' file for it (see firmware_name).
        0x2209 => Some("BCM43430A1"),
        // CYW43439. Zero 2 W boards whose Wi-Fi takes the 43436s files (the
        // lab Zero: chip 0xa9a6 rev 1) may answer with this one (#1329).
        0x2310 => Some("BCM4343A2"),
        _ => None,
    }
}

/// The firmware file (without `.hcd`): the chip's name from the
/// subversion, else the board's chip. On the Zero 2 W, Raspberry Pi OS
/// links `BCM43430A1.raspberrypi,model-zero-2-w.hcd` to Synaptics'
/// `SYN43430A1.hcd`, and Linux takes that board file first. The lab Zero
/// answers 0x2209 and did not answer Reset after BCM43430B0 (Pi test 1293,
/// #1329). Its B0 link names `SYN43430B0.hcd`, the same bytes as
/// `BCM43430B0.hcd`.
pub fn firmware_name(subversion: u16, board_type: Option<u32>) -> Option<&'static str> {
    let name = chip_name(subversion).or_else(|| board_type.and_then(chip_of_type))?;
    Some(match (name, board_type) {
        ("BCM43430A1", Some(ZERO_2W)) => "SYN43430A1",
        _ => name,
    })
}

/// A power line of the chip: BT_ON or WL_ON. The Pi 3B+ and the Pi 400 have
/// both on the firmware's GPIO expander (`rpi-firmwared`'s `bt_power` and
/// `wifi_power`). The Pi Zero 2 W has them on SoC pins, BT_ON on GPIO 42
/// (`shutdown-gpios` of the bluetooth node in Linux's
/// bcm2710-rpi-zero-2-w devicetree) and WL_ON on GPIO 41 (`wifi_pwrseq`),
/// switched through `bcm2835-gpiod` (#1329).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Firmware(&'static str),
    Gpio(u32),
}

impl Line {
    /// BT_ON of this board.
    pub fn bt_on() -> Line {
        if board_type() == Some(ZERO_2W) { Line::Gpio(42) } else { Line::Firmware(POWER) }
    }

    /// WL_ON of this board.
    pub fn wl_on() -> Line {
        if board_type() == Some(ZERO_2W) { Line::Gpio(41) } else { Line::Firmware(WL_POWER) }
    }

    /// The file that holds the level.
    pub fn path(self) -> String {
        match self {
            Line::Firmware(path) => path.to_string(),
            Line::Gpio(pin) => format!("/scheme/gpio/{pin}/value"),
        }
    }

    /// Whether this board lets us switch it.
    pub fn exists(self) -> bool {
        fs::metadata(self.path()).is_ok()
    }

    /// The level, `0` or `1`.
    pub fn get(self) -> io::Result<String> {
        fs::read_to_string(self.path()).map(|s| s.trim().to_string())
    }

    /// Sets the level. A GPIO gets its level first and becomes an output
    /// after, so it shows no short pulse of the old level.
    pub fn set(self, on: bool) -> io::Result<()> {
        let level = if on { "1" } else { "0" };
        fs::write(self.path(), level)?;
        if let Line::Gpio(pin) = self {
            let mode = format!("/scheme/gpio/{pin}/mode");
            if fs::read_to_string(&mode).map(|m| m.trim() != "out").unwrap_or(true) {
                fs::write(mode, "out")?;
            }
        }
        Ok(())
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
    let (bt_on, wl_on) = (Line::bt_on(), Line::wl_on());
    if !bt_on.exists() {
        say(&format!("power: no {} (not a Pi 3B+, Pi 400 or Zero 2 W?), leaving it as it is", bt_on.path()));
        return;
    }
    // The chip starts only with the Wi-Fi half powered too (WL_ON), as Linux
    // does at boot: Pi test #109 step 7. Steps 10 and 11: `bt up` without
    // it got no answer, the same commands after `bt diag` (which switches
    // WL_ON on) did.
    // On the Zero 2 W, WL_ON is low until the Wi-Fi driver starts the chip
    // (Pi test 713: `WL_ON (GPIO 41) function 1 level false`); it is only
    // raised here, never cycled, so a running Wi-Fi keeps its chip.
    match wl_on.get().as_deref() {
        Ok("1") => {}
        Ok(was) => match wl_on.set(true) {
            Ok(()) => {
                sleep(Duration::from_millis(200));
                say(&format!("power: WL_ON ({}) was {was}, switched on", wl_on.path()));
            }
            Err(err) => say(&format!("power: WL_ON ({}) was {was}, cannot switch it on ({err}), going on", wl_on.path())),
        },
        Err(err) => say(&format!("power: no WL_ON {} ({err}), going on", wl_on.path())),
    }
    hold_clock(say);
    let result = bt_on.set(false).and_then(|()| {
        sleep(Duration::from_millis(50));
        // Setting the flow control empties both FIFOs: a command sent while
        // the chip was off still waits there for CTS, and would reach the
        // chip as it starts and put it out of step (Pi test 1121).
        let flow = fs::read_to_string(FLOW).unwrap_or_default();
        fs::write(FLOW, flow.trim())?;
        // After power-on the chip talks at its start rate again.
        fs::write(BAUD, START_BAUD.to_string())?;
        bt_on.set(true)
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
    board_chip_of(board_revision()?)
}

/// The firmware's board revision code.
pub fn board_revision() -> Option<u32> {
    let board = fs::read_to_string(BOARD).ok()?;
    let revision = board.lines().find_map(|l| l.strip_prefix("revision 0x"))?;
    u32::from_str_radix(revision.trim(), 16).ok()
}

/// Board type of the Pi Zero 2 W in new-style revision codes.
pub const ZERO_2W: u32 = 0x12;

/// The board type (bits 4 to 11) of a new-style revision code (bit 23).
pub fn type_of(revision: u32) -> Option<u32> {
    (revision & (1 << 23) != 0).then_some((revision >> 4) & 0xff)
}

/// This board's type, if the firmware says.
pub fn board_type() -> Option<u32> {
    type_of(board_revision()?)
}

/// New-style revision codes (bit 23) by board type (bits 4 to 11).
pub fn board_chip_of(revision: u32) -> Option<&'static str> {
    chip_of_type(type_of(revision)?)
}

/// The chip of a board type (bits 4 to 11 of the revision code).
pub fn chip_of_type(board_type: u32) -> Option<&'static str> {
    match board_type {
        0x0d => Some("BCM4345C0"),  // Pi 3B+
        0x13 => Some("BCM4345C5"),  // Pi 400
        ZERO_2W => Some("BCM43430B0"), // Pi Zero 2 W (#1329)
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
    match firmware_name(subversion, board_type()) {
        Some(name) => match load_firmware(&mut hci, &format!("{FIRMWARE_DIR}/{name}.hcd"), say) {
            Ok(()) => {}
            // The Zero 2 W keeps its firmware through the power cycle and
            // does not take a new one while it runs (Pi test 1336: no answer
            // to Write RAM fc4c). Start it again and keep what runs.
            Err(err) if before != 0 => return keep_running(err, say),
            Err(err) => return Err(err),
        },
        None if before != 0 => say(&format!("firmware: subversion {subversion:04x} not known, keeping the running build")),
        None => return Err(error(format!("unknown chip (subversion {subversion:04x}): no firmware file for it"))),
    }
    finish(hci, say)
}

/// After loading a firmware again failed: a new start, and the firmware
/// that still runs, if one does (#1329).
fn keep_running(err: io::Error, say: Say) -> io::Result<(Hci, u16)> {
    say(&format!("firmware: loading it again failed ({err}), starting the chip again"));
    let mut hci = start(say)?;
    let (build, line) = version(&mut hci)?;
    say(&line);
    if build == 0 {
        return Err(err);
    }
    say(&format!("firmware: keeping the running build {build}"));
    Ok((hci, build))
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
    Line::bt_on().set(false).ok();
    release_clock();
}

/// The governor of rpi-firmwared, and where `bt` notes that it changed it
/// (a file: the `bt` command and `bcm-hcid` are different programs).
const GOVERNOR: &str = "/scheme/rpi-firmware/governor";
const GOVERNOR_HELD: &str = "/tmp/bt-governor-held";

/// Keeps the core clock, and with it the baud rate of the mini UART, steady
/// while the chip runs. rpi-firmwared does that by itself when its
/// `bt_power` switches the chip (3B+, Pi 400). On the Zero 2 W BT_ON is a
/// GPIO, and `ondemand` moved the core clock between 250 and 400 MHz: the
/// chip stopped answering right after it came up (Pi tests 1336, 1350).
/// Only `ondemand` moves it; it becomes `performance` until [`power_off`].
fn hold_clock(say: Say) {
    if !matches!(Line::bt_on(), Line::Gpio(_)) {
        return;
    }
    let mode = fs::read_to_string(GOVERNOR).ok().and_then(|text| governor_mode(&text));
    if mode.as_deref() != Some("ondemand") {
        return;
    }
    match fs::write(GOVERNOR, "performance") {
        Ok(()) => {
            fs::write(GOVERNOR_HELD, "ondemand").ok();
            // The firmware changes the clocks in a moment
            sleep(Duration::from_millis(100));
            say("power: governor performance while Bluetooth runs (was ondemand)");
        }
        Err(err) => say(&format!("power: cannot hold the clock ({err}), the baud rate may move")),
    }
}

/// Gives the governor back the mode that [`hold_clock`] changed.
fn release_clock() {
    if let Ok(mode) = fs::read_to_string(GOVERNOR_HELD) {
        fs::write(GOVERNOR, mode.trim()).ok();
        fs::remove_file(GOVERNOR_HELD).ok();
    }
}

/// The `mode` line of rpi-firmwared's `governor` file.
fn governor_mode(text: &str) -> Option<String> {
    text.lines().find_map(|line| line.strip_prefix("mode ")).map(|mode| mode.trim().to_string())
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
        assert_eq!(board_chip_of(0x00902120), Some("BCM43430B0")); // Zero 2 W
        assert_eq!(board_chip_of(0x00a02082), None); // 3B
        assert_eq!(board_chip_of(0x0000000e), None); // old style
    }

    use super::*;

    #[test]
    fn governor_modes() {
        assert_eq!(governor_mode("mode ondemand\ntarget max\nheld false\n").as_deref(), Some("ondemand"));
        assert_eq!(governor_mode("mode fixed\n").as_deref(), Some("fixed"));
        assert_eq!(governor_mode("target max\n"), None);
    }

    #[test]
    fn update_baud_parameters() {
        assert_eq!(baud_params(921_600), [0, 0, 0x00, 0x10, 0x0e, 0x00]);
        assert_eq!(baud_params(115_200), [0, 0, 0x00, 0xc2, 0x01, 0x00]);
    }

    #[test]
    fn chip_names() {
        assert_eq!(chip_name(0x6119), Some("BCM4345C0"));
        assert_eq!(chip_name(0x6606), Some("BCM4345C5"));
        assert_eq!(chip_name(0x410c), Some("BCM43430B0"));
        assert_eq!(chip_name(0x2310), Some("BCM4343A2"));
        assert_eq!(chip_name(0x2209), Some("BCM43430A1")); // Pi 3B, Zero W, lab Zero 2 W
    }

    #[test]
    fn firmware_names() {
        // The lab Zero 2 W answers 0x2209 (Pi test 1293): Synaptics' file,
        // as Raspberry Pi OS links it for this board.
        assert_eq!(firmware_name(0x2209, type_of(0x00902120)), Some("SYN43430A1"));
        assert_eq!(firmware_name(0x410c, type_of(0x00902120)), Some("BCM43430B0"));
        assert_eq!(firmware_name(0x2209, type_of(0x00a02082)), Some("BCM43430A1")); // 3B: not shipped
        assert_eq!(firmware_name(0x6606, type_of(0x00c03130)), Some("BCM4345C5"));
        assert_eq!(firmware_name(0x6119, type_of(0x00a020d3)), Some("BCM4345C0"));
        // Unknown subversion: the board's chip.
        assert_eq!(firmware_name(0x1234, type_of(0x00902120)), Some("BCM43430B0"));
        assert_eq!(firmware_name(0x1234, None), None);
    }
}
