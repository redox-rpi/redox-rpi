//! Pairing over Bluetooth LE with TrouBLE: find the input devices, pair with
//! the one the user chooses, and check with [`rules`] what it may be.
//!
//! LE Secure Connections only (TrouBLE's `legacy-pairing` is off). We say we
//! have a display and no keyboard, so a keyboard has to type a passkey.
//! Nothing here prints: TrouBLE's types show keys and addresses when
//! formatted, so only its error values are.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use bt_hci::cmd::controller_baseband::SetEventMask;
use bt_hci::cmd::link_control::Inquiry;
use bt_hci::event::{EventKind, EventPacket};
use bt_hci::param::EventMask;
use embassy_futures::select::{select, select3, Either, Either3};
use embassy_time::{with_timeout, Duration, Instant, Timer};
use trouble_host::prelude::*;

use crate::hci::{self, printable};
use crate::host::{Chip, Pool};
use crate::keys::KeyMap;
use crate::lego;
use crate::rules;
use crate::scan::Found;
use crate::session::Owner;
use crate::smp::{self, Side, Talk};
use crate::store::Device;

const HID_SERVICE: u16 = 0x1812;
const REPORT_MAP: u16 = 0x2a4b;
const REPORT: u16 = 0x2a4d;
const REPORT_REFERENCE: u16 = 0x2908;
const INPUT: u8 = 1;
/// How many values a HID service may have.
const MAX_VALUES: usize = 32;
/// The HID specification for LE allows 512 bytes.
const MAX_REPORT_MAP: usize = 512;
const SCAN: Duration = Duration::from_secs(8);
/// The search for devices with classic Bluetooth, in units of 1.28 s.
const INQUIRY_LENGTH: u8 = 4;
const INQUIRY_TIMEOUT: Duration = Duration::from_secs(7);
/// The code that every device in pairing mode answers to.
const GENERAL_INQUIRY: [u8; 3] = [0x33, 0x8b, 0x9e];
const CHOICE_TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The pairing protocol itself ends after 30 s without an answer.
/// A keyboard that repeats a held key until this is over, if it went away
/// with the key down. TrouBLE's own value is 8 s.
const LOST_AFTER: Duration = Duration::from_secs(3);
const PAIR_TIMEOUT: Duration = Duration::from_secs(40);
pub const GATT_TIMEOUT: Duration = Duration::from_secs(30);

/// A device that a scan found.
pub struct Candidate {
    pub address: Address,
    hid: bool,
    appearance: u16,
    /// The services it advertises, for `bt pair -v`.
    services: Vec<u16>,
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

    /// What the scan knows, without the name and the address itself.
    fn details(&self) -> String {
        let kind = if self.address.kind == AddrKind::PUBLIC { "public" } else { "random" };
        let services: Vec<_> = self.services.iter().map(|id| format!("{id:04x}")).collect();
        format!("{kind} address, appearance {:#06x}, services {}, {} dBm", self.appearance, if services.is_empty() { "none".into() } else { services.join(" ") }, self.rssi)
    }
}

/// What the scan that runs now has seen.
#[derive(Default)]
pub struct Seen {
    found: RefCell<Vec<Candidate>>,
    reports: Cell<usize>,
    /// What was said in the pairing that runs now.
    talk: Cell<Talk>,
    /// How many input devices answered over classic Bluetooth.
    classic: Cell<usize>,
    inquiry_over: Cell<bool>,
    /// The steps of `bt pair -v` that nobody was told yet; `None` without it.
    steps: RefCell<Option<Vec<String>>>,
}

/// More steps than this wait only if something is wrong.
const MAX_STEPS: usize = 100;

impl Seen {
    pub fn pairing_packet(&self, from: Side, data: &[u8]) {
        let mut talk = self.talk.get();
        talk.hear(from, data);
        self.talk.set(talk);
        if let Some(line) = smp::step(from, data) {
            self.step(|| line);
        }
    }

    pub fn verbose(&self, on: bool) {
        *self.steps.borrow_mut() = on.then(Vec::new);
    }

    /// Notes a step for `bt pair -v`: no name, address, key or passkey.
    pub fn step(&self, line: impl FnOnce() -> String) {
        if let Some(steps) = self.steps.borrow_mut().as_mut().filter(|steps| steps.len() < MAX_STEPS) {
            steps.push(line());
        }
    }

    /// Tells the noted steps to the user and to the log.
    pub fn tell(&self, owner: &dyn Owner) {
        let steps = self.steps.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default();
        for step in steps {
            owner.log(format!("pair: {step}"));
            owner.say(format!("step {step}"));
        }
    }

    /// The events of classic Bluetooth, which TrouBLE ignores.
    pub fn event(&self, event: &EventPacket<'_>) {
        match event.kind {
            EventKind::InquiryResult => self.classic.set(self.classic.get() + input_devices(event.data)),
            EventKind::InquiryComplete => self.inquiry_over.set(true),
            _ => {}
        }
    }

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

/// How many devices in an inquiry result are keyboards, mice or game
/// controllers: the major class "peripheral". The event has arrays: addresses
/// (6 bytes each), page scan modes (1), reserved (2), classes (3), clocks (2).
fn input_devices(event: &[u8]) -> usize {
    let Some((&count, arrays)) = event.split_first() else { return 0 };
    let count = count as usize;
    let classes = arrays.get(count * 9..count * 12).unwrap_or_default();
    classes.chunks_exact(3).filter(|class| class[1] & 0x1f == 5).count()
}

/// Whether an input device in pairing mode is near that only classic
/// Bluetooth finds. Without an answer from the chip: no.
async fn classic_only<'r>(stack: &Stack<'r, Chip<'r>, Pool>, seen: &Seen) -> bool {
    seen.classic.set(0);
    seen.inquiry_over.set(false);
    // TrouBLE's own choice, and the two events of the inquiry.
    let mask = EventMask::new()
        .enable_le_meta(true)
        .enable_conn_request(true)
        .enable_conn_complete(true)
        .enable_hardware_error(true)
        .enable_disconnection_complete(true)
        .enable_encryption_change_v1(true)
        .enable_encryption_key_refresh_complete(true)
        .enable_inquiry_complete(true)
        .enable_inquiry_result(true);
    let inquiry = async {
        stack.command(SetEventMask::new(mask)).await.ok()?;
        stack.command(Inquiry::new(GENERAL_INQUIRY, INQUIRY_LENGTH, 0)).await.ok()?;
        while !seen.inquiry_over.get() {
            Timer::after(Duration::from_millis(100)).await;
        }
        Some(())
    };
    let _ = with_timeout(INQUIRY_TIMEOUT, inquiry).await;
    seen.classic.get() > 0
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
                    seen.push(Candidate { address, hid: false, appearance: 0, services: Vec::new(), name: String::new(), rssi: 0, lego: None });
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
                    (0x02 | 0x03, ids) => {
                        for id in ids.chunks_exact(2).map(|id| u16::from_le_bytes([id[0], id[1]])) {
                            candidate.hid |= id == HID_SERVICE;
                            // An advertiser may send others each time.
                            if !candidate.services.contains(&id) && candidate.services.len() < 16 {
                                candidate.services.push(id);
                            }
                        }
                    }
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
    // TrouBLE's own 80 ms between two reports are slow to type with. Most
    // keyboards ask for their own values later, see `agree`.
    let connect_params = RequestedConnParams {
        min_connection_interval: Duration::from_millis(30),
        max_connection_interval: Duration::from_millis(50),
        supervision_timeout: LOST_AFTER,
        ..Default::default()
    };
    let config = ConnectConfig { connect_params, scan_config };
    with_timeout(CONNECT_TIMEOUT, stack.central().connect(&config))
        .await
        .map_err(|_| "the device does not answer; is it still in pairing mode?".to_string())?
        .map_err(|err| format!("cannot connect: {err:?}"))
}

/// Lets the device have the timing it asks for. Some end the connection if
/// nobody answers.
pub async fn agree<'r>(stack: &Stack<'r, Chip<'r>, Pool>, wish: ConnectionParamsRequest) {
    let _ = wish.accept(None, stack).await;
}

/// How often, every 20 ms, to look whether our refusal was sent.
const REFUSAL_TRIES: usize = 15;

/// What the user is told about the pairing of Bluetooth 4.0 and 4.1.
const OLDER: &str = "This device knows only the older Bluetooth pairing: somebody who records the radio during this pairing can read what it sends later.";

/// What the user is told about a keyboard in a device without a passkey.
const NO_KEYS: &str = "This device gave no passkey: it can be a mouse or game controller, but not type.";

/// The start of an error that [`Talk`] may explain better.
const FAILED: &str = "pairing failed";

/// Pairs: encrypts the connection with a new key and returns it.
async fn secure<'r>(stack: &Stack<'r, Chip<'r>, Pool>, conn: &Connection<'_, Pool>, seen: &Seen, owner: &dyn Owner) -> Result<(SecurityLevel, Option<BondInformation>), String> {
    // Before the user types anything: is this a pairing we want?
    let mut told = false;
    let mut check = || {
        let talk = seen.talk.get();
        if talk.short_key() {
            return Err("the device offers only a short key, which is not safe");
        }
        if talk.older() && !std::mem::replace(&mut told, true) {
            owner.say(format!("note {OLDER}"));
        }
        Ok(())
    };
    conn.request_security().map_err(|err| format!("cannot encrypt: {err:?}"))?;
    loop {
        match with_timeout(PAIR_TIMEOUT, conn.next()).await.map_err(|_| "the device gave no answer in time")? {
            ConnectionEvent::PassKeyDisplay(key) => {
                seen.tell(owner);
                check()?;
                owner.say(format!("passkey {:06}", key.value()));
            }
            ConnectionEvent::PairingComplete { security_level, bond } => {
                check()?;
                return Ok((security_level, bond));
            }
            ConnectionEvent::PairingFailed(Error::Security(PairingFailedReason::ConfirmValueFailed | PairingFailedReason::PasskeyEntryFailed)) => return Err("the passkey was wrong".into()),
            ConnectionEvent::PairingFailed(err) => return Err(format!("{FAILED}: {err:?}")),
            ConnectionEvent::Disconnected { .. } => return Err("the device ended the connection".into()),
            ConnectionEvent::RequestConnectionParams(wish) => agree(stack, wish).await,
            _ => {}
        }
    }
}

/// Encrypts the connection to a paired device with the stored key. The
/// device may ask for it first, for the time `their_turn`.
pub async fn encrypt<'r>(stack: &Stack<'r, Chip<'r>, Pool>, conn: &Connection<'_, Pool>, their_turn: Duration, timeout: Duration) -> Result<(), String> {
    let encrypted = async {
        loop {
            match conn.next().await {
                // With a new key: the device has lost the old one.
                ConnectionEvent::PairingComplete { bond: Some(_), .. } => return Err("the device paired again".to_string()),
                ConnectionEvent::PairingComplete { .. } => return Ok(()),
                ConnectionEvent::PairingFailed(err) => return Err(format!("the stored key does not work: {err:?}")),
                ConnectionEvent::Disconnected { .. } => return Err("the device ended the connection".into()),
                ConnectionEvent::RequestConnectionParams(wish) => agree(stack, wish).await,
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

/// A value that sends reports of keys or of a mouse.
pub struct Source {
    pub handle: u16,
    /// Writing 1 here switches the reports on.
    pub switch: u16,
    pub number: u8,
    pub map: Rc<KeyMap>,
}

/// What the device is: the report maps of its input services in a row, and
/// the values that send keys or mouse movement.
pub async fn inputs(client: &Client<'_, '_>) -> Result<(Vec<u8>, Vec<Source>), String> {
    let (mut maps, mut sources) = (Vec::new(), Vec::new());
    let services = client.services_by_uuid(&Uuid::new_short(HID_SERVICE)).await.map_err(|err| format!("no input service: {err:?}"))?;
    if services.is_empty() {
        return Err("the device has no input service".into());
    }
    for service in &services {
        let values = client.characteristics::<MAX_VALUES>(service).await.map_err(|err| format!("no report map: {err:?}"))?;
        let map = values.iter().find(|value| value.uuid == Uuid::new_short(REPORT_MAP)).ok_or("no report map")?;
        let mut data = vec![0; MAX_REPORT_MAP + 1];
        let len = client.read_handle(map.handle, &mut data).await.map_err(|err| format!("cannot read the report map: {err:?}"))?;
        if len > MAX_REPORT_MAP {
            return Err("the report map is too long".to_string());
        }
        data.truncate(len);
        maps.extend_from_slice(&data);
        // A map that says nothing about either is no error.
        let map = Rc::new(KeyMap::parse(&data).unwrap_or_default());
        for value in values.iter().filter(|value| value.uuid == Uuid::new_short(REPORT)) {
            let Some(switch) = value.cccd_handle else { continue };
            // Which report it is; a device with only one may leave it out.
            let (number, kind) = match client.descriptor_by_uuid::<[u8], [u8]>(value, &Uuid::new_short(REPORT_REFERENCE)).await {
                Ok(reference) => {
                    let mut data = [0; 2];
                    let len = client.read_descriptor(&reference, &mut data).await.map_err(|err| format!("cannot read what a report is: {err:?}"))?;
                    if len < 2 {
                        continue;
                    }
                    (data[0], data[1])
                }
                Err(BleHostError::BleHost(Error::NotFound)) => (0, INPUT),
                Err(err) => return Err(format!("cannot find what a report is: {err:?}")),
            };
            if kind == INPUT && map.has_input(number) {
                sources.push(Source { handle: value.handle, switch, number, map: map.clone() });
            }
        }
    }
    Ok((maps, sources))
}

/// Asks a device that was just paired.
async fn ask<'r>(stack: &Stack<'r, Chip<'r>, Pool>, conn: &Connection<'_, Pool>) -> Result<(Vec<u8>, Vec<Source>), String> {
    let client = Client::new(stack, conn).await.map_err(|err| format!("cannot ask the device what it is: {err:?}"))?;
    // With a real keyboard this takes seconds, and it may want something.
    let events = async {
        loop {
            match conn.next().await {
                ConnectionEvent::Disconnected { .. } => return,
                ConnectionEvent::RequestConnectionParams(wish) => agree(stack, wish).await,
                _ => {}
            }
        }
    };
    match with_timeout(GATT_TIMEOUT, select3(client.task(), events, inputs(&client))).await {
        Err(_) => Err("the device does not say what it is".into()),
        Ok(Either3::First(_) | Either3::Second(())) => Err("the device ended the connection".into()),
        Ok(Either3::Third(result)) => result,
    }
}

async fn end(conn: Connection<'_, Pool>) {
    conn.disconnect();
    let _ = with_timeout(Duration::from_secs(1), async {
        while !matches!(conn.next().await, ConnectionEvent::Disconnected { .. }) {}
    })
    .await;
}

/// Lets the user choose one of the input devices nearby.
pub async fn choose<'r>(stack: &Stack<'r, Chip<'r>, Pool>, seen: &Seen, owner: &dyn Owner) -> Result<Candidate, String> {
    seen.clear();
    scan(stack, SCAN, || false).await?;
    let found = seen.found.take();
    let all = found.len();
    let mut found: Vec<Candidate> = found.into_iter().filter(Candidate::input).collect();
    seen.step(|| format!("scan: {} reports, {all} devices, {} of them input devices", seen.reports.get(), found.len()));
    // The nearest first: that is most likely the one in the user's hand.
    found.sort_by(|a, b| b.rssi.cmp(&a.rssi).then_with(|| a.name.cmp(&b.name)));
    for (i, candidate) in found.iter().enumerate() {
        seen.step(|| format!("device {}: {}", i + 1, candidate.details()));
    }
    seen.tell(owner);
    if found.is_empty() {
        return Err(if classic_only(stack, seen).await {
            "a device nearby has only classic Bluetooth, which is not supported; it has to have Bluetooth LE".into()
        } else {
            "no keyboard, mouse or game controller with Bluetooth LE found; put the device in pairing mode first".into()
        });
    }
    for (i, candidate) in found.iter().enumerate() {
        owner.say(format!("device {} {} {}", i + 1, candidate.kind(), candidate.name));
    }
    owner.say("choose".into());
    let choice = std::future::poll_fn(|_| owner.choice().map_or(std::task::Poll::Pending, std::task::Poll::Ready));
    let number = with_timeout(CHOICE_TIMEOUT, choice).await.map_err(|_| "no device was chosen")?;
    number.checked_sub(1).and_then(|i| found.into_iter().nth(i)).ok_or("there is no device with this number".into())
}

/// Pairs the chosen device and checks what it may be. Returns it with its
/// key, for the caller to store, the connection, and what sends keys.
pub async fn pair<'a, 'r>(stack: &'a Stack<'r, Chip<'r>, Pool>, seen: &Seen, chosen: &Candidate, owner: &dyn Owner) -> Result<(Device, Connection<'a, Pool>, Vec<Source>), String> {
    seen.step(|| format!("connecting to the device with {}", chosen.details()));
    seen.tell(owner);
    let conn = connect(stack, chosen.address).await?;
    seen.step(|| "connected".into());
    let device = async {
        conn.set_bondable(true).map_err(|err| format!("cannot pair: {err:?}"))?;
        seen.talk.set(Talk::default());
        let secured = secure(stack, &conn, seen, owner).await;
        // TrouBLE says that it gave up before it tells the device. Dropping the
        // connection now would drop that packet too.
        for _ in 0..REFUSAL_TRIES {
            if secured.is_ok() || seen.talk.get().ended() || !conn.is_connected() {
                break;
            }
            Timer::after(Duration::from_millis(20)).await;
        }
        let talk = seen.talk.get();
        let ours = match &secured {
            Err(err) if !talk.ended() && err.starts_with(FAILED) => format!("; ended by us: {err}"),
            Err(err) if !talk.ended() => format!("; {err}"),
            _ => String::new(),
        };
        owner.log(format!("pairing: {}{ours}", talk.line()));
        let (level, bond) = secured.map_err(|err| if err.starts_with(FAILED) { talk.why().unwrap_or(err) } else { err })?;
        // In the older pairing the device makes the key, and may not.
        let bond = bond.filter(|bond| bond.is_bonded).ok_or("the device does not keep the pairing")?;
        let passkey = level == SecurityLevel::EncryptedAuthenticated;
        seen.step(|| format!("encrypted, {} a passkey", if passkey { "with" } else { "without" }));
        seen.tell(owner);
        let (maps, sources) = ask(stack, &conn).await?;
        seen.step(|| format!("report maps of {} bytes, {} input reports, {:?}", maps.len(), sources.len(), rules::kinds(&maps)));
        rules::allowed(passkey, &maps)?;
        if !passkey && rules::kinds(&maps).keyboard {
            owner.say(format!("note {NO_KEYS}"));
        }
        let mut address = [0; 6];
        address.copy_from_slice(bond.identity.addr.addr.raw());
        let device = Device {
            kind: bond.identity.addr.kind.as_raw(),
            address,
            ltk: bond.ltk.to_le_bytes(),
            irk: bond.identity.irk.map(|irk| irk.to_le_bytes()),
            passkey,
            appearance: chosen.appearance,
            name: chosen.name.clone(),
            older: talk.older().then_some((bond.ediv, bond.rand)),
        };
        Ok((device, sources))
    }
    .await;
    match device {
        Ok((device, sources)) => Ok((device, conn, sources)),
        Err(err) => {
            end(conn).await;
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fields, input_devices};

    #[test]
    fn classic_devices() {
        let result = |classes: &[[u8; 3]]| {
            let n = classes.len();
            [&[n as u8][..], &vec![0; n * 9], &classes.concat(), &vec![0; n * 2]].concat()
        };
        // A keyboard, a phone, a mouse.
        assert_eq!(input_devices(&result(&[[0x40, 0x25, 0], [0x0c, 0x02, 0x5a], [0x80, 0x25, 0]])), 2);
        assert_eq!(input_devices(&result(&[])), 0);
        assert_eq!(input_devices(&[]), 0);
        assert_eq!(input_devices(&[200, 1, 2]), 0);
    }

    #[test]
    fn advertising_data() {
        let all = |data: &'static [u8]| fields(data).collect::<Vec<_>>();
        assert_eq!(all(&[2, 1, 5, 3, 0x19, 0xc1, 3]), [(1, &[5][..]), (0x19, &[0xc1, 3][..])]);
        assert_eq!(all(&[2, 1, 5, 9, 9, b'a']), [(1, &[5][..])]);
        assert_eq!(all(&[0, 0, 0]), []);
        assert_eq!(all(&[]), []);
    }
}
