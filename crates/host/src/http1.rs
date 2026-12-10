//! One HTTP/1.1 request a connection, read and answered by hand: its head, its bearer token,
//! and its body, read only for a caller the server admits. The AX door and the app gateway
//! both serve over it.
use std::io::{BufRead, BufReader, Read, Write};

/// One request as the connection carried it.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub target: String,
    pub bearer: Option<String>,
    pub body: Vec<u8>,
}

pub fn same(given: &str, token: &str) -> bool {
    let same_length = given.len() == token.len();
    let differing = given
        .bytes()
        .zip(token.bytes())
        .fold(0, |diff, (a, b)| diff | (a ^ b));
    same_length & (differing == 0)
}

fn whole_line(reader: &mut impl BufRead, line: &mut String) -> std::io::Result<()> {
    line.clear();
    reader.read_line(line)?;
    match line.ends_with('\n') {
        true => Ok(()),
        false => Err(std::io::ErrorKind::InvalidData.into()),
    }
}

pub fn read_request(
    source: impl Read,
    admits: impl Fn(&str, &str, Option<&str>) -> bool,
) -> std::io::Result<Request> {
    let invalid = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let mut reader = BufReader::new(source);
    let mut line = String::new();
    whole_line(&mut reader, &mut line)?;
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return Err(invalid());
    };
    let (method, target) = (method.to_owned(), target.to_owned());
    let (mut bearer, mut length) = (None, 0u64);
    loop {
        whole_line(&mut reader, &mut line)?;
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("authorization") {
            bearer = value.strip_prefix("Bearer ").map(str::to_owned);
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.parse().map_err(|_| invalid())?;
        }
    }
    let mut request = Request {
        method,
        target,
        bearer,
        body: Vec::new(),
    };
    if !admits(&request.method, &request.target, request.bearer.as_deref()) {
        return Ok(request);
    }
    reader.take(length).read_to_end(&mut request.body)?;
    match request.body.len() as u64 == length {
        true => Ok(request),
        false => Err(invalid()),
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        409 => "Conflict",
        502 => "Bad Gateway",
        _ => "Service Unavailable",
    }
}

pub fn write_reply(
    mut sink: impl Write,
    status: u16,
    headers: &str,
    body: &str,
) -> std::io::Result<()> {
    write!(
        sink,
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
        reason(status),
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "t0ken";

    fn holds_the_token(_: &str, _: &str, bearer: Option<&str>) -> bool {
        same(bearer.unwrap_or_default(), TOKEN)
    }

    #[test]
    fn a_head_has_an_end() {
        let cut = read_request(&b"GET /tree HTTP/1.1\r\nX-Pad: b\r\n"[..], holds_the_token);
        assert!(cut.is_err());
        let body = "b".repeat(64 << 10);
        let near = format!(
            "POST /act HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nX-Pad: {}\r\nContent-Length: {}\r\n\r\n{body}",
            "a".repeat(1 << 20),
            body.len()
        );
        let read = read_request(near.as_bytes(), holds_the_token).unwrap();
        assert_eq!(read.body, body.as_bytes());
    }

    #[test]
    fn a_body_the_server_does_not_admit_is_left_unread() {
        let asked =
            "POST /v1/op HTTP/1.1\r\nAuthorization: Bearer nope\r\nContent-Length: 4\r\n\r\nbody";
        let read = read_request(asked.as_bytes(), holds_the_token).unwrap();
        assert_eq!(read.bearer.as_deref(), Some("nope"));
        assert!(read.body.is_empty());
    }

    #[test]
    fn a_reply_names_its_length_and_closes() {
        let mut written = Vec::new();
        write_reply(&mut written, 404, "", "{}").unwrap();
        let written = String::from_utf8(written).unwrap();
        assert!(
            written.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "{written}"
        );
        assert!(written.contains("Content-Length: 2\r\n"), "{written}");
        assert!(
            written.ends_with("Connection: close\r\n\r\n{}"),
            "{written}"
        );
    }
}
