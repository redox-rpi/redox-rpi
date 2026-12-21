//! TrouBLE on the chip's port: the commands the chip may lack, the port as
//! TrouBLE reads and writes it, and the loop that runs both.

use std::cell::Cell;
use std::fs::File;
use std::future::Future;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use bt_hci::cmd::le::{LeClearResolvingList, LeSetAddrResolutionEnable, LeSetResolvablePrivateAddrTimeout};
use bt_hci::cmd::{self, AsyncCmd, Cmd, Opcode, SyncCmd};
use bt_hci::controller::{Controller, ControllerCmdAsync, ControllerCmdSync, ExternalController};
use bt_hci::param::Error as Refused;
use bt_hci::{data, ControllerToHostPacket, FixedSizeValue, FromHciBytes};
use bt_hci_serial::SerialTransport;
use embassy_crypto_rand as _;
use embassy_crypto_rustcrypto as _;
use embassy_futures::yield_now;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use trouble_host::prelude::*;

use crate::hci::error;
use crate::pair::Seen;
use crate::smp::Side;
use crate::store::Device;

pub type Pool = DefaultPacketPool;
type Port = ExternalController<SerialTransport<NoopRawMutex, Reader, Writer>, 10>;

/// Commands that may be missing. They came after Bluetooth 4.1, the Pi 3B+'s
/// chip refused one of them, and TrouBLE stops when it cannot send them. The
/// first sets the lifetime of private addresses, and we use none. The others
/// let the chip recognize devices that change their address; the
/// [session](crate::session) does that itself.
const OPTIONAL: [Opcode; 3] = [LeSetResolvablePrivateAddrTimeout::OPCODE, LeSetAddrResolutionEnable::OPCODE, LeClearResolvingList::OPCODE];

/// The chip as TrouBLE sees it: an [`OPTIONAL`] command always succeeds.
pub struct Chip<'a> {
    port: Port,
    /// The command the chip did not know, for the error message.
    unknown: &'a Cell<Option<Opcode>>,
    /// Takes what TrouBLE does not tell.
    seen: &'a Seen,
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
        self.seen.pairing_packet(Side::Us, packet.data());
        self.port.write_acl_data(packet).await
    }
    async fn write_sync_data(&self, packet: &data::SyncPacket<'_>) -> Result<(), Self::Error> {
        self.port.write_sync_data(packet).await
    }
    async fn write_iso_data(&self, packet: &data::IsoPacket<'_>) -> Result<(), Self::Error> {
        self.port.write_iso_data(packet).await
    }
    async fn read<'b>(&self, buf: &'b mut Self::Buffer<'_>) -> Result<ControllerToHostPacket<'b>, Self::Error> {
        // TrouBLE takes packets for as long as there are any, and throws away
        // what its queues have no room for: after a busy moment that would be
        // keys. So everybody else gets a turn before each packet; the others
        // wait in the UART driver.
        yield_now().await;
        let packet = self.port.read(buf).await?;
        match &packet {
            ControllerToHostPacket::Acl(acl) => self.seen.pairing_packet(Side::Device, acl.data()),
            ControllerToHostPacket::Event(event) => self.seen.event(event),
            _ => {}
        }
        Ok(packet)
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

/// The chip behind its port, which does not wait in a read or write.
pub fn chip<'a>(port: File, unknown: &'a Cell<Option<Opcode>>, seen: &'a Seen) -> io::Result<Chip<'a>> {
    let reader = Reader(port.try_clone()?);
    Ok(Chip { port: ExternalController::new(SerialTransport::new(reader, Writer(port))), unknown, seen })
}

/// Why TrouBLE ended.
pub fn stopped(err: Option<impl std::fmt::Debug>, unknown: &Cell<Option<Opcode>>) -> io::Error {
    let err = err.map(|err| format!(": {err:?}")).unwrap_or_default();
    let unknown = unknown.get().map(|opcode| format!(", unknown command {:#06x}", opcode.to_raw())).unwrap_or_default();
    error(format!("the Bluetooth host stopped{err}{unknown}"))
}

fn level(passkey: bool) -> SecurityLevel {
    if passkey { SecurityLevel::EncryptedAuthenticated } else { SecurityLevel::Encrypted }
}

/// A paired device as TrouBLE wants it.
pub fn bond(device: &Device) -> BondInformation {
    let addr = Address::new(AddrKind::new(device.kind), BdAddr::new(device.address));
    let identity = Identity { addr, irk: device.irk.and_then(IdentityResolvingKey::from_le_bytes) };
    let mut bond = BondInformation::new(identity, LongTermKey::from_le_bytes(device.ltk), level(device.passkey), true);
    if let Some((ediv, rand)) = device.older {
        (bond.ediv, bond.rand) = (ediv, rand);
    }
    bond
}

/// Wakes [`block_on`] from any thread.
pub struct Bell {
    ear: File,
    button: File,
    rung: AtomicBool,
}

impl Bell {
    pub fn new() -> io::Result<Arc<Self>> {
        let (ear, button) = io::pipe()?;
        let (ear, button) = (OwnedFd::from(ear), OwnedFd::from(button));
        Ok(Arc::new(Self { ear: ear.into(), button: button.into(), rung: AtomicBool::new(false) }))
    }

    pub fn ring(&self) {
        // One byte is enough until it was heard, so the pipe cannot be full.
        if !self.rung.swap(true, Ordering::AcqRel) {
            let _ = (&self.button).write(&[0]);
        }
    }

    /// Takes the byte if there is one.
    fn heard(&self) {
        if self.rung.load(Ordering::Acquire) {
            let _ = (&self.ear).read(&mut [0]);
            // Not a plain store: this must see what was written before a
            // ring that came since the read and found the bell still rung.
            self.rung.swap(false, Ordering::AcqRel);
        }
    }
}

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        self.ring();
    }
}

/// Runs a future on this thread: whenever something woke it, or the port has
/// data, or once a second in case a wake got lost.
pub fn block_on<F: Future>(port: &File, bell: &Arc<Bell>, future: F) -> F::Output {
    let waker = Waker::from(bell.clone());
    let mut future = pin!(future);
    loop {
        bell.heard();
        if let Poll::Ready(result) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
            return result;
        }
        let wait = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = [wait(port.as_raw_fd()), wait(bell.ear.as_raw_fd())];
        // SAFETY: `fds` are two pollfds that live through the call.
        unsafe { libc::poll(fds.as_mut_ptr(), 2, 1000) };
    }
}

/// The non-blocking port as TrouBLE reads it. [`block_on`] asks again when
/// data came, so a read that has to wait needs no waker.
pub struct Reader(File);
pub struct Writer(File);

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
