//! Bluetooth on the Pi 3B+ from the command line.
//!
//! ```text
//! bt up [baud]          power cycle, reset, load the firmware, reset, then
//!                       the fastest UART rate that works (921600, else
//!                       460800), or the rate given (115200 keeps it)
//! bt info               version, firmware build, address, name, UART rate
//! bt loopback [KiB]     HCI local loopback of 1024 KiB (or as given):
//!                       lost and wrong packets, the rate
//! bt scan [seconds]     LE scan (default 5 s), through btd if it runs
//! bt scan --classic [s] the same as bt inquiry
//! bt pair               pair a keyboard, mouse or game controller
//! bt list               the paired devices
//! bt forget <number>    delete a paired device and its key
//! bt inquiry [seconds]  classic inquiry (default 5 s), through btd if it runs
//! bt cmd 1001 [bytes]   send an HCI command (hex), print what comes back
//! bt diag               pins, UART lines, core clock, and HCI Reset with
//!                       each flow control setting of the driver
//! ```
//!
//! `pair`, `list` and `forget` need btd. Everything else but `scan` talks to
//! the adapter (`/scheme/hci<n>`, the first ready one) itself and is for
//! debugging; it fails with "another program is using the adapter" while
//! btd works. `up` asks the adapter's transport (`bcm-hcid`) to start the
//! chip; `diag` switches the adapter off and uses the UART itself.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::process;
use std::thread::sleep;
use std::time::{Duration, Instant};

use bt::chip::{baud, measured_core, power_cycle, Line, reported_core, up, up_at, update_clock, version};
use bt::hci::*;
use bt::request;
use bt::transport;
use bt::scan::le_scan;

/// btd's scheme file for requests.
const CONTROL: &str = "/scheme/bt/control";
/// CTS, RTS, TX and RX of the mini UART, and GPIO 43 (GPCLK2 in Linux's
/// devicetree for the 3B+, the chip's 32 kHz sleep clock).
const DIAG_PINS: &[u32] = &[30, 31, 32, 33, 43];

fn say(line: &str) {
    println!("{line}");
}

fn info() -> io::Result<()> {
    let mut hci = Hci::any(say)?;
    println!("{}", version(&mut hci)?.1);
    let addr = hci.command(READ_BD_ADDR, &[])?;
    println!("address: {}", address(&addr[..addr.len().min(6)]));
    let name = hci.command(READ_LOCAL_NAME, &[])?;
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    println!("name: {}", printable(&name[..end]));
    match transport::choose() {
        Some(name) => {
            let ctl = transport::read_ctl(&name).unwrap_or_default();
            let get = |key: &str| ctl.get(key).cloned().unwrap_or_else(|| "?".into());
            println!("adapter: {name}, {}, speed {}", get("transport"), get("speed"));
        }
        None => println!("uart: {} baud, flow {}", baud().map_or("?".into(), |b| b.to_string()), fs::read_to_string(FLOW).unwrap_or_default().trim()),
    }
    Ok(())
}

/// `bt up [baud]`: through the adapter's transport if one runs, else
/// here.
fn up_command(arg: Option<&String>) -> io::Result<()> {
    if let Some(name) = transport::choose() {
        let command = match arg.map(|a| a.parse::<u32>()) {
            None => "reset".to_string(),
            Some(Ok(rate)) if (9600..=4_000_000).contains(&rate) => format!("reset {rate}"),
            Some(_) => return Err(error(format!("not a baud rate: {}", arg.unwrap()))),
        };
        let result = transport::command(&name, &command);
        print!("{}", fs::read_to_string(transport::log_path(&name)).unwrap_or_default());
        return result.map(|()| println!("up"));
    }
    let result = match arg.map(|a| a.parse::<u32>()) {
        None => up(say),
        Some(Ok(START_BAUD)) => up_at(say, &[]),
        Some(Ok(rate)) if (9600..=4_000_000).contains(&rate) => up_at(say, &[rate]),
        Some(_) => return Err(error(format!("not a baud rate: {}", arg.unwrap()))),
    };
    result.map(|_| println!("up"))
}

/// `bt loopback [KiB]`: the chip as it is (after `bt up`).
fn loopback(arg: Option<&String>) -> io::Result<()> {
    let kib = match arg {
        None => 1024,
        Some(a) => a.parse::<usize>().ok().filter(|k| (1..=65536).contains(k)).ok_or_else(|| error(format!("not a size in KiB: {a}")))?,
    };
    let lost_before = uart_lost();
    let mut hci = Hci::any(say)?;
    let r = bt::loopback::run(&mut hci, kib * 1024)?;
    let lost = uart_lost().zip(lost_before).map_or("?".into(), |(after, before)| after.saturating_sub(before).to_string());
    println!(
        "loopback: {} of {} packets of {} bytes back, {} wrong, {} lost, {} bytes good in {} ms, {} kbit/s each way, {} baud, uart lost {lost}",
        r.back,
        r.packets,
        r.size,
        r.wrong,
        r.packets - r.back,
        r.good_bytes(),
        r.millis,
        r.kbits(),
        baud().map_or("?".into(), |b| b.to_string())
    );
    if r.back == r.packets && r.wrong == 0 {
        Ok(())
    } else {
        Err(error("loopback: packets lost or wrong".into()))
    }
}

/// The driver's count of received bytes lost so far.
fn uart_lost() -> Option<u64> {
    fs::read_to_string(STATUS).ok()?.lines().find_map(|l| l.strip_prefix("lost ")?.trim().parse().ok())
}

/// Sends btd a request and hands the lines of its answer to `show`, up to
/// the line `done`. What `show` returns is sent to btd.
fn ask_btd(mut control: File, request: &str, mut show: impl FnMut(&str) -> io::Result<Option<String>>) -> io::Result<()> {
    control.write_all(request.as_bytes())?;
    let (mut text, mut buf) = (Vec::new(), [0; 512]);
    loop {
        while let Some(end) = text.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = text.drain(..=end).collect();
            match String::from_utf8_lossy(&line[..end]).as_ref() {
                "done" => return Ok(()),
                line => match line.strip_prefix("error ") {
                    Some(err) => return Err(error(err.to_string())),
                    None => {
                        if let Some(answer) = show(line)? {
                            match control.write_all(answer.as_bytes()) {
                                // Too late: btd has given up, its next line says why.
                                Err(err) if err.kind() == ErrorKind::InvalidInput => {}
                                result => result?,
                            }
                        }
                    }
                },
            }
        }
        match control.read(&mut buf) {
            Ok(0) => return Err(error("btd ended".into())),
            Ok(len) => text.extend_from_slice(&buf[..len]),
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                let mut fd = libc::pollfd { fd: control.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: `fd` is one pollfd that lives through the call.
                unsafe { libc::poll(&mut fd, 1, 1000) };
            }
            Err(err) => return Err(err),
        }
    }
}

/// Prints the change counter of `/scheme/bt/events`: the one it has now,
/// then after each of `count` changes; waits with the event queue (poll),
/// as the desktop app does. Fails if no change comes in `seconds`.
fn events(count: usize, seconds: u64) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open("/scheme/bt/events")?;
    let mut buf = [0; 32];
    let mut seen = 0;
    let until = Instant::now() + Duration::from_secs(seconds);
    while seen <= count {
        match file.read(&mut buf) {
            Ok(len) => {
                print!("event {}", String::from_utf8_lossy(&buf[..len]));
                seen += 1;
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(error(format!("{} of {count} changes in {seconds} s", seen.saturating_sub(1))));
                }
                let mut fd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: `fd` is one pollfd that lives through the call.
                unsafe { libc::poll(&mut fd, 1, left.as_millis().min(1000) as i32) };
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn print_line(line: &str) -> io::Result<Option<String>> {
    println!("{line}");
    Ok(None)
}

/// How long btd may take to clean up after a request that was cancelled.
const CLEAN_UP: Duration = Duration::from_secs(2);

/// A session with btd; `None` if btd does not run.
fn btd() -> io::Result<Option<File>> {
    let started = Instant::now();
    loop {
        match File::options().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(CONTROL) {
            Ok(control) => return Ok(Some(control)),
            Err(err) if err.raw_os_error() == Some(libc::EBUSY) => {
                if started.elapsed() > CLEAN_UP {
                    return Err(error("another bt is using btd".into()));
                }
                sleep(Duration::from_millis(100));
            }
            Err(err) if err.kind() == ErrorKind::PermissionDenied => return Err(error("only root and the group bluetooth may use Bluetooth".into())),
            Err(_) => return Ok(None),
        }
    }
}

fn need_btd() -> io::Result<File> {
    btd()?.ok_or_else(|| error("btd is not running".into()))
}

fn pair() -> io::Result<()> {
    println!("Put the device in pairing mode. Looking for devices ...");
    let comparing = std::cell::Cell::new(false);
    ask_btd(need_btd()?, "pair\n", |line| {
        if let Some(device) = line.strip_prefix("device ") {
            println!("  {device}");
        } else if let Some(key) = line.strip_prefix("passkey ") {
            println!("Type {key} on the keyboard, then Enter.");
        } else if let Some(number) = line.strip_prefix("confirm ") {
            println!("Does the device show {number}? 1 = yes, 0 = no.");
            comparing.set(true);
        } else if line == "choose" {
            let question = if comparing.replace(false) { "Answer: " } else { "Number: " };
            print!("{question}");
            io::stdout().flush()?;
            let mut text = String::new();
            io::stdin().read_line(&mut text)?;
            // An empty line or the end of the input cancels.
            let number: usize = text.trim().parse().map_err(|_| error("no device chosen".into()))?;
            if question == "Number: " {
                println!("Connecting ...");
            }
            return Ok(Some(format!("choose {number}\n")));
        }
        Ok(None)
    })?;
    println!("Paired. It connects by itself from now on.");
    Ok(())
}

fn scan(seconds: u64) -> io::Result<()> {
    if let Some(control) = btd()? {
        println!("scan: LE for {seconds} s, through btd");
        return ask_btd(control, &format!("scan {seconds}\n"), print_line);
    }
    // No btd: ask the chip itself.
    let mut hci = Hci::any(say)?;
    println!("scan: LE for {seconds} s");
    let found = le_scan(&mut hci, seconds, || false)?;
    for line in found.lines() {
        println!("{line}");
    }
    Ok(())
}

fn inquiry(seconds: u64) -> io::Result<()> {
    if let Some(control) = btd()? {
        println!("inquiry: {seconds} s, through btd");
        return ask_btd(control, &format!("inquiry {}\n", seconds.min(request::MAX_SCAN)), print_line);
    }
    let mut hci = Hci::any(say)?;
    println!("inquiry: {seconds} s");
    let found = bt::classic::inquiry_direct(&mut hci, seconds)?;
    found.values().for_each(|device| println!("{}", bt::classic::line(device)));
    println!("inquiry: {} devices", found.len());
    Ok(())
}

fn raw(args: &[String]) -> io::Result<()> {
    let parse = |s: &String| u16::from_str_radix(s, 16).map_err(|_| error(format!("not hex: {s}")));
    let opcode = parse(&args[0])?;
    let params = args[1..].iter().map(|s| parse(s).map(|v| v as u8)).collect::<io::Result<Vec<u8>>>()?;
    let mut hci = Hci::any(say)?;
    println!("{}", hex(&hci.command_timeout(opcode, &params, COMMAND_TIMEOUT)?));
    Ok(())
}

fn seconds(arg: Option<&String>) -> u64 {
    arg.and_then(|s| s.parse().ok()).filter(|&s| s > 0).unwrap_or(5)
}

fn print_power_config(when: &str) {
    let config = fs::read_to_string(POWER_CONFIG).unwrap_or_else(|e| format!("({e})"));
    println!("bt_power_config {when}: {}", config.lines().collect::<Vec<_>>().join(", "));
    let wl_on = Line::wl_on();
    let wifi = wl_on.get().unwrap_or_else(|e| format!("({e})"));
    println!("WL_ON {} {when}: {wifi}", wl_on.path());
}

fn gpio_read(pin: u32, file: &str) -> String {
    fs::read_to_string(format!("/scheme/gpio/{pin}/{file}")).map(|v| v.trim().to_string()).unwrap_or_default()
}

/// Whether the chip drives its UART lines at all: our pull down on GPIO 33
/// (the chip's TX, idle high when powered) and pull up on GPIO 30 (the
/// chip's RTS, low when it is ready). With the chip off, the pulls win:
/// 33 reads 0 and 30 reads 1. Switches BT_ON off, then on, and watches both
/// pins for 2 s; leaves BT_ON on and the pulls as they were.
fn drive_test(label: &str) {
    let pulls = [(30, gpio_read(30, "pull")), (33, gpio_read(33, "pull"))];
    fs::write("/scheme/gpio/30/pull", "up").ok();
    fs::write("/scheme/gpio/33/pull", "down").ok();
    Line::bt_on().set(false).ok();
    sleep(Duration::from_millis(200));
    println!("drive test, {label}: BT_ON 0: gpio 30 {}, gpio 33 {}", gpio_read(30, "value"), gpio_read(33, "value"));
    let start = Instant::now();
    Line::bt_on().set(true).ok();
    let (mut rts_low, mut tx_high) = (None, None);
    let (mut samples, mut rts_low_count, mut tx_high_count) = (0, 0, 0);
    while start.elapsed() < Duration::from_secs(2) {
        let (rts, tx) = (gpio_read(30, "value"), gpio_read(33, "value"));
        samples += 1;
        if rts == "0" {
            rts_low_count += 1;
            rts_low.get_or_insert(start.elapsed());
        }
        if tx == "1" {
            tx_high_count += 1;
            tx_high.get_or_insert(start.elapsed());
        }
    }
    let first = |t: Option<Duration>| t.map_or("never".to_string(), |t| format!("first after {} ms", t.as_millis()));
    println!(
        "drive test, {label}: BT_ON 1, {samples} samples in 2 s: gpio 30 low {rts_low_count} ({}), gpio 33 high {tx_high_count} ({})",
        first(rts_low),
        first(tx_high)
    );
    for (pin, pull) in pulls {
        if !pull.is_empty() {
            fs::write(format!("/scheme/gpio/{pin}/pull"), pull).ok();
        }
    }
}

/// One line from the driver's status file, without its name.
fn status_line(status: &str, name: &str) -> String {
    status.lines().find_map(|l| l.strip_prefix(name)).unwrap_or(" ?").trim().to_string()
}

fn print_status(when: &str) {
    let status = fs::read_to_string(STATUS).unwrap_or_default();
    println!(
        "  {when}: cts_line {}, rts {}, tx_fifo {}, rx_fifo {}, cntl {}, msr {}, lost {}",
        status_line(&status, "cts_line"),
        status_line(&status, "rts_status"),
        status_line(&status, "tx_fifo"),
        status_line(&status, "rx_fifo"),
        status_line(&status, "cntl"),
        status_line(&status, "msr"),
        status_line(&status, "lost"),
    );
}

fn firmware_core() -> String {
    format!(
        "reports {}, measures {}",
        reported_core().as_deref().unwrap_or("?"),
        measured_core().as_deref().unwrap_or("?")
    )
}

/// The core clock idle, while this program spins for half a second, and
/// after: whether it moves with the load.
fn clock_probe() {
    println!("core clock idle: firmware {}", firmware_core());
    let spin = std::thread::spawn(|| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(500) {
            std::hint::spin_loop();
        }
    });
    sleep(Duration::from_millis(250));
    println!("core clock under load: firmware {}", firmware_core());
    spin.join().ok();
    sleep(Duration::from_millis(250));
    println!("core clock after: firmware {}", firmware_core());
}

/// Drops what is waiting, sends HCI Reset and returns what comes back
/// within `window`.
fn reset_bytes(hci: &mut Hci, window: Duration) -> Vec<u8> {
    let mut buf = [0; 256];
    let quiet = Instant::now();
    while quiet.elapsed() < Duration::from_millis(50) {
        hci.read(&mut buf, QUIET).ok();
    }
    hci.send(RESET, &[]).ok();
    let deadline = Instant::now() + window;
    let mut got = Vec::new();
    while Instant::now() < deadline {
        if let Ok(n) = hci.read(&mut buf, QUIET) {
            got.extend_from_slice(&buf[..n]);
        }
    }
    got
}

fn show(got: &[u8]) -> String {
    let ok = got.starts_with(&[PACKET_EVENT, EVENT_COMMAND_COMPLETE]);
    format!(
        "{}{}",
        if got.is_empty() { "nothing".to_string() } else { hex(&got[..got.len().min(32)]) },
        if ok { "  <- Command Complete" } else { "" }
    )
}

/// The 3B+ core clock moves between 250 and 400 MHz unless `config.txt`
/// fixes it (`miniuart-bt` does), and the mini UART's baud rate follows it.
/// Test 109 step 7 got 7 bytes for HCI Reset, as long as the real answer,
/// but garbled. Waits until the chip is ready (CTS low), then sends HCI
/// Reset with the divider computed for each assumed core clock, flow `none`.
fn baud_sweep() -> io::Result<Vec<u32>> {
    fs::write(FLOW, "none").map_err(|err| error(format!("{FLOW}: {err}")))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) && status_line(&fs::read_to_string(STATUS).unwrap_or_default(), "cts_line") != "0" {
        sleep(Duration::from_millis(10));
    }
    let cts = status_line(&fs::read_to_string(STATUS).unwrap_or_default(), "cts_line");
    println!("baud sweep: cts_line {cts} after {} ms", start.elapsed().as_millis());
    let mut answered = Vec::new();
    for mhz in [250, 275, 300, 325, 350, 375, 400, 450, 500] {
        fs::write(CLOCK, (mhz * 1_000_000u32).to_string()).map_err(|err| error(format!("{CLOCK}: {err}")))?;
        let mut hci = Hci::open(say)?;
        let got = reset_bytes(&mut hci, Duration::from_millis(300));
        println!("  assumed core {mhz} MHz (firmware {}): {}", firmware_core(), show(&got));
        if got.starts_with(&[PACKET_EVENT, EVENT_COMMAND_COMPLETE]) {
            answered.push(mhz);
        }
    }
    // Back to the firmware's rate.
    fs::write(CLOCK, "firmware").ok();
    update_clock(say);
    fs::write(FLOW, "auto-low").ok();
    Ok(answered)
}

/// For a chip that does not answer: the pin setup and line states, the core
/// clock, then an HCI Reset with each flow control setting and assumed core
/// clock, printing every byte that comes back (bytes that are no HCI event
/// point at a wrong baud rate).
fn diag() -> io::Result<()> {
    // The UART is the adapter's while the chip is on.
    if let Some(name) = transport::choose().filter(|name| transport::is_ready(name)) {
        transport::command(&name, "power off")?;
        println!("{name} switched off for the diagnosis");
    }
    for pin in DIAG_PINS {
        let mode = fs::read_to_string(format!("/scheme/gpio/{pin}/mode")).unwrap_or_else(|e| format!("({e})"));
        let value = fs::read_to_string(format!("/scheme/gpio/{pin}/value")).unwrap_or_else(|e| format!("({e})"));
        let pull = fs::read_to_string(format!("/scheme/gpio/{pin}/pull")).unwrap_or_else(|e| format!("({e})"));
        println!("gpio {pin}: mode {}, level {}, pull {}", mode.trim(), value.trim(), pull.trim());
    }
    // A running 32 kHz clock reads as a mix of 0 and 1.
    let (mut ones, mut zeros) = (0, 0);
    for _ in 0..200 {
        match fs::read_to_string("/scheme/gpio/43/value").map(|v| v.trim().to_string()).as_deref() {
            Ok("1") => ones += 1,
            Ok("0") => zeros += 1,
            _ => {}
        }
    }
    println!("gpio 43 sampled 200 times: {ones} high, {zeros} low");
    let lpo = fs::read_to_string(LPO).unwrap_or_default();
    println!("lpo: {}", lpo.lines().collect::<Vec<_>>().join(", "));
    let (bt_on, wl_on) = (Line::bt_on(), Line::wl_on());
    println!("BT_ON {}: {}", bt_on.path(), bt_on.get().unwrap_or_default());
    print_power_config("before");
    if bt_on.exists() {
        drive_test("WL_ON as found");
        // Linux powers the Wi-Fi half (WL_ON) at boot, before Bluetooth.
        match wl_on.set(true) {
            Ok(()) => {
                sleep(Duration::from_millis(200));
                println!("WL_ON {}: {}", wl_on.path(), wl_on.get().unwrap_or_default());
                drive_test("WL_ON 1");
            }
            Err(err) => println!("WL_ON {}: {err}", wl_on.path()),
        }
    }
    power_cycle(say);
    print_power_config("after");
    clock_probe();
    update_clock(say);
    let mut answered = Vec::new();
    for flow in ["auto", "auto-low", "none"] {
        fs::write(FLOW, flow).map_err(|err| error(format!("{FLOW}: {err}")))?;
        println!("flow {flow}:");
        let mut hci = Hci::open(say)?;
        print_status("before");
        if let Err(err) = hci.send(RESET, &[]) {
            println!("  send: {err}");
        }
        let deadline = Instant::now() + Duration::from_millis(1000);
        let mut got = Vec::new();
        let mut buf = [0; 256];
        while Instant::now() < deadline {
            if let Ok(n) = hci.read(&mut buf, QUIET) {
                got.extend_from_slice(&buf[..n]);
            }
        }
        print_status("after");
        if got.is_empty() {
            println!("  received: nothing");
        } else {
            println!("  received {} bytes: {}", got.len(), hex(&got[..got.len().min(32)]));
            if got.starts_with(&[PACKET_EVENT, EVENT_COMMAND_COMPLETE]) {
                answered.push(flow);
            }
        }
    }
    fs::write(FLOW, "auto-low").ok();
    match answered.first() {
        Some(_) => println!("answered with flow: {}", answered.join(", ")),
        None => println!("no answer with any flow setting"),
    }
    let cores = baud_sweep()?;
    match cores.first() {
        Some(_) => println!("baud sweep answered for core MHz: {}", cores.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")),
        None => println!("baud sweep: no answer for any core clock"),
    }
    // The tries after the right one may leave the chip inside a garbled
    // packet: start it again, then Reset at the clock `bt up` uses.
    power_cycle(say);
    update_clock(say);
    for flow in ["auto-low", "none"] {
        fs::write(FLOW, flow).ok();
        let mut hci = Hci::open(say)?;
        println!("reset at the driver's clock, flow {flow}: {}", show(&reset_bytes(&mut hci, Duration::from_millis(500))));
    }
    fs::write(FLOW, "auto-low").ok();
    Ok(())
}

fn usage() -> ! {
    eprintln!("usage: bt pair | list | forget <number> | scan [--classic] [seconds] | up [baud] | info [number] | loopback [KiB] | inquiry [seconds] | l2cap <number> [psm] [times] [bytes] | audio <number>|off | connect <number> | disconnect <number> | devices | events [count] [seconds] | request <line> | cmd <opcode> [bytes...] (hex) | diag");
    process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("up") => up_command(args.get(1)),
        Some("loopback") => loopback(args.get(1)),
        // A paired device's services (SDP), or the chip's.
        Some("info") if args.len() == 2 => match args[1].parse::<usize>() {
            Ok(number) => need_btd().and_then(|control| ask_btd(control, &format!("records {number}\n"), print_line)),
            Err(_) => usage(),
        },
        Some("info") => info(),
        Some("pair") => pair(),
        // The API of #1497 decision 4, as the desktop app uses it.
        Some(word @ ("connect" | "disconnect")) if args.len() == 2 => match args[1].parse::<usize>() {
            Ok(number) => need_btd().and_then(|control| ask_btd(control, &format!("{word} {number}\n"), print_line)),
            Err(_) => usage(),
        },
        // One request line as the app writes it; prints the answer lines.
        Some("request") if args.len() >= 2 => need_btd().and_then(|control| ask_btd(control, &format!("{}\n", args[1..].join(" ")), print_line)),
        Some("devices") => std::fs::read_to_string("/scheme/bt/devices").map(|text| print!("{text}")),
        Some("events") => events(args.get(1).and_then(|n| n.parse().ok()).unwrap_or(1), args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60)),
        // Play to paired headphones, for `audio-output bt`; or stop.
        Some("audio") if args.len() == 2 => match request::parse_request(&format!("audio {}\n", args[1])) {
            Some(_) => need_btd().and_then(|control| ask_btd(control, &format!("audio {}\n", args[1]), print_line)),
            None => usage(),
        },
        Some("list") => need_btd().and_then(|control| ask_btd(control, "list\n", print_line)),
        Some("forget") => match args.get(1).and_then(|number| number.parse::<usize>().ok()) {
            Some(number) => need_btd().and_then(|control| ask_btd(control, &format!("forget {number}\n"), print_line)),
            None => usage(),
        },
        Some("scan") if args.get(1).map(String::as_str) == Some("--classic") => inquiry(seconds(args.get(2))),
        Some("scan") => scan(seconds(args.get(1))),
        Some("inquiry") => inquiry(seconds(args.get(1))),
        Some("l2cap") if args.len() >= 2 => {
            // bt l2cap <number> [psm] [times] [bytes]
            let word = |i: usize, default: &str| args.get(i).cloned().unwrap_or_else(|| default.into());
            let text = format!("l2cap {} {} {} {}\n", word(1, ""), word(2, "1"), word(3, "1"), word(4, "0"));
            if request::parse_request(&text).is_none() {
                usage();
            }
            need_btd().and_then(|control| ask_btd(control, &text, print_line))
        }
        Some("cmd") if args.len() >= 2 => raw(&args[1..]),
        Some("diag") => diag(),
        _ => usage(),
    };
    if let Err(err) = result {
        eprintln!("bt: {err}");
        process::exit(1);
    }
}
