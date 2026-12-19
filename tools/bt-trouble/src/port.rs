//! The serial port of the chip for TrouBLE: a thread reads it and hands the
//! bytes over through a pipe, writes go straight to the port.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::thread;
use std::time::Duration;

use bt_hci_serial::SerialTransport;
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, NoopRawMutex};
use embassy_sync::pipe::Pipe;

const DATA: &str = "/scheme/btuart/data";

static RECEIVED: Pipe<CriticalSectionRawMutex, 4096> = Pipe::new();

pub type Transport = SerialTransport<NoopRawMutex, Reader, Writer>;

pub struct Reader;
pub struct Writer(Box<dyn Write>);

pub fn open() -> io::Result<Transport> {
    let path = std::env::var("BT_PORT").unwrap_or_else(|_| DATA.into());
    let (mut input, output, fd): (Box<dyn Read + Send>, Box<dyn Write>, RawFd) = if path.contains(':') && !path.starts_with('/') {
        let stream = TcpStream::connect(&path)?;
        stream.set_nodelay(true)?;
        let input = stream.try_clone()?;
        let fd = input.as_raw_fd();
        (Box::new(input), Box::new(stream), fd)
    } else {
        let port = File::options().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(&path)?;
        let input = port.try_clone()?;
        let fd = input.as_raw_fd();
        (Box::new(input), Box::new(port), fd)
    };
    thread::spawn(move || {
        let mut buf = [0; 256];
        loop {
            match input.read(&mut buf) {
                Ok(0) => return,
                Ok(len) => {
                    let mut rest = &buf[..len];
                    while !rest.is_empty() {
                        match RECEIVED.try_write(rest) {
                            Ok(taken) => rest = &rest[taken..],
                            Err(_) => thread::sleep(Duration::from_millis(1)),
                        }
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    let mut port = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                    // SAFETY: `port` is one pollfd that lives through the call.
                    unsafe { libc::poll(&mut port, 1, -1) };
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) => {
                    eprintln!("bt-trouble: {path}: {err}");
                    return;
                }
            }
        }
    });
    Ok(SerialTransport::new(Reader, Writer(output)))
}

impl embedded_io::ErrorType for Reader {
    type Error = io::Error;
}

impl embedded_io_async::Read for Reader {
    async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Ok(RECEIVED.read(buf).await)
    }
}

impl embedded_io::ErrorType for Writer {
    type Error = io::Error;
}

impl embedded_io_async::Write for Writer {
    async fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    async fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
