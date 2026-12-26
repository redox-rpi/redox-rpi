//! hci-tcpd: a Bluetooth adapter at the other end of a TCP connection, for
//! tests (redox-rpi #1497 decision 5). Bumble's chip (`partner.py`) on the
//! build host takes the H4 stream; in QEMU the host is 10.0.2.2. It serves
//! the first free `/scheme/hci<n>` and connects at once.
//!
//! Usage: hci-tcpd <host:port>

#[cfg(target_os = "redox")]
fn main() {
    use std::process;

    let Some(address) = std::env::args().nth(1) else {
        eprintln!("usage: hci-tcpd <host:port>");
        process::exit(2);
    };
    if let Err(err) = bt::adapter::serve(tcp::Tcp { address, connected: false }, true) {
        eprintln!("hci-tcpd: {err}");
        process::exit(1);
    }
}

#[cfg(not(target_os = "redox"))]
fn main() {
    eprintln!("hci-tcpd runs on Redox only");
}

#[cfg(target_os = "redox")]
mod tcp {
    use std::fs::File;
    use std::io;
    use std::net::TcpStream;
    use std::os::fd::OwnedFd;

    use bt::adapter::Transport;

    pub struct Tcp {
        pub address: String,
        pub connected: bool,
    }

    impl Transport for Tcp {
        fn kind(&self) -> &'static str {
            "tcp"
        }

        fn start(&mut self, _speed: Option<u32>, log: &mut Vec<String>) -> io::Result<File> {
            let stream = TcpStream::connect(&self.address)?;
            stream.set_nodelay(true)?;
            stream.set_nonblocking(true)?;
            self.connected = true;
            log.push(format!("connected to {}", self.address));
            Ok(File::from(OwnedFd::from(stream)))
        }

        fn stop(&mut self) {
            self.connected = false;
        }

        fn fields(&self) -> Vec<(&'static str, String)> {
            vec![("speed", "-".into())]
        }
    }
}
