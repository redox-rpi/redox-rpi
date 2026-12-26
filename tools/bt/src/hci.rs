//! HCI over `/scheme/btuart/data`: packets, commands and events.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use crate::chip::{measured_core, reported_core};

pub const DATA: &str = "/scheme/btuart/data";
pub const CLOCK: &str = "/scheme/btuart/clock";
pub const POWER: &str = "/scheme/rpi-firmware/bt_power";
pub const CLOCKS: &str = "/scheme/rpi-firmware/clocks";
pub const CORE_CLOCK: &str = "/scheme/rpi-firmware/core_clock";
pub const FLOW: &str = "/scheme/btuart/flow";
pub const BAUD: &str = "/scheme/btuart/baud";
pub const STATUS: &str = "/scheme/btuart/status";
pub const LPO: &str = "/scheme/btuart/lpo";
pub const POWER_CONFIG: &str = "/scheme/rpi-firmware/bt_power_config";
pub const WL_POWER: &str = "/scheme/rpi-firmware/wifi_power";
/// The firmware's board revision (`revision 0x…`).
pub const BOARD: &str = "/scheme/rpi-firmware/board";
/// Where the firmware files are (package `bt-firmware`).
pub const FIRMWARE_DIR: &str = "/usr/lib/firmware/brcm";
/// How long the chip gets after BT_ON before the first command.
pub const POWER_ON_WAIT: Duration = Duration::from_millis(1000);

pub const PACKET_COMMAND: u8 = 0x01;
pub const PACKET_ACL: u8 = 0x02;
pub const PACKET_SCO: u8 = 0x03;
pub const PACKET_EVENT: u8 = 0x04;

pub const EVENT_INQUIRY_COMPLETE: u8 = 0x01;
pub const EVENT_CONNECTION_COMPLETE: u8 = 0x03;
pub const EVENT_NUMBER_OF_COMPLETED_PACKETS: u8 = 0x13;
pub const EVENT_INQUIRY_RESULT: u8 = 0x02;
pub const EVENT_COMMAND_COMPLETE: u8 = 0x0e;
pub const EVENT_COMMAND_STATUS: u8 = 0x0f;
pub const EVENT_LE_META: u8 = 0x3e;
pub const LE_ADVERTISING_REPORT: u8 = 0x02;

pub const INQUIRY: u16 = 0x0401;
pub const SET_EVENT_MASK: u16 = 0x0c01;
pub const RESET: u16 = 0x0c03;
pub const READ_LOCAL_NAME: u16 = 0x0c14;
pub const WRITE_LE_HOST_SUPPORTED: u16 = 0x0c6d;
pub const READ_LOCAL_VERSION: u16 = 0x1001;
pub const READ_BUFFER_SIZE: u16 = 0x1005;
pub const WRITE_LOOPBACK_MODE: u16 = 0x1802;
pub const READ_BD_ADDR: u16 = 0x1009;
pub const LE_SET_SCAN_PARAMETERS: u16 = 0x200b;
pub const LE_SET_SCAN_ENABLE: u16 = 0x200c;
/// Broadcom vendor commands.
pub const DOWNLOAD_MINIDRIVER: u16 = 0xfc2e;
pub const LAUNCH_RAM: u16 = 0xfc4e;
/// Broadcom Update UART Baud Rate: two zero bytes, then the rate (Linux's
/// btbcm `BCM_UPDATE_UART_BAUD_RATE`).
pub const UPDATE_UART_BAUD: u16 = 0xfc18;
/// The chip's rate after power-on and after the firmware has started.
pub const START_BAUD: u32 = 115_200;

/// The default event mask (spec), plus LE Meta (bit 61).
pub const EVENT_MASK: u64 = 0x2000_1fff_ffff_ffff;
/// The general inquiry access code.
pub const GIAC: [u8; 3] = [0x33, 0x8b, 0x9e];
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);
/// No byte for this long: what was on its way has arrived.
pub const QUIET: Duration = Duration::from_millis(100);

pub fn error(text: String) -> io::Error {
    io::Error::new(ErrorKind::Other, text)
}

/// Where the steps of a chip start and unexpected events are told. `btd`
/// passes a function that drops them: an event can hold an address.
pub type Say = fn(&str);

pub struct Hci {
    port: File,
    say: Say,
    /// Bytes read but not yet taken as a packet.
    pending: Vec<u8>,
}

/// Takes the first whole packet (type byte included) out of `pending`,
/// dropping bytes before it that start no packet; None if it is not complete.
pub fn take_packet(pending: &mut Vec<u8>) -> Option<Vec<u8>> {
    let start = pending.iter().position(|b| matches!(*b, PACKET_EVENT | PACKET_ACL | PACKET_SCO)).unwrap_or(pending.len());
    pending.drain(..start);
    let len = match pending[..] {
        [PACKET_EVENT, _, len, ..] => 3 + len as usize,
        [PACKET_ACL, _, _, low, high, ..] => 5 + u16::from_le_bytes([low, high]) as usize,
        [PACKET_SCO, _, _, len, ..] => 4 + len as usize,
        _ => return None,
    };
    (pending.len() >= len).then(|| pending.drain(..len).collect())
}

impl Hci {
    pub fn open(say: Say) -> io::Result<Self> {
        // The baud rate follows the core clock, which may have changed since
        // the last command (Pi test 1119).
        if let Some(core) = measured_core().or_else(reported_core) {
            fs::write(CLOCK, format!("firmware {core}")).ok();
        }
        let port = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(DATA)
            .map_err(|err| {
                let hint = if err.raw_os_error() == Some(libc::EBUSY) { "another program is using the chip" } else { "is bcm2835-btuartd running?" };
                io::Error::new(err.kind(), format!("{DATA}: {err} ({hint})"))
            })?;
        let mut hci = Hci { port, say, pending: Vec::new() };
        hci.drain();
        Ok(hci)
    }

    /// An adapter's `data` ([`crate::transport`]): H4 packets as on the UART.
    pub fn adapter(name: &str, say: Say) -> io::Result<Self> {
        Self::open_path(&crate::transport::data_path(name), say)
    }

    /// The first ready adapter, else the chip's UART itself (no adapter
    /// is on, or no adapter driver runs): for `bt`'s debug commands.
    pub fn any(say: Say) -> io::Result<Self> {
        match crate::transport::choose().filter(|name| crate::transport::is_ready(name)) {
            Some(name) => Self::adapter(&name, say),
            None => Self::open(say),
        }
    }

    pub fn open_path(path: &str, say: Say) -> io::Result<Self> {
        let port = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .map_err(|err| {
                let hint = match err.raw_os_error() {
                    Some(libc::EBUSY) => "another program is using the adapter",
                    Some(libc::ENODEV) => "the adapter is off: bt up",
                    _ => "is its transport driver running?",
                };
                io::Error::new(err.kind(), format!("{path}: {err} ({hint})"))
            })?;
        let mut hci = Hci { port, say, pending: Vec::new() };
        hci.drain();
        Ok(hci)
    }

    /// The open port, for another HCI host.
    pub fn into_port(self) -> File {
        self.port
    }

    /// What has arrived, sleeping up to `wait` for the first byte; 0 if
    /// nothing came.
    pub fn read(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<usize> {
        match self.port.read(buf) {
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            result => return result,
        }
        let mut port = libc::pollfd { fd: self.port.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Rounded up, so a wait below 1 ms does not turn into a busy loop.
        let ms = wait.as_micros().div_ceil(1000).min(i32::MAX as u128) as libc::c_int;
        // SAFETY: `port` is one pollfd that lives through the call.
        if unsafe { libc::poll(&mut port, 1, ms) } < 0 {
            let err = io::Error::last_os_error();
            return if err.kind() == ErrorKind::Interrupted { Ok(0) } else { Err(err) };
        }
        match self.port.read(buf) {
            Err(err) if err.kind() == ErrorKind::WouldBlock => Ok(0),
            result => result,
        }
    }

    /// Drops whatever has arrived so far.
    pub fn drain(&mut self) {
        let mut buf = [0; 256];
        while matches!(self.read(&mut buf, QUIET), Ok(n) if n > 0) {}
        self.pending.clear();
    }

    pub fn send(&mut self, opcode: u16, params: &[u8]) -> io::Result<()> {
        let mut packet = vec![PACKET_COMMAND, opcode as u8, (opcode >> 8) as u8, params.len() as u8];
        packet.extend_from_slice(params);
        self.port.write_all(&packet)
    }

    /// Sends one ACL data packet: `handle` as the first automatically
    /// flushable fragment.
    pub fn send_acl(&mut self, handle: u16, data: &[u8]) -> io::Result<()> {
        let mut packet = Vec::with_capacity(5 + data.len());
        packet.push(PACKET_ACL);
        packet.extend_from_slice(&((handle & 0x0fff) | 0x2000).to_le_bytes());
        packet.extend_from_slice(&(data.len() as u16).to_le_bytes());
        packet.extend_from_slice(data);
        self.port.write_all(&packet)
    }

    /// The next whole packet of any kind (type byte included); None at the
    /// deadline.
    pub fn packet(&mut self, deadline: Instant) -> io::Result<Option<Vec<u8>>> {
        let mut buf = [0; 2048];
        loop {
            if let Some(packet) = take_packet(&mut self.pending) {
                return Ok(Some(packet));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let len = self.read(&mut buf, left)?;
            self.pending.extend_from_slice(&buf[..len]);
        }
    }

    /// The next event (code and parameters), skipping data packets and
    /// bytes that start no packet; None at the deadline. A packet that has
    /// not arrived in full stays in `pending`: taking its first half at the
    /// end of a scan put every later read out of step (Pi test 1121).
    pub fn event(&mut self, deadline: Instant) -> io::Result<Option<(u8, Vec<u8>)>> {
        let mut buf = [0; 512];
        loop {
            while let Some(packet) = take_packet(&mut self.pending) {
                if packet[0] == PACKET_EVENT {
                    return Ok(Some((packet[1], packet[3..].to_vec())));
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let len = self.read(&mut buf, left)?;
            self.pending.extend_from_slice(&buf[..len]);
        }
    }

    /// Sends a command and waits for its Command Complete (returns the
    /// return parameters, status first) or Command Status (returns the
    /// status). Other events in between are dropped.
    pub fn command_timeout(&mut self, opcode: u16, params: &[u8], timeout: Duration) -> io::Result<Vec<u8>> {
        self.send(opcode, params)?;
        let deadline = Instant::now() + timeout;
        let op = opcode.to_le_bytes();
        loop {
            match self.event(deadline)? {
                None => return Err(error(format!("no answer to HCI command {opcode:04x}"))),
                Some((EVENT_COMMAND_COMPLETE, p)) if p.len() >= 3 && p[1..3] == op => return Ok(p[3..].to_vec()),
                Some((EVENT_COMMAND_STATUS, p)) if p.len() >= 4 && p[2..4] == op => return Ok(vec![p[0]]),
                // Reports of a scan that is being stopped.
                Some((EVENT_LE_META, _)) => {}
                // Shown, so a garbled answer is not mistaken for none.
                Some((code, p)) => (self.say)(&format!("  (event {code:02x} ignored: {})", hex(&p))),
            }
        }
    }

    /// A command that must succeed (status 0); returns its parameters after
    /// the status.
    pub fn command(&mut self, opcode: u16, params: &[u8]) -> io::Result<Vec<u8>> {
        let ret = self.command_timeout(opcode, params, COMMAND_TIMEOUT)?;
        match ret.first() {
            Some(0) => Ok(ret[1..].to_vec()),
            Some(status) => Err(error(format!("HCI command {opcode:04x} failed, status {status:02x}"))),
            None => Ok(Vec::new()),
        }
    }
}

/// A name another device sent, safe for a terminal: control characters
/// become dots, and zero bytes at the end are left out.
pub fn printable(name: &[u8]) -> String {
    String::from_utf8_lossy(name).trim_end_matches('\0').chars().map(|c| if c.is_control() { '.' } else { c }).collect()
}

pub fn address(bytes: &[u8]) -> String {
    bytes.iter().rev().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::{printable, take_packet};

    #[test]
    fn half_a_packet_stays() {
        let mut pending = vec![0x04, 0x0e, 0x04, 0x01, 0x03];
        assert_eq!(take_packet(&mut pending), None);
        pending.extend([0x0c, 0x00, 0x04]);
        assert_eq!(take_packet(&mut pending), Some(vec![0x04, 0x0e, 0x04, 0x01, 0x03, 0x0c, 0x00]));
        assert_eq!(take_packet(&mut pending), None);
        assert_eq!(pending, [0x04]);
    }

    #[test]
    fn skips_bytes_before_a_packet_and_takes_data_packets_whole() {
        let mut pending = vec![0x00, 0xff, 0x02, 0x0b, 0x20, 0x02, 0x00, 0x04, 0x0e, 0x04, 0x10, 0x01, 0x00];
        assert_eq!(take_packet(&mut pending), Some(vec![0x02, 0x0b, 0x20, 0x02, 0x00, 0x04, 0x0e]));
        assert_eq!(take_packet(&mut pending), Some(vec![0x04, 0x10, 0x01, 0x00]));
        assert!(pending.is_empty());
    }

    #[test]
    fn names_have_no_control_characters() {
        assert_eq!(printable(b"lamp\0\0"), "lamp");
        assert_eq!(printable(b"a\x1b[2Jb\0c\n"), "a.[2Jb.c.");
        assert_eq!(printable("Küche".as_bytes()), "Küche");
    }
}
