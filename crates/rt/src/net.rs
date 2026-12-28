//! A native TCP socket's tuning only its OS does: how much it keeps unsent (`TCP_NOTSENT_LOWAT`), and that it
//! ends once its own address is gone (`SO_NOADDRERR` on Apple, `linux`); and a loopback address on this computer
//! that a browser comes back to, listened on for its one request.

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
const TCP_NOTSENT_LOWAT: libc::c_int = libc::TCP_NOTSENT_LOWAT;

#[cfg(any(target_os = "macos", target_os = "ios"))]
const TCP_NOTSENT_LOWAT: libc::c_int = 0x201;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "ios"))]
pub fn unsent_at_most(tcp: &tokio::net::TcpStream, bytes: usize) {
    use std::os::fd::AsRawFd as _;
    let bytes = libc::c_int::try_from(bytes).unwrap_or(libc::c_int::MAX);
    let size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: the socket's own open descriptor, and an int option of the size given
    let _ = unsafe {
        libc::setsockopt(
            tcp.as_raw_fd(),
            libc::IPPROTO_TCP,
            TCP_NOTSENT_LOWAT,
            (&raw const bytes).cast(),
            size,
        )
    };
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios")))]
pub fn unsent_at_most(_: &tokio::net::TcpStream, _: usize) {}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn ending_with_its_address(tcp: tokio::net::TcpStream) -> tokio::net::TcpStream {
    use std::os::fd::AsRawFd as _;
    let on: libc::c_int = 1;
    let size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: the socket's own open descriptor, and an int option of the size given
    let _ = unsafe {
        libc::setsockopt(
            tcp.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_NOADDRERR,
            (&raw const on).cast(),
            size,
        )
    };
    tcp
}

#[cfg(target_os = "linux")]
pub fn ending_with_its_address(tcp: tokio::net::TcpStream) -> linux::EndsWithItsAddress {
    linux::EndsWithItsAddress::new(tcp)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios")))]
pub fn ending_with_its_address(tcp: tokio::net::TcpStream) -> tokio::net::TcpStream {
    tcp
}

const HEAD_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loopback {
    host: &'static str,
    port: u16,
    path: String,
}

impl Loopback {
    pub fn parse(back: &str) -> Option<Self> {
        let rest = back.strip_prefix("http://")?;
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, rest) = rest.split_at(end);
        let (host, port) = authority.rsplit_once(':')?;
        let host = match host {
            "127.0.0.1" => "127.0.0.1",
            "localhost" => "localhost",
            _ => return None,
        };
        let port = port.parse::<u16>().ok().filter(|port| *port != 0)?;
        let path = rest.split(['?', '#']).next().unwrap_or_default();
        let path = match path {
            "" => "/".to_owned(),
            path => path.to_owned(),
        };
        Some(Self { host, port, path })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn bind(&self) -> std::io::Result<std::net::TcpListener> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, self.port))?;
        listener.set_nonblocking(true)?;
        Ok(listener)
    }

    pub async fn returned(
        &self,
        listener: std::net::TcpListener,
        page: &str,
    ) -> std::io::Result<String> {
        use futures::StreamExt as _;
        use futures::future::Either;
        use tokio::io::AsyncWriteExt as _;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let mut asking = futures::stream::FuturesUnordered::new();
        loop {
            let came = std::pin::pin!(listener.accept());
            let read = match asking.is_empty() {
                true => None,
                false => Some(asking.next()),
            };
            let next = match read {
                None => Either::Left(came.await?.0),
                Some(read) => match futures::future::select(came, read).await {
                    Either::Left((came, _)) => Either::Left(came?.0),
                    Either::Right((read, _)) => Either::Right(read),
                },
            };
            let (mut stream, target) = match next {
                Either::Left(stream) => {
                    asking.push(target_of(stream));
                    continue;
                }
                Either::Right(Some(asked)) => asked,
                Either::Right(None) => continue,
            };
            let back = target
                .as_deref()
                .filter(|target| target.split(['?', '#']).next() == Some(self.path.as_str()));
            let Some(target) = back else {
                let _ = stream.write_all(NOT_HERE.as_bytes()).await;
                continue;
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
                page.len()
            );
            stream.write_all(reply.as_bytes()).await?;
            let Loopback { host, port, .. } = self;
            return Ok(format!("http://{host}:{port}{target}"));
        }
    }
}

const NOT_HERE: &str = "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";

async fn target_of(mut stream: tokio::net::TcpStream) -> (tokio::net::TcpStream, Option<String>) {
    use tokio::io::AsyncReadExt as _;
    let mut head = Vec::new();
    let mut read = [0u8; 1024];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < HEAD_BYTES {
        match stream.read(&mut read).await {
            Ok(0) | Err(_) => return (stream, None),
            Ok(count) => head.extend_from_slice(&read[..count]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut line = head.split_whitespace();
    let target = (line.next() == Some("GET"))
        .then(|| line.next())
        .flatten()
        .filter(|target| target.starts_with('/'))
        .map(str::to_owned);
    (stream, target)
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    #[test]
    fn only_an_http_loopback_address_with_a_port_is_listened_on() {
        let parsed = Loopback::parse("http://127.0.0.1:1455/auth/callback");
        assert_eq!(
            parsed,
            Some(Loopback {
                host: "127.0.0.1",
                port: 1455,
                path: "/auth/callback".to_owned(),
            })
        );
        let bare = Loopback::parse("http://localhost:8085").map(|back| back.path);
        assert_eq!(bare.as_deref(), Some("/"));
        assert!(Loopback::parse("https://127.0.0.1:1455/back").is_none());
        assert!(Loopback::parse("http://example.com:1455/back").is_none());
        assert!(Loopback::parse("http://127.0.0.1/back").is_none());
        assert!(Loopback::parse("http://127.0.0.1:0/back").is_none());
    }

    async fn ask(port: u16, asked: &[u8]) -> String {
        let mut tab = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        tab.write_all(asked).await.unwrap();
        let mut shown = String::new();
        tab.read_to_string(&mut shown).await.unwrap();
        shown
    }

    #[tokio::test]
    async fn the_request_back_to_its_path_answers_whatever_else_comes_first() {
        let mut back = Loopback::parse("http://127.0.0.1:1455/back").unwrap();
        back.port = 0;
        let listener = back.bind().unwrap();
        let port = listener.local_addr().unwrap().port();
        back.port = port;
        let held = Loopback::parse(&format!("http://localhost:{port}")).unwrap();
        assert!(held.bind().is_err());
        let browser = async {
            let idle = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            let empty = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            drop(empty);
            let icon = ask(
                port,
                b"GET /favicon.ico HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n",
            )
            .await;
            let asked = b"GET /back?code=7&state=s HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n";
            let shown = ask(port, asked).await;
            drop(idle);
            (icon, shown)
        };
        let (returned, (icon, shown)) =
            tokio::join!(back.returned(listener, "<p>closed</p>"), browser);
        let address = format!("http://127.0.0.1:{port}/back?code=7&state=s");
        assert_eq!(returned.unwrap(), address);
        assert!(icon.starts_with("HTTP/1.1 404"));
        assert!(shown.starts_with("HTTP/1.1 200 OK"));
        assert!(shown.ends_with("<p>closed</p>"));
    }
}
