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
}

pub fn parse_request(text: &str) -> Option<Request> {
    let mut words = text.split_whitespace();
    let request = match (words.next()?, words.next()) {
        ("scan", Some(seconds)) => Request::Scan(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?),
        ("inquiry", Some(seconds)) => Request::Inquiry(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?),
        ("pair", None) => Request::Pair,
        ("list", None) => Request::List,
        ("choose", Some(number)) => Request::Choose(number.parse().ok()?),
        ("forget", Some(number)) => Request::Forget(number.parse().ok()?),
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
        for wrong in ["choose", "choose -1", "forget", "forget x", "list 1", "", "scan", "scan 0", "scan 61", "scan x", "scan 5 6", "pair 1", "inquiry", "inquiry 0"] {
            assert_eq!(parse_request(wrong), None, "{wrong}");
        }
    }
}
