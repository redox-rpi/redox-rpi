//! Pairing over Bluetooth LE with TrouBLE: find the input devices, pair with
//! the one the user chooses, and check with [`rules`] what it may be.
//!
//! LE Secure Connections only (TrouBLE's `legacy-pairing` is off). We say we
//! have a display and no keyboard, so a keyboard has to type a passkey.
//! Nothing here prints: TrouBLE's types show keys and addresses when
//! formatted, so only its error values are.

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::future::Future;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use bt_hci::cmd::le::{LeSetAddrResolutionEnable, LeSetResolvablePrivateAddrTimeout};
use bt_hci::cmd::{self, AsyncCmd, Cmd, Opcode, SyncCmd};
use bt_hci::controller::{Controller, ControllerCmdAsync, ControllerCmdSync, ExternalController};
use bt_hci::param::Error as Refused;
use bt_hci::{data, ControllerToHostPacket, FixedSizeValue, FromHciBytes};
use bt_hci_serial::SerialTransport;
use embassy_crypto_rand as _;
use embassy_crypto_rustcrypto as _;
use embassy_futures::select::{select, Either};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_time::{with_timeout, Duration, Instant, Timer};
use trouble_host::prelude::*;

use crate::hci::{error, printable};
use crate::rules;
use crate::store::Device;

type Pool = DefaultPacketPool;
type Port = ExternalController<SerialTransport<NoopRawMutex, Reader, Writer>, 10>;

/// Commands that may be missing. Both came after Bluetooth 4.1, the Pi 3B+'s
/// chip refused one of them, and TrouBLE stops when it cannot send them. The
/// first sets the lifetime of private addresses, and we use none. The second
/// lets the chip recognize devices that change their address; [`come_back`]
/// does that itself.
const OPTIONAL: [Opcode; 2] = [LeSetResolvablePrivateAddrTimeout::OPCODE, LeSetAddrResolutionEnable::OPCODE];

/// The chip as TrouBLE sees it: an [`OPTIONAL`] command always succeeds.
struct Chip<'a> {
    port: Port,
    /// The command the chip did not know, for the error message.
    unknown: &'a Cell<Option<Opcode>>,
}

impl embedded_io::ErrorType for Chip<'_> {
    type Error = <Port as embedded_io::ErrorType>::Error;
}

impl Controller for Chip<'_> {
    type Buffer<'b> = <Port as Controller>::Buffer<'b>;

    fn alloc_buf(&self) -> Result<Self::Buffer<'_>, Self::Error> {
        self.port.alloc_buf()
    }
    async fn write_acl_data(&self, packet: &data::AclPacket<'_>) -> Result<(), Self::Error> {
        self.port.write_acl_data(packet).await
    }
    async fn write_sync_data(&self, packet: &data::SyncPacket<'_>) -> Result<(), Self::Error> {
        self.port.write_sync_data(packet).await
    }
    async fn write_iso_data(&self, packet: &data::IsoPacket<'_>) -> Result<(), Self::Error> {
        self.port.write_iso_data(packet).await
    }
    async fn read<'b>(&self, buf: &'b mut Self::Buffer<'_>) -> Result<ControllerToHostPacket<'b>, Self::Error> {
        self.port.read(buf).await
    }
}

impl<C: SyncCmd<Return: FixedSizeValue>> ControllerCmdSync<C> for Chip<'_> {
    async fn exec(&self, command: &C) -> Result<C::Return, cmd::Error<Self::Error>> {
        let result = ControllerCmdSync::exec(&self.port, command).await;
        if let Err(cmd::Error::Hci(Refused::UNKNOWN_CMD)) = result {
            if OPTIONAL.contains(&C::OPCODE) {
                // Their answer is empty.
                if let Ok((nothing, _)) = C::Return::from_hci_bytes(&[]) {
                    return Ok(nothing);
                }
            }
            self.unknown.set(Some(C::OPCODE));
        }
        result
    }
}

impl<C: AsyncCmd> ControllerCmdAsync<C> for Chip<'_> {
    async fn exec(&self, command: &C) -> Result<(), cmd::Error<Self::Error>> {
        let result = ControllerCmdAsync::exec(&self.port, command).await;
        if let Err(cmd::Error::Hci(Refused::UNKNOWN_CMD)) = result {
            self.unknown.set(Some(C::OPCODE));
        }
        result
    }
}

const HID_SERVICE: u16 = 0x1812;
const REPORT_MAP: u16 = 0x2a4b;
/// The HID specification for LE allows 512 bytes.
const MAX_REPORT_MAP: usize = 512;
const SCAN: Duration = Duration::from_secs(8);
const CHOICE_TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The pairing protocol itself ends after 30 s without an answer.
const PAIR_TIMEOUT: Duration = Duration::from_secs(40);
/// Time to send what ends a connection.
const GOODBYE: Duration = Duration::from_millis(300);
const GATT_TIMEOUT: Duration = Duration::from_secs(15);

/// How a pairing talks to the user. All of them return at once.
pub struct Talk<'a> {
    /// A line for the user: `device <number> <kind> <name>`, `choose`,
    /// `passkey <six digits>`.
    pub say: &'a dyn Fn(String),
    pub choice: &'a dyn Fn() -> Option<usize>,
    pub cancelled: &'a dyn Fn() -> bool,
}

/// Lets the user pair one device. Returns it with its key, for the caller to
/// store; `None` if the user cancelled.
pub fn pair(port: File, talk: &Talk) -> io::Result<Option<Device>> {
    run(port, &[], talk, None)
}

/// Connects to a paired device and encrypts with its stored key, without
/// pairing again.
pub fn reconnect(port: File, device: &Device, cancelled: &dyn Fn() -> bool) -> io::Result<()> {
    let talk = Talk { say: &|_| {}, choice: &|| None, cancelled };
    run(port, std::slice::from_ref(device), &talk, Some(device)).map(|_| ())
}

fn run(port: File, bonds: &[Device], talk: &Talk, known: Option<&Device>) -> io::Result<Option<Device>> {
    let fd = port.as_raw_fd();
    let reader = Reader(port.try_clone()?);
    let unknown = Cell::new(None);
    let chip = Chip { port: ExternalController::new(SerialTransport::new(reader, Writer(port))), unknown: &unknown };
    let mut resources: HostResources<Pool, 1, 3> = HostResources::new();
    let stack = trouble_host::new(chip, &mut resources).set_io_capabilities(IoCapabilities::DisplayOnly).build();
    for device in bonds {
        stack.add_bond_information(bond(device)).map_err(|_| error("too many paired devices".into()))?;
    }
    let mut runner = stack.runner();
    let seen = Seen(RefCell::new(Vec::new()));
    let cancelled = async {
        while !(talk.cancelled)() {
            Timer::after(Duration::from_millis(100)).await;
        }
    };
    let work = async {
        match known {
            None => choose_and_pair(&stack, &seen, talk).await.map(Some),
            Some(_) => come_back(&stack, &seen).await.map(|()| None),
        }
    };
    let work = async {
        let result = match select(work, cancelled).await {
            Either::First(result) => result.map_err(error),
            Either::Second(()) => Ok(None),
        };
        // A connection that was dropped half way: the device is told, or it
        // would wait for us and not advertise.
        Timer::after(GOODBYE).await;
        result
    };
    block_on(fd, async {
        match select(runner.run_with_handler(&seen), work).await {
            Either::First(Err(err)) => {
                let unknown = unknown.get().map(|opcode| format!(", unknown command {:#06x}", opcode.to_raw())).unwrap_or_default();
                Err(error(format!("the Bluetooth host stopped: {err:?}{unknown}")))
            }
            Either::First(Ok(())) => Err(error("the Bluetooth host stopped".into())),
            Either::Second(result) => result,
        }
    })
}

fn level(passkey: bool) -> SecurityLevel {
    if passkey { SecurityLevel::EncryptedAuthenticated } else { SecurityLevel::Encrypted }
}

fn bond(device: &Device) -> BondInformation {
    let addr = Address::new(AddrKind::new(device.kind), BdAddr::new(device.address));
    let identity = Identity { addr, irk: device.irk.and_then(IdentityResolvingKey::from_le_bytes) };
    BondInformation::new(identity, LongTermKey::from_le_bytes(device.ltk), level(device.passkey), true)
}

struct Candidate {
    address: Address,
    hid: bool,
    appearance: u16,
    name: String,
    rssi: i8,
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

struct Seen(RefCell<Vec<Candidate>>);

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
        let mut seen = self.0.borrow_mut();
        while let Some(Ok(report)) = reports.next() {
            let address = Address::new(report.addr_kind, report.addr);
            let index = match seen.iter().position(|candidate| candidate.address == address) {
                Some(index) => index,
                None if seen.len() < MAX_SEEN => {
                    seen.push(Candidate { address, hid: false, appearance: 0, name: String::new(), rssi: 0 });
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
                    _ => {}
                }
            }
        }
    }
}

/// Scans until `enough` or the time is over.
async fn scan(stack: &Stack<'_, Chip<'_>, Pool>, time: Duration, enough: impl Fn() -> bool) -> Result<(), String> {
    let mut central = stack.central();
    let mut scanner = Scanner::new(&mut central);
    let config = ScanConfig { active: true, interval: Duration::from_millis(60), window: Duration::from_millis(30), ..Default::default() };
    let session = scanner.scan(&config).await.map_err(|err| format!("the scan failed: {err:?}"))?;
    let end = Instant::now() + time;
    while Instant::now() < end && !enough() {
        Timer::after(Duration::from_millis(100)).await;
    }
    drop(session);
    // Time for the command that ends the scan.
    Timer::after(Duration::from_millis(200)).await;
    Ok(())
}

async fn connect<'a>(stack: &'a Stack<'_, Chip<'_>, Pool>, address: Address) -> Result<Connection<'a, Pool>, String> {
    let targets = [address];
    let scan_config = ScanConfig { filter_accept_list: &targets, ..Default::default() };
    let config = ConnectConfig { connect_params: Default::default(), scan_config };
    with_timeout(CONNECT_TIMEOUT, stack.central().connect(&config))
        .await
        .map_err(|_| "the device does not answer; is it still in pairing mode?".to_string())?
        .map_err(|err| format!("cannot connect: {err:?}"))
}

/// Encrypts the connection: with the stored key if there is one, else by
/// pairing. Returns the new key.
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

async fn report_map(stack: &Stack<'_, Chip<'_>, Pool>, conn: &Connection<'_, Pool>) -> Result<Vec<u8>, String> {
    let client = GattClient::<Chip<'_>, Pool, 10>::new(stack, conn).await.map_err(|err| format!("cannot ask the device what it is: {err:?}"))?;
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

async fn choose_and_pair(stack: &Stack<'_, Chip<'_>, Pool>, seen: &Seen, talk: &Talk<'_>) -> Result<Device, String> {
    scan(stack, SCAN, || false).await?;
    let mut found: Vec<Candidate> = seen.0.take().into_iter().filter(Candidate::input).collect();
    // The nearest first: that is most likely the one in the user's hand.
    found.sort_by(|a, b| b.rssi.cmp(&a.rssi).then_with(|| a.name.cmp(&b.name)));
    if found.is_empty() {
        return Err("no keyboard, mouse or game controller found; put the device in pairing mode first".into());
    }
    for (i, candidate) in found.iter().enumerate() {
        (talk.say)(format!("device {} {} {}", i + 1, candidate.kind(), candidate.name));
    }
    (talk.say)("choose".into());
    let choice = async {
        loop {
            if let Some(number) = (talk.choice)() {
                return number;
            }
            Timer::after(Duration::from_millis(50)).await;
        }
    };
    let number = with_timeout(CHOICE_TIMEOUT, choice).await.map_err(|_| "no device was chosen")?;
    let chosen = number.checked_sub(1).and_then(|i| found.into_iter().nth(i)).ok_or("there is no device with this number")?;

    let conn = connect(stack, chosen.address).await?;
    let device = async {
        conn.set_bondable(true).map_err(|err| format!("cannot pair: {err:?}"))?;
        let (level, bond) = secure(&conn, talk.say).await?;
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
            name: chosen.name,
        })
    }
    .await;
    end(conn).await;
    device
}

async fn come_back(stack: &Stack<'_, Chip<'_>, Pool>, seen: &Seen) -> Result<(), String> {
    let identity = stack.with_bond_information(|bonds| bonds[0].identity);
    let address = || seen.0.borrow().iter().map(|candidate| candidate.address).find(|address| identity.match_address(address));
    scan(stack, SCAN, || address().is_some()).await?;
    let conn = connect(stack, address().ok_or("the device was not found")?).await?;
    let result = async {
        // A device that lost its key must not get a new one here.
        conn.set_bondable(false).map_err(|err| format!("cannot encrypt: {err:?}"))?;
        let refuse = |_| {};
        match secure(&conn, &refuse).await? {
            (_, None) => report_map(stack, &conn).await.map(|_| ()),
            (_, Some(_)) => Err("the device paired again".into()),
        }
    }
    .await;
    end(conn).await;
    result
}

/// Runs a future on this thread: whenever something woke it, or the port has
/// data, or every 10 ms for the timers.
fn block_on<F: Future>(port: RawFd, future: F) -> F::Output {
    struct Woken(AtomicBool);
    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Release);
        }
    }
    let woken = Arc::new(Woken(AtomicBool::new(false)));
    let waker = Waker::from(woken.clone());
    let mut future = pin!(future);
    loop {
        woken.0.store(false, Ordering::Release);
        if let Poll::Ready(result) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
            return result;
        }
        if !woken.0.load(Ordering::Acquire) {
            let mut port = libc::pollfd { fd: port, events: libc::POLLIN, revents: 0 };
            // SAFETY: `port` is one pollfd that lives through the call.
            unsafe { libc::poll(&mut port, 1, 10) };
        }
    }
}

/// The non-blocking port as TrouBLE reads it. [`block_on`] asks again when
/// data came, so a read that has to wait needs no waker.
struct Reader(File);
struct Writer(File);

impl embedded_io::ErrorType for Reader {
    type Error = io::Error;
}

impl embedded_io_async::Read for Reader {
    async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        std::future::poll_fn(|_| match self.0.read(buf) {
            Ok(0) => Poll::Ready(Err(ErrorKind::UnexpectedEof.into())),
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Poll::Pending,
            result => Poll::Ready(result),
        })
        .await
    }
}

impl embedded_io::ErrorType for Writer {
    type Error = io::Error;
}

impl embedded_io_async::Write for Writer {
    async fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        std::future::poll_fn(|_| match self.0.write(buf) {
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Poll::Pending,
            result => Poll::Ready(result),
        })
        .await
    }

    async fn flush(&mut self) -> io::Result<()> {
        Ok(())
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
