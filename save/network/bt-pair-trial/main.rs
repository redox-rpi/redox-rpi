//! Pairing over Bluetooth LE with TrouBLE (redox-rpi #54, step 3), first as
//! a program of its own: `bt-pair pair KEYS PASSKEY` pairs with the first HID
//! device and stores its key, `bt-pair connect KEYS` comes back with it.
//! `BT_PORT` names the port, `host:port` for TCP.

mod port;
mod rules;
mod store;

use std::cell::RefCell;
use std::path::Path;
use std::{fs, process};

use bt_hci::cmd::le::LeSetScanParams;
use bt_hci::controller::{ControllerCmdSync, ExternalController};
use embassy_crypto_rand as _;
use embassy_crypto_rustcrypto as _;
use embassy_executor::Executor;
use embassy_futures::select::{select, Either};
use embassy_time::{with_timeout, Duration, Timer};
use trouble_host::prelude::*;

const HID_SERVICE: u16 = 0x1812;
const REPORT_MAP: u16 = 0x2a4b;

type Pool = DefaultPacketPool;

struct Seen(RefCell<Option<(Address, u16)>>);

/// One field of advertising data.
fn field(mut data: &[u8], kinds: &[u8]) -> Option<Vec<u8>> {
    while let [len, rest @ ..] = data {
        let len = *len as usize;
        if len == 0 || rest.len() < len {
            return None;
        }
        if kinds.contains(&rest[0]) {
            return Some(rest[1..len].to_vec());
        }
        data = &rest[len..];
    }
    None
}

impl EventHandler for Seen {
    fn on_adv_reports(&self, mut reports: LeAdvReportsIter<'_>) {
        while let Some(Ok(report)) = reports.next() {
            let hid = field(report.data, &[2, 3]).is_some_and(|ids| ids.chunks_exact(2).any(|id| id == HID_SERVICE.to_le_bytes()));
            if hid && self.0.borrow().is_none() {
                let appearance = field(report.data, &[0x19]).and_then(|a| a.try_into().ok()).map_or(0, u16::from_le_bytes);
                *self.0.borrow_mut() = Some((Address::new(report.addr_kind, report.addr), appearance));
            }
        }
    }
}

async fn run<C>(controller: C, args: Vec<String>) -> Result<(), String>
where
    C: Controller + ControllerCmdSync<LeSetScanParams>,
{
    let mut resources: HostResources<Pool, 1, 3> = HostResources::new();
    let stack = trouble_host::new(controller, &mut resources)
        .set_io_capabilities(IoCapabilities::DisplayOnly)
        .build();
    let mut runner = stack.runner();
    let seen = Seen(RefCell::new(None));
    match select(runner.run_with_handler(&seen), work(&stack, &seen, &args)).await {
        Either::First(result) => Err(format!("the host stopped: {result:?}")),
        Either::Second(result) => result,
    }
}

async fn work<C>(stack: &Stack<'_, C, Pool>, seen: &Seen, args: &[String]) -> Result<(), String>
where
    C: Controller + ControllerCmdSync<LeSetScanParams>,
{
    let pairing = args[0] == "pair";
    let mut central = stack.central();
    {
        let mut scanner = Scanner::new(&mut central);
        let config = ScanConfig { active: true, interval: Duration::from_millis(60), window: Duration::from_millis(30), ..Default::default() };
        let _session = scanner.scan(&config).await.map_err(|err| format!("scan: {err:?}"))?;
        for _ in 0..50 {
            Timer::after(Duration::from_millis(100)).await;
            if seen.0.borrow().is_some() {
                break;
            }
        }
    }
    Timer::after(Duration::from_millis(300)).await;
    let (target, appearance) = seen.0.borrow().ok_or("no HID device")?;
    println!("found, appearance {appearance:#x}");
    if !pairing {
        for device in store::load(Path::new(&args[1])).map_err(|err| format!("keys: {err}"))? {
            let level = if device.passkey { SecurityLevel::EncryptedAuthenticated } else { SecurityLevel::Encrypted };
            let addr = Address::new(AddrKind::new(device.kind), BdAddr::new(device.address));
            let identity = Identity { addr, irk: device.irk.and_then(IdentityResolvingKey::from_le_bytes) };
            let bond = BondInformation::new(identity, LongTermKey::from_le_bytes(device.ltk), level, true);
            stack.add_bond_information(bond).map_err(|_| "keys: too many devices")?;
        }
    }
    let targets = [target];
    let config = ConnectConfig { connect_params: Default::default(), scan_config: ScanConfig { filter_accept_list: &targets, ..Default::default() } };
    let conn = with_timeout(Duration::from_secs(10), central.connect(&config)).await.map_err(|_| "connect: no answer")?.map_err(|err| format!("connect: {err:?}"))?;
    println!("connected");
    conn.set_bondable(pairing).map_err(|err| format!("bondable: {err:?}"))?;
    conn.request_security().map_err(|err| format!("security: {err:?}"))?;
    let (level, bond) = loop {
        match with_timeout(Duration::from_secs(40), conn.next()).await.map_err(|_| "pairing: no answer")? {
            ConnectionEvent::PassKeyDisplay(key) => {
                println!("passkey shown");
                fs::write(&args[2], format!("{:06}", key.value())).map_err(|err| err.to_string())?;
            }
            ConnectionEvent::PairingComplete { security_level, bond } => break (security_level, bond),
            ConnectionEvent::PairingFailed(err) => return Err(format!("pairing failed: {err:?}")),
            ConnectionEvent::Disconnected { reason } => return Err(format!("disconnected: {reason:?}")),
            _ => {}
        }
    };
    println!("encrypted, level {level:?}, new key {}", bond.is_some());
    let client = GattClient::<C, Pool, 10>::new(stack, &conn).await.map_err(|err| format!("gatt: {err:?}"))?;
    let map = async {
        let services = client.services_by_uuid(&Uuid::new_short(HID_SERVICE)).await.map_err(|err| format!("services: {err:?}"))?;
        let service = services.first().ok_or("no HID service")?.clone();
        let map: Characteristic<[u8]> = client.characteristic_by_uuid(&service, &Uuid::new_short(REPORT_MAP)).await.map_err(|err| format!("report map: {err:?}"))?;
        let mut data = [0; 512];
        let len = client.read_characteristic(&map, &mut data).await.map_err(|err| format!("report map: {err:?}"))?;
        Ok::<_, String>(data[..len].to_vec())
    };
    let map = match select(client.task(), map).await {
        Either::First(result) => return Err(format!("the GATT client stopped: {result:?}")),
        Either::Second(result) => result?,
    };
    println!("report map of {} bytes", map.len());
    let passkey = level == SecurityLevel::EncryptedAuthenticated;
    let verdict = rules::allowed(passkey, appearance, &map);
    if let (Ok(_), Some(bond)) = (&verdict, &bond) {
        let path = Path::new(&args[1]);
        let mut devices = store::load(path).map_err(|err| format!("keys: {err}"))?;
        let addr = bond.identity.addr;
        let mut address = [0; 6];
        address.copy_from_slice(addr.addr.raw());
        store::add(&mut devices, store::Device {
            kind: addr.kind.as_raw(),
            address,
            ltk: bond.ltk.to_le_bytes(),
            irk: bond.identity.irk.map(|irk| irk.to_le_bytes()),
            passkey,
            appearance,
            name: String::new(),
        });
        store::save(path, &devices).map_err(|err| format!("keys: {err}"))?;
    }
    conn.disconnect();
    Timer::after(Duration::from_millis(300)).await;
    println!("may send {:?}", verdict?);
    Ok(())
}

#[embassy_executor::task]
async fn main_task(args: Vec<String>) {
    let result = async {
        let controller: ExternalController<_, 10> = ExternalController::new(port::open().map_err(|err| err.to_string())?);
        run(controller, args).await
    };
    match result.await {
        Ok(()) => {
            println!("done");
            process::exit(0);
        }
        Err(err) => {
            println!("failed: {err}");
            process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !matches!((args.first().map(String::as_str), args.len()), (Some("pair"), 3) | (Some("connect"), 2)) {
        eprintln!("usage: bt-pair pair KEYS PASSKEY | connect KEYS");
        process::exit(2);
    }
    let executor: &'static mut Executor = Box::leak(Box::new(Executor::new()));
    executor.run(|spawner| spawner.spawn(main_task(args).unwrap()));
}
