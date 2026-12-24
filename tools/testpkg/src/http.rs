//! One small file over plain HTTP from the build host in the lab. The
//! packages themselves are fetched and checked by `pkg`.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(20);
/// Far above any index; stops a wrong address from filling the memory.
const MAX_BYTES: u64 = 4 << 20;

pub fn get(url: &str) -> Result<String, String> {
    let (host, path) = split(url)?;
    let address = if host.contains(":") { host.to_owned() } else { format!("{host}:80") };
    let fail = |err: std::io::Error| format!("{url}: {err}");
    let mut stream = TcpStream::connect(address).map_err(fail)?;
    stream.set_read_timeout(Some(TIMEOUT)).map_err(fail)?;
    write!(stream, "GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n").map_err(fail)?;
    let mut answer = String::new();
    stream.take(MAX_BYTES).read_to_string(&mut answer).map_err(fail)?;
    body(&answer).map(str::to_owned).map_err(|err| format!("{url}: {err}"))
}

/// Host (with port) and path of an `http://` address.
fn split(url: &str) -> Result<(&str, &str), String> {
    let rest = url.strip_prefix("http://").ok_or(format!("{url}: only http:// addresses"))?;
    let at = rest.find("/").unwrap_or(rest.len());
    match (&rest[..at], &rest[at..]) {
        ("", _) => Err(format!("{url}: no host")),
        (host, "") => Ok((host, "/")),
        (host, path) => Ok((host, path)),
    }
}

/// The host name alone, as `pkg` names a repository.
pub fn host_name(url: &str) -> Result<&str, String> {
    Ok(split(url)?.0.split(":").next().unwrap_or_default())
}

fn body(answer: &str) -> Result<&str, String> {
    let (head, body) = answer.split_once("\r\n\r\n").ok_or("no HTTP answer")?;
    let status = head.lines().next().unwrap_or_default();
    match status.split(" ").nth(1) {
        Some("200") => Ok(body),
        _ => Err(status.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_an_address() {
        assert_eq!(split("http://192.0.2.1:8080/a/b").unwrap(), ("192.0.2.1:8080", "/a/b"));
        assert_eq!(split("http://host").unwrap(), ("host", "/"));
        assert_eq!(host_name("http://192.0.2.1:8080/a").unwrap(), "192.0.2.1");
        assert!(split("https://host/").is_err());
        assert!(split("http:///x").is_err());
    }

    #[test]
    fn takes_the_body_only_from_a_good_answer() {
        assert_eq!(body("HTTP/1.0 200 OK\r\nA: b\r\n\r\ntext").unwrap(), "text");
        assert_eq!(body("HTTP/1.0 404 Not Found\r\n\r\nx").unwrap_err(), "HTTP/1.0 404 Not Found");
        assert!(body("").is_err());
    }
}
