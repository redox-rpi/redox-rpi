//! TrouBLE on the chip's port: the commands the chip may lack, the port as
//! TrouBLE reads and writes it (with the classic side split off below it,
//! [`crate::classic`]), and the loop that runs both.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::File;
use std::future::Future;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::pin::pin;
use std::rc::Rc;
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
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use trouble_host::prelude::*;

use crate::classic::{Classic, Out};
use crate::hci::{error, take_packet};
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

/// The chip behind its port, which does not wait in a read or write, and
/// the classic side next to TrouBLE.
pub fn chip<'a>(port: File, unknown: &'a Cell<Option<Opcode>>) -> io::Result<(Chip<'a>, Rc<RefCell<Classic>>)> {
    let out = Rc::new(Out::new(port.try_clone()?));
    let classic = Rc::new(RefCell::new(Classic::new(out.clone())));
    let reader = Reader { port, pending: Vec::new(), le: VecDeque::new(), classic: classic.clone() };
    Ok((Chip { port: ExternalController::new(SerialTransport::new(reader, Writer(out))), unknown }, classic))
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
    BondInformation::new(identity, LongTermKey::from_le_bytes(device.ltk), level(device.passkey), true)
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

/// The non-blocking port as TrouBLE reads it: only TrouBLE's packets; the
/// classic ones go to [`Classic`]. [`block_on`] asks again when data came,
/// so a read that has to wait needs no waker.
pub struct Reader {
    port: File,
    /// Bytes of a packet not yet whole.
    pending: Vec<u8>,
    /// TrouBLE's bytes not yet read.
    le: VecDeque<u8>,
    classic: Rc<RefCell<Classic>>,
}
pub struct Writer(Rc<Out>);

impl embedded_io::ErrorType for Reader {
    type Error = io::Error;
}

impl embedded_io_async::Read for Reader {
    async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        std::future::poll_fn(|cx| loop {
            if !self.le.is_empty() {
                let len = buf.len().min(self.le.len());
                buf.iter_mut().zip(self.le.drain(..len)).for_each(|(b, l)| *b = l);
                return Poll::Ready(Ok(len));
            }
            let mut chunk = [0u8; 1100];
            let len = match self.port.read(&mut chunk) {
                Ok(0) => return Poll::Ready(Err(ErrorKind::UnexpectedEof.into())),
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => return Poll::Pending,
                Err(err) => return Poll::Ready(Err(err)),
                Ok(len) => len,
            };
            self.pending.extend_from_slice(&chunk[..len]);
            while let Some(packet) = take_packet(&mut self.pending) {
                let (le, classic) = self.classic.borrow_mut().take(packet);
                self.le.extend(le.unwrap_or_default());
                if classic {
                    // The classic side waits in another future of the same
                    // poll: poll again.
                    cx.waker().wake_by_ref();
                }
            }
        })
        .await
    }
}

impl embedded_io::ErrorType for Writer {
    type Error = io::Error;
}

impl embedded_io_async::Write for Writer {
    async fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.feed(buf)?;
        Ok(buf.len())
    }

    async fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
