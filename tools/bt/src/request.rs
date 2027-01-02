//! The requests btd takes on `/scheme/bt/control`.

pub const MAX_SCAN: u64 = 60;

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// An LE scan of 1 to [`MAX_SCAN`] seconds.
    Scan(u64),
    /// A classic inquiry of 1 to [`MAX_SCAN`] seconds.
    Inquiry(u64),
    /// Look for input devices and pair the one that is chosen.
    Pair,
    /// The answer to `choose` during a pairing.
    Choose(usize),
    /// The paired devices.
    List,
    /// Delete a paired device, by its number in the list.
    Forget(usize),
    /// A test of L2CAP (#1497 step 4): open and close a channel to this PSM
    /// on a paired classic device, `times` times, and send `bytes` each
    /// time to be echoed back (only a test partner echoes).
    L2cap { number: usize, psm: u16, times: u32, bytes: usize },
    /// The SDP records of a paired classic device (#1497 step 5).
    Records(usize),
    /// Play to these headphones (#1497 step 7), or stop (`None`).
    Audio(Option<usize>),
    /// Connect a paired device and leave it to btd again; headphones also
    /// get the sound (#1497 step 9).
    Connect(usize),
    /// Disconnect a paired device and hold it: btd does not connect it again
    /// until `connect` or a restart.
    Disconnect(usize),
    /// Look for LEGO train hubs for 1 to [`MAX_SCAN`] seconds.
    Hubs(u64),
    /// Connect the LEGO train hub whose light flashes and hold it until
    /// `control` is closed.
    Train,
    /// While a train is driven: the power of its motors, -100 to 100.
    Speed(i8),
    /// While a train is driven: brake.
    Stop,
    /// While a train is driven: the hub's battery.
    Battery,
}

impl Request {
    /// Whether it is meant for the train that is driven now.
    pub fn for_train(&self) -> bool {
        matches!(self, Request::Speed(_) | Request::Stop | Request::Battery)
    }
}

/// Most rounds and bytes of one L2CAP test.
pub const MAX_ROUNDS: u32 = 1000;
pub const MAX_BYTES: usize = 65536;

/// A number in decimal, or in hex after 0x.
pub fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

pub fn parse_request(text: &str) -> Option<Request> {
    let mut words = text.split_whitespace();
    let request = match (words.next()?, words.next()) {
        ("scan", Some(seconds)) if words.clone().next() == Some("classic") => {
            words.next();
            Request::Inquiry(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?)
        }
        ("connect", Some(number)) => Request::Connect(number.parse().ok()?),
        ("disconnect", Some(number)) => Request::Disconnect(number.parse().ok()?),
        ("scan", Some(seconds)) => Request::Scan(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?),
        ("inquiry", Some(seconds)) => Request::Inquiry(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?),
        ("pair", None) => Request::Pair,
        ("list", None) => Request::List,
        ("choose", Some(number)) => Request::Choose(number.parse().ok()?),
        ("forget", Some(number)) => Request::Forget(number.parse().ok()?),
        ("records", Some(number)) => Request::Records(number.parse().ok()?),
        ("audio", Some("off")) => Request::Audio(None),
        ("audio", Some(number)) => Request::Audio(Some(number.parse().ok()?)),
        ("l2cap", Some(device)) => {
            let (psm, times, bytes) = (words.next()?, words.next()?, words.next()?);
            Request::L2cap {
                number: device.parse().ok()?,
                // A PSM is odd in its low byte and even in its high byte.
                psm: number(psm).and_then(|p| u16::try_from(p).ok()).filter(|p| p & 0x0101 == 0x0001)?,
                times: number(times).and_then(|t| u32::try_from(t).ok()).filter(|t| (1..=MAX_ROUNDS).contains(t))?,
                bytes: number(bytes).and_then(|b| usize::try_from(b).ok()).filter(|b| *b <= MAX_BYTES)?,
            }
        }
        ("hubs", Some(seconds)) => Request::Hubs(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?),
        ("train", None) => Request::Train,
        ("speed", Some(speed)) => Request::Speed(speed.parse().ok().filter(|s: &i8| (-100..=100).contains(s))?),
        ("stop", None) => Request::Stop,
        ("battery", None) => Request::Battery,
        _ => return None,
    };
    words.next().is_none().then_some(request)
}

#[cfg(test)]
mod tests {
    use super::{parse_request, Request};

    #[test]
    fn requests() {
        assert_eq!(parse_request("scan 5\n"), Some(Request::Scan(5)));
        assert_eq!(parse_request("scan 60"), Some(Request::Scan(60)));
        assert_eq!(parse_request("inquiry 4\n"), Some(Request::Inquiry(4)));
        assert_eq!(parse_request("pair\n"), Some(Request::Pair));
        assert_eq!(parse_request("choose 2"), Some(Request::Choose(2)));
        assert_eq!(parse_request("list"), Some(Request::List));
        assert_eq!(parse_request("forget 1\n"), Some(Request::Forget(1)));
        assert_eq!(parse_request("records 2\n"), Some(Request::Records(2)));
        assert_eq!(parse_request("audio 1\n"), Some(Request::Audio(Some(1))));
        assert_eq!(parse_request("audio off\n"), Some(Request::Audio(None)));
        assert_eq!(parse_request("scan 5 classic\n"), Some(Request::Inquiry(5)));
        assert_eq!(parse_request("connect 2\n"), Some(Request::Connect(2)));
        assert_eq!(parse_request("disconnect 2\n"), Some(Request::Disconnect(2)));
        assert_eq!(parse_request("audio on\n"), None);
        assert_eq!(parse_request("l2cap 1 0x19 50 0\n"), Some(Request::L2cap { number: 1, psm: 0x19, times: 50, bytes: 0 }));
        assert_eq!(parse_request("l2cap 2 1 1 3000"), Some(Request::L2cap { number: 2, psm: 1, times: 1, bytes: 3000 }));
        assert_eq!(parse_request("hubs 5\n"), Some(Request::Hubs(5)));
        assert_eq!(parse_request("train\n"), Some(Request::Train));
        assert_eq!(parse_request("speed -100\n"), Some(Request::Speed(-100)));
        assert_eq!(parse_request("speed 100"), Some(Request::Speed(100)));
        assert_eq!(parse_request("stop"), Some(Request::Stop));
        assert_eq!(parse_request("battery"), Some(Request::Battery));
        assert!(Request::Speed(5).for_train() && Request::Stop.for_train() && !Request::Train.for_train());
        for wrong in ["choose", "choose -1", "forget", "forget x", "list 1", "", "scan", "scan 0", "scan 61", "scan x", "scan 5 6", "pair 1", "hubs", "hubs 0", "hubs 61", "train 1", "speed", "speed 101", "speed -101", "speed x", "stop 1", "battery 1", "inquiry", "inquiry 0", "l2cap 1 0x19 50", "l2cap 1 0x18 1 0", "l2cap 1 0x119 1 0", "l2cap 1 1 0 0", "l2cap 1 1 1001 0", "l2cap 1 1 1 65537"] {
            assert_eq!(parse_request(wrong), None, "{wrong}");
        }
    }
}
