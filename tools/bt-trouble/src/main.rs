//! Trial of the TrouBLE Bluetooth LE host on Redox (step 0 of the plan in
//! issue #54): do its timers work, does it talk to the chip through
//! `/scheme/btuart/data`, and can it connect and read a HID device?
//!
//! Usage: `bt-trouble timers | scan [seconds] | hid [seconds]`. `bt up` comes
//! first. `BT_PORT` names another port, `host:port` for TCP (the fake
//! controller without QEMU). Prints counts, no names and no addresses.

mod port;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process;
use std::time::Instant as StdInstant;

use bt_hci::cmd::le::LeSetScanParams;
use bt_hci::controller::{ControllerCmdSync, ExternalController};
use embassy_executor::Executor;
use embassy_futures::select::{select, Either};
use embassy_time::{with_timeout, Duration, Instant, Timer};
use trouble_host::prelude::*;

const HID_SERVICE: u16 = 0x1812;
const REPORT_MAP: u16 = 0x2a4b;
const REPORT: u16 = 0x2a4d;

/// What a scan saw: address, and whether it offers the HID service.
struct Seen(RefCell<BTreeMap<[u8; 6], (Address, bool)>>);

impl EventHandler for Seen {
    fn on_adv_reports(&self, mut reports: LeAdvReportsIter<'_>) {
        while let Some(Ok(report)) = reports.next() {
            let mut key = [0; 6];
            key.copy_from_slice(report.addr.raw());
            let hid = offers_hid(report.data);
            let address = Address::new(report.addr_kind, report.addr);
            self.0.borrow_mut().entry(key).or_insert((address, false)).1 |= hid;
        }
    }
}

/// Whether advertising data lists the HID service (16-bit UUIDs: types 2, 3).
fn offers_hid(mut data: &[u8]) -> bool {
    while let [len, rest @ ..] = data {
        let len = *len as usize;
        if len == 0 || rest.len() < len {
            break;
        }
        if matches!(rest[0], 2 | 3) && rest[1..len].chunks_exact(2).any(|id| id == HID_SERVICE.to_le_bytes()) {
            return true;
        }
        data = &rest[len..];
    }
    false
}

/// 20 waits of 50 ms. A wait that never comes back is what the watchdog in
/// `main` is for.
async fn timers() -> Result<(), String> {
    let (started, mut worst) = (StdInstant::now(), 0);
    for _ in 0..20 {
        let one = StdInstant::now();
        Timer::after(Duration::from_millis(50)).await;
        worst = worst.max(one.elapsed().as_millis());
    }
    let never = with_timeout(Duration::from_millis(100), core::future::pending::<()>()).await;
    println!("timers: 20 waits of 50 ms in {} ms, longest {worst} ms, timeout {}", started.elapsed().as_millis(), if never.is_err() { "fired" } else { "missed" });
    Ok(())
}

async fn host(hid: bool, seconds: u64) -> Result<(), String> {
    let transport: port::Transport = port::open().map_err(|err| err.to_string())?;
    let controller: ExternalController<_, 10> = ExternalController::new(transport);
    run(controller, hid, seconds).await
}

async fn run<C>(controller: C, hid: bool, seconds: u64) -> Result<(), String>
where
    C: Controller + ControllerCmdSync<LeSetScanParams>,
{
    let mut resources: HostResources<DefaultPacketPool, 1, 3> = HostResources::new();
    let stack = trouble_host::new(controller, &mut resources).build();
    let mut runner = stack.runner();
    let seen = Seen(RefCell::new(BTreeMap::new()));
    match select(runner.run_with_handler(&seen), work(&stack, &seen, hid, seconds)).await {
        Either::First(result) => Err(format!("the host stopped: {result:?}")),
        Either::Second(result) => result,
    }
}

async fn work<C>(stack: &Stack<'_, C, DefaultPacketPool>, seen: &Seen, hid: bool, seconds: u64) -> Result<(), String>
where
    C: Controller + ControllerCmdSync<LeSetScanParams>,
{
    let mut central = stack.central();
    let started = Instant::now();
    {
        let mut scanner = Scanner::new(&mut central);
        let config = ScanConfig { active: true, interval: Duration::from_millis(60), window: Duration::from_millis(30), ..Default::default() };
        let _session = scanner.scan(&config).await.map_err(|err| format!("scan: {err:?}"))?;
        println!("scan: started after {} ms", started.elapsed().as_millis());
        Timer::after(Duration::from_secs(seconds)).await;
    }
    // The host stops the scan in the background; a chip may refuse to connect
    // while it scans.
    Timer::after(Duration::from_millis(300)).await;
    let (devices, target) = {
        let seen = seen.0.borrow();
        (seen.len(), seen.values().find(|(_, hid)| *hid).map(|(address, _)| *address))
    };
    println!("scan: {devices} devices, HID {}", if target.is_some() { "found" } else { "none" });
    if !hid {
        return Ok(());
    }
    let target = [target.ok_or("no HID device")?];
    let config = ConnectConfig { connect_params: Default::default(), scan_config: ScanConfig { filter_accept_list: &target, ..Default::default() } };
    let started = Instant::now();
    let conn = with_timeout(Duration::from_secs(10), central.connect(&config)).await.map_err(|_| "connect: no answer")?.map_err(|err| format!("connect: {err:?}"))?;
    println!("connect: ok after {} ms", started.elapsed().as_millis());
    let client = GattClient::<C, DefaultPacketPool, 10>::new(stack, &conn).await.map_err(|err| format!("gatt: {err:?}"))?;
    match select(client.task(), read_hid(&client, seconds)).await {
        Either::First(result) => Err(format!("the GATT client stopped: {result:?}")),
        Either::Second(result) => result,
    }?;
    conn.disconnect();
    Timer::after(Duration::from_millis(500)).await;
    println!("disconnect: {}", if conn.is_connected() { "still connected" } else { "ok" });
    Ok(())
}

async fn read_hid<C: Controller>(client: &GattClient<'_, C, DefaultPacketPool, 10>, seconds: u64) -> Result<(), String> {
    let error = |what: &'static str| move |err| format!("{what}: {err:?}");
    let services = client.services_by_uuid(&Uuid::new_short(HID_SERVICE)).await.map_err(error("services"))?;
    let service = services.first().ok_or("no HID service")?.clone();
    let map: Characteristic<[u8]> = client.characteristic_by_uuid(&service, &Uuid::new_short(REPORT_MAP)).await.map_err(error("report map"))?;
    let mut descriptor = [0; 512];
    let len = client.read_characteristic(&map, &mut descriptor).await.map_err(error("report map"))?;
    println!("hid: report descriptor of {len} bytes, starts with {:02x?}", &descriptor[..len.min(4)]);
    let report: Characteristic<[u8]> = client.characteristic_by_uuid(&service, &Uuid::new_short(REPORT)).await.map_err(error("report"))?;
    // Listen first, then tell the device to send. `subscribe` does it the
    // other way round, and the first report was lost; it also takes a
    // listener of its own, of which there is one.
    let mut listener = client.listen(&report).map_err(error("listen"))?;
    let switch = report.cccd_handle.ok_or("the report cannot notify")?;
    client.write_handle(switch, &[1, 0]).await.map_err(error("subscribe"))?;
    let until = Instant::now() + Duration::from_secs(seconds);
    // The fake controller numbers its reports in the last byte.
    let (mut reports, mut bytes, mut gaps, mut first, mut last) = (0, 0, 0, None, None::<u8>);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        let Ok(data) = with_timeout(left, listener.next()).await else { break };
        reports += 1;
        bytes += data.as_ref().len();
        let number = data.as_ref().last().copied();
        first = first.or(number);
        if let (Some(last), Some(number)) = (last, number) {
            gaps += u32::from(number != last.wrapping_add(1));
        }
        last = number;
    }
    println!("hid: {reports} reports, {bytes} bytes in {seconds} s; by the last byte: first {first:?}, last {last:?}, {gaps} gaps");
    Ok(())
}

#[embassy_executor::task]
async fn main_task(command: String, seconds: u64) {
    let result = match command.as_str() {
        "timers" => timers().await,
        command => host(command == "hid", seconds).await,
    };
    match result {
        Ok(()) => {
            println!("bt-trouble: {command} done");
            process::exit(0);
        }
        Err(err) => {
            eprintln!("bt-trouble: {command} failed: {err}");
            process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().cloned().unwrap_or_default();
    if !matches!(command.as_str(), "timers" | "scan" | "hid") {
        eprintln!("usage: bt-trouble timers | scan [seconds] | hid [seconds]");
        process::exit(2);
    }
    let seconds = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    // Ends the program by the clock, not by a timer: a wait that never comes
    // back must not hang the test.
    std::thread::spawn(move || {
        let started = StdInstant::now();
        while started.elapsed().as_secs() < 60 + 2 * seconds {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        eprintln!("bt-trouble: failed: hangs");
        process::exit(3);
    });
    let executor: &'static mut Executor = Box::leak(Box::new(Executor::new()));
    executor.run(|spawner| spawner.spawn(main_task(command, seconds).unwrap()));
}
