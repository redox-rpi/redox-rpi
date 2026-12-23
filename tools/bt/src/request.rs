//! The requests btd takes on `/scheme/bt/control`.

pub const MAX_SCAN: u64 = 60;

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// An LE scan of 1 to [`MAX_SCAN`] seconds.
    Scan(u64),
    /// Look for input devices and pair the one that is chosen.
    Pair { verbose: bool },
    /// The answer to `choose` during a pairing.
    Choose(usize),
    /// The paired devices.
    List,
    /// Delete a paired device, by its number in the list.
    Forget(usize),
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

pub fn parse_request(text: &str) -> Option<Request> {
    let mut words = text.split_whitespace();
    let request = match (words.next()?, words.next()) {
        ("scan", Some(seconds)) => Request::Scan(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?),
        ("pair", None) => Request::Pair { verbose: false },
        ("pair", Some("verbose")) => Request::Pair { verbose: true },
        ("list", None) => Request::List,
        ("choose", Some(number)) => Request::Choose(number.parse().ok()?),
        ("forget", Some(number)) => Request::Forget(number.parse().ok()?),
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
        assert_eq!(parse_request("pair\n"), Some(Request::Pair { verbose: false }));
        assert_eq!(parse_request("pair verbose\n"), Some(Request::Pair { verbose: true }));
        assert_eq!(parse_request("choose 2"), Some(Request::Choose(2)));
        assert_eq!(parse_request("list"), Some(Request::List));
        assert_eq!(parse_request("forget 1\n"), Some(Request::Forget(1)));
        assert_eq!(parse_request("hubs 5\n"), Some(Request::Hubs(5)));
        assert_eq!(parse_request("train\n"), Some(Request::Train));
        assert_eq!(parse_request("speed -100\n"), Some(Request::Speed(-100)));
        assert_eq!(parse_request("speed 100"), Some(Request::Speed(100)));
        assert_eq!(parse_request("stop"), Some(Request::Stop));
        assert_eq!(parse_request("battery"), Some(Request::Battery));
        assert!(Request::Speed(5).for_train() && Request::Stop.for_train() && !Request::Train.for_train());
        for wrong in ["choose", "choose -1", "forget", "forget x", "list 1", "", "scan", "scan 0", "scan 61", "scan x", "scan 5 6", "pair 1", "hubs", "hubs 0", "hubs 61", "train 1", "speed", "speed 101", "speed -101", "speed x", "stop 1", "battery 1"] {
            assert_eq!(parse_request(wrong), None, "{wrong}");
        }
    }
}
