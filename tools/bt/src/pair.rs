//! Pairing over Bluetooth LE with TrouBLE: find the input devices, pair with
//! the one the user chooses, and check with [`rules`] what it may be.
//!
//! LE Secure Connections only (TrouBLE's `legacy-pairing` is off). We say we
//! have a display and no keyboard, so a keyboard has to type a passkey.
//! Nothing here prints: TrouBLE's types show keys and addresses when
//! formatted, so only its error values are.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use embassy_futures::join::join;
use embassy_futures::select::{select, Either};
use embassy_time::{with_timeout, Duration, Instant, Timer};
use trouble_host::prelude::*;

use crate::classic::{self, Classic};
use crate::hci::{self, printable};
use crate::host::{Chip, Pool};
use crate::lego;
use crate::rules;
use crate::scan::Found;
use crate::session::Owner;
use crate::store::Device;

const HID_SERVICE: u16 = 0x1812;
const REPORT_MAP: u16 = 0x2a4b;
/// The HID specification for LE allows 512 bytes.
const MAX_REPORT_MAP: usize = 512;
const SCAN: Duration = Duration::from_secs(8);
const CHOICE_TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The pairing protocol itself ends after 30 s without an answer.
const PAIR_TIMEOUT: Duration = Duration::from_secs(40);
const GATT_TIMEOUT: Duration = Duration::from_secs(15);

/// A device that a scan found.
pub struct Candidate {
    pub address: Address,
    hid: bool,
    appearance: u16,
    name: String,
    rssi: i8,
    /// The kind of LEGO hub it is, from its manufacturer data.
    lego: Option<&'static str>,
}

impl Candidate {
    /// An input device offers the HID service or says it looks like one.
    fn input(&self) -> bool {
        self.hid || self.appearance >> 6 == 0x3c1 >> 6
    }

    fn kind(&self) -> &'static str {
        rules::kind_name(self.appearance)
    }
}

/// What the scan that runs now has seen.
#[derive(Default)]
pub struct Seen {
    found: RefCell<Vec<Candidate>>,
    reports: Cell<usize>,
}

impl Seen {
    pub fn clear(&self) {
        self.found.borrow_mut().clear();
        self.reports.set(0);
    }

    /// The first address that is the wanted one.
    pub fn address(&self, wanted: impl Fn(&Address) -> bool) -> Option<Address> {
        self.found.borrow().iter().map(|candidate| candidate.address).find(wanted)
    }

    /// The LEGO train hubs: address, kind, signal strength; strongest first.
    pub fn hubs(&self) -> Vec<(Address, &'static str, i8)> {
        let mut hubs: Vec<_> = self.found.borrow().iter().filter_map(|c| Some((c.address, c.lego?, c.rssi))).collect();
        hubs.sort_by_key(|(_, _, rssi)| std::cmp::Reverse(*rssi));
        hubs
    }

    /// As `bt scan` prints it.
    pub fn lines(&self) -> Vec<String> {
        let found = self.found.borrow();
        let devices: BTreeMap<_, _> = found
            .iter()
            .map(|c| (hci::address(c.address.addr.raw()), (c.rssi, Some(c.name.clone()).filter(|name| !name.is_empty()))))
            .collect();
        Found { reports: self.reports.get(), devices }.lines()
    }
}

/// How many devices are kept: advertisers are free to make up addresses.
const MAX_SEEN: usize = 200;

/// The fields of advertising data: type and content.
fn fields(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (len, rest) = data.split_first()?;
        let (kind, content) = rest.get(..*len as usize)?.split_first()?;
        data = &rest[*len as usize..];
        Some((*kind, content))
    })
}

impl EventHandler for Seen {
    fn on_adv_reports(&self, mut reports: LeAdvReportsIter<'_>) {
        let mut seen = self.found.borrow_mut();
        while let Some(Ok(report)) = reports.next() {
            self.reports.set(self.reports.get() + 1);
            let address = Address::new(report.addr_kind, report.addr);
            let index = match seen.iter().position(|candidate| candidate.address == address) {
                Some(index) => index,
                None if seen.len() < MAX_SEEN => {
                    seen.push(Candidate { address, hid: false, appearance: 0, name: String::new(), rssi: 0, lego: None });
                    seen.len() - 1
                }
                None => continue,
            };
            let candidate = &mut seen[index];
            candidate.rssi = report.rssi;
            // The name often comes only in the scan response, so a device is
            // put together from several reports.
            for (kind, content) in fields(report.data) {
                match (kind, content) {
                    (0x02 | 0x03, ids) => candidate.hid |= ids.chunks_exact(2).any(|id| id == HID_SERVICE.to_le_bytes()),
                    (0x19, [low, high]) => candidate.appearance = u16::from_le_bytes([*low, *high]),
                    (0x08 | 0x09, name) => candidate.name = printable(name),
                    (0xff, data) => {
                        if let Some(kind) = lego::system_type(data).and_then(lego::hub_kind) {
                            candidate.lego = Some(kind);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Scans until `enough` or the time is over.
pub async fn scan<'r>(stack: &Stack<'r, Chip<'r>, Pool>, time: Duration, enough: impl Fn() -> bool) -> Result<(), String> {
    let mut central = stack.central();
    let mut scanner = Scanner::new(&mut central);
    let config = ScanConfig { active: true, interval: Duration::from_millis(60), window: Duration::from_millis(30), ..Default::default() };
    let session = scanner.scan(&config).await.map_err(|err| format!("the scan failed: {err:?}"))?;
    let end = Instant::now() + time;
    while Instant::now() < end && !enough() {
        Timer::after(Duration::from_millis(100)).await;
    }
    session.stop().await;
    Ok(())
}

pub async fn connect<'a, 'r>(stack: &'a Stack<'r, Chip<'r>, Pool>, address: Address) -> Result<Connection<'a, Pool>, String> {
    let targets = [address];
    let scan_config = ScanConfig { filter_accept_list: &targets, ..Default::default() };
    let config = ConnectConfig { connect_params: Default::default(), scan_config };
    with_timeout(CONNECT_TIMEOUT, stack.central().connect(&config))
        .await
        .map_err(|_| "the device does not answer; is it still in pairing mode?".to_string())?
        .map_err(|err| format!("cannot connect: {err:?}"))
}

/// Pairs: encrypts the connection with a new key and returns it.
async fn secure(conn: &Connection<'_, Pool>, say: &dyn Fn(String)) -> Result<(SecurityLevel, Option<BondInformation>), String> {
    conn.request_security().map_err(|err| format!("cannot encrypt: {err:?}"))?;
    loop {
        match with_timeout(PAIR_TIMEOUT, conn.next()).await.map_err(|_| "the device gave no answer in time")? {
            ConnectionEvent::PassKeyDisplay(key) => say(format!("passkey {:06}", key.value())),
            ConnectionEvent::PairingComplete { security_level, bond } => return Ok((security_level, bond)),
            ConnectionEvent::PairingFailed(Error::Security(PairingFailedReason::ConfirmValueFailed | PairingFailedReason::PasskeyEntryFailed)) => return Err("the passkey was wrong".into()),
            ConnectionEvent::PairingFailed(err) => return Err(format!("pairing failed: {err:?}")),
            ConnectionEvent::Disconnected { .. } => return Err("the device ended the connection".into()),
            _ => {}
        }
    }
}

/// Encrypts the connection to a paired device with the stored key. The
/// device may ask for it first, for the time `their_turn`.
pub async fn encrypt(conn: &Connection<'_, Pool>, their_turn: Duration, timeout: Duration) -> Result<(), String> {
    let encrypted = async {
        loop {
            match conn.next().await {
                // With a new key: the device has lost the old one.
                ConnectionEvent::PairingComplete { bond: Some(_), .. } => return Err("the device paired again".to_string()),
                ConnectionEvent::PairingComplete { .. } => return Ok(()),
                ConnectionEvent::PairingFailed(err) => return Err(format!("the stored key does not work: {err:?}")),
                ConnectionEvent::Disconnected { .. } => return Err("the device ended the connection".into()),
                _ => {}
            }
        }
    };
    let ask = async {
        Timer::after(their_turn).await;
        if !conn.security_level().is_ok_and(|level| level != SecurityLevel::NoEncryption) {
            let _ = conn.request_security();
        }
        std::future::pending::<()>().await
    };
    match with_timeout(timeout, select(encrypted, ask)).await {
        Ok(Either::First(result)) => result?,
        Ok(Either::Second(())) => {}
        Err(_) => return Err("the device gave no answer in time".into()),
    }
    match conn.security_level() {
        Ok(level) if level != SecurityLevel::NoEncryption => Ok(()),
        _ => Err("the connection is not encrypted".into()),
    }
}

pub type Client<'a, 'r> = GattClient<'a, Chip<'r>, Pool, 10>;

/// Lets the device have the timing it asks for. Some end the connection if
/// nobody answers.
pub async fn agree<'r>(stack: &Stack<'r, Chip<'r>, Pool>, wish: ConnectionParamsRequest) {
    let _ = wish.accept(None, stack).await;
}

async fn report_map<'r>(stack: &Stack<'r, Chip<'r>, Pool>, conn: &Connection<'_, Pool>) -> Result<Vec<u8>, String> {
    let client = GattClient::<Chip<'r>, Pool, 10>::new(stack, conn).await.map_err(|err| format!("cannot ask the device what it is: {err:?}"))?;
    let read = async {
        let services = client.services_by_uuid(&Uuid::new_short(HID_SERVICE)).await.map_err(|err| format!("no input service: {err:?}"))?;
        let service = services.first().ok_or("the device has no input service")?.clone();
        let map: Characteristic<[u8]> =
            client.characteristic_by_uuid(&service, &Uuid::new_short(REPORT_MAP)).await.map_err(|err| format!("no report map: {err:?}"))?;
        let mut data = vec![0; MAX_REPORT_MAP + 1];
        let len = client.read_characteristic(&map, &mut data).await.map_err(|err| format!("cannot read the report map: {err:?}"))?;
        if len > MAX_REPORT_MAP {
            return Err("the report map is too long".to_string());
        }
        data.truncate(len);
        Ok(data)
    };
    match with_timeout(GATT_TIMEOUT, select(client.task(), read)).await {
        Err(_) => Err("the device does not say what it is".into()),
        Ok(Either::First(_)) => Err("the device ended the connection".into()),
        Ok(Either::Second(result)) => result,
    }
}

async fn end(conn: Connection<'_, Pool>) {
    conn.disconnect();
    let _ = with_timeout(Duration::from_secs(1), async {
        while !matches!(conn.next().await, ConnectionEvent::Disconnected { .. }) {}
    })
    .await;
}

/// A device the user chose: LE, or classic from the inquiry.
pub enum Chosen {
    Le(Candidate),
    Classic(classic::Found),
}

/// The inquiry runs while the LE scan does; it is shorter (5 units of 1.28 s).
const INQUIRY_SECONDS: u64 = 6;

/// Lets the user choose one of the input devices nearby, or classic audio
/// devices (#1497 step 3).
pub async fn choose<'r>(stack: &Stack<'r, Chip<'r>, Pool>, seen: &Seen, owner: &dyn Owner, classic: &RefCell<Classic>) -> Result<Chosen, String> {
    seen.clear();
    let (scanned, inquired) = join(scan(stack, SCAN, || false), classic::inquiry(classic, INQUIRY_SECONDS)).await;
    scanned?;
    let mut found: Vec<(i8, String, Chosen)> =
        seen.found.take().into_iter().filter(Candidate::input).map(|c| (c.rssi, format!("{} {}", c.kind(), c.name), Chosen::Le(c))).collect();
    // A chip that refuses the inquiry still pairs LE devices.
    for device in inquired.map(|found| found.into_values()).into_iter().flatten().filter(|d| rules::classic_offered(d.class)) {
        let name = printable(device.name.as_deref().unwrap_or("").as_bytes());
        found.push((device.rssi.unwrap_or(i8::MIN), format!("{} {name}", rules::class_name(device.class)), Chosen::Classic(device)));
    }
    // The nearest first: that is most likely the one in the user's hand.
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if found.is_empty() {
        return Err("no keyboard, mouse, game controller or headphones found; put the device in pairing mode first".into());
    }
    for (i, (_, line, _)) in found.iter().enumerate() {
        owner.say(format!("device {} {line}", i + 1));
    }
    owner.say("choose".into());
    let choice = std::future::poll_fn(|_| owner.choice().map_or(std::task::Poll::Pending, std::task::Poll::Ready));
    let number = with_timeout(CHOICE_TIMEOUT, choice).await.map_err(|_| "no device was chosen")?;
    number.checked_sub(1).and_then(|i| found.into_iter().nth(i)).map(|(_, _, chosen)| chosen).ok_or("there is no device with this number".into())
}

/// Pairs the chosen device and checks what it may be. Returns it with its
/// key, for the caller to store, and the connection.
pub async fn pair<'a, 'r>(stack: &'a Stack<'r, Chip<'r>, Pool>, chosen: &Candidate, owner: &dyn Owner) -> Result<(Device, Connection<'a, Pool>), String> {
    let conn = connect(stack, chosen.address).await?;
    let device = async {
        conn.set_bondable(true).map_err(|err| format!("cannot pair: {err:?}"))?;
        let (level, bond) = secure(&conn, &|line| owner.say(line)).await?;
        let bond = bond.ok_or("the device does not keep the pairing")?;
        let passkey = level == SecurityLevel::EncryptedAuthenticated;
        rules::allowed(passkey, chosen.appearance, &report_map(stack, &conn).await?)?;
        let mut address = [0; 6];
        address.copy_from_slice(bond.identity.addr.addr.raw());
        Ok(Device {
            kind: bond.identity.addr.kind.as_raw(),
            address,
            ltk: bond.ltk.to_le_bytes(),
            irk: bond.identity.irk.map(|irk| irk.to_le_bytes()),
            passkey,
            appearance: chosen.appearance,
            class: 0,
            name: chosen.name.clone(),
        })
    }
    .await;
    match device {
        Ok(device) => Ok((device, conn)),
        Err(err) => {
            end(conn).await;
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fields;

    #[test]
    fn advertising_data() {
        let all = |data: &'static [u8]| fields(data).collect::<Vec<_>>();
        assert_eq!(all(&[2, 1, 5, 3, 0x19, 0xc1, 3]), [(1, &[5][..]), (0x19, &[0xc1, 3][..])]);
        assert_eq!(all(&[2, 1, 5, 9, 9, b'a']), [(1, &[5][..])]);
        assert_eq!(all(&[0, 0, 0]), []);
        assert_eq!(all(&[]), []);
    }
}
