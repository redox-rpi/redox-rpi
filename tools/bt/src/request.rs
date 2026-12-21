//! The requests btd takes on `/scheme/bt/control`.

pub const MAX_SCAN: u64 = 60;

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// An LE scan of 1 to [`MAX_SCAN`] seconds.
    Scan(u64),
}

pub fn parse_request(text: &str) -> Option<Request> {
    let mut words = text.split_whitespace();
    let request = match (words.next()?, words.next()) {
        ("scan", Some(seconds)) => Request::Scan(seconds.parse().ok().filter(|s| (1..=MAX_SCAN).contains(s))?),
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
        for wrong in ["", "scan", "scan 0", "scan 61", "scan x", "scan 5 6", "pair 1"] {
            assert_eq!(parse_request(wrong), None, "{wrong}");
        }
    }
}
