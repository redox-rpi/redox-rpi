//! The serial port of the chip for TrouBLE: a thread reads it and hands the
//! bytes over through a pipe, writes go straight to the port.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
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
    let (mut input, output): (Box<dyn Read + Send>, Box<dyn Write>) = if path.contains(':') && !path.starts_with('/') {
        let stream = TcpStream::connect(&path)?;
        stream.set_nodelay(true)?;
        (Box::new(stream.try_clone()?), Box::new(stream))
    } else {
        let port = File::options().read(true).write(true).open(&path)?;
        (Box::new(port.try_clone()?), Box::new(port))
    };
    thread::spawn(move || {
        let mut buf = [0; 256];
        loop {
            match input.read(&mut buf) {
                // btuart answers 0 bytes when nothing came for 100 ms.
                Ok(0) => thread::sleep(Duration::from_millis(1)),
                Ok(len) => {
                    let mut rest = &buf[..len];
                    while !rest.is_empty() {
                        match RECEIVED.try_write(rest) {
                            Ok(taken) => rest = &rest[taken..],
                            Err(_) => thread::sleep(Duration::from_millis(1)),
                        }
                    }
                }
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    thread::sleep(Duration::from_millis(1))
                }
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
