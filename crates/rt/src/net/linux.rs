//! A TCP stream that ends once its own address is taken from this computer. Linux tells the socket nothing and what is
//! sent on it goes nowhere; it tells whoever listens which address went (rtnetlink(7)). Where nobody may listen, the
//! stream stays as Linux has it.

use std::fs::File;
use std::io::{self, Read as _};
use std::net::IpAddr;
use std::os::fd::{AsRawFd as _, FromRawFd as _};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncRead, AsyncWrite, Interest, ReadBuf};
use tokio::net::TcpStream;

type Gone = Pin<Box<dyn Future<Output = ()> + Send>>;

pub struct EndsWithItsAddress {
    tcp: TcpStream,
    until_gone: Option<Gone>,
}

impl EndsWithItsAddress {
    pub(super) fn new(tcp: TcpStream) -> Self {
        let own = tcp.local_addr().map(|own| own.ip());
        let until_gone: Gone = match own.and_then(|own| Ok((own, addresses_taken()?))) {
            Ok((own, told)) => Box::pin(until_taken(own, told)),
            Err(_) => Box::pin(std::future::pending()),
        };
        Self {
            tcp,
            until_gone: Some(until_gone),
        }
    }
}

fn addresses_taken() -> io::Result<AsyncFd<File>> {
    let kind = libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    // SAFETY: three numbers
    let socket = unsafe { libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_ROUTE) };
    if socket < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor opened above, which nothing else holds
    let socket = unsafe { File::from_raw_fd(socket) };
    // SAFETY: numbers alone, each of which may be zero
    let mut heard: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    heard.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    heard.nl_groups = (libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV6_IFADDR) as u32;
    let size = size_of::<libc::sockaddr_nl>() as libc::socklen_t;
    // SAFETY: the socket's own open descriptor, and an address of the size given
    let bound = unsafe { libc::bind(socket.as_raw_fd(), (&raw const heard).cast(), size) };
    if bound < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the file keeps its one descriptor open for as long as it is held here
    Ok(unsafe { AsyncFd::register_with_interest(socket, Interest::READABLE) }?)
}

async fn until_taken(own: IpAddr, told: AsyncFd<File>) {
    let mut message = vec![0; 4096];
    while let Ok(mut ready) = told.readable().await {
        match ready.try_io(|told| told.get_ref().read(&mut message)) {
            Ok(Ok(length)) if takes(&message[..length], own) => return,
            Ok(Ok(_)) | Err(_) => {}
            Ok(Err(_)) => break,
        }
    }
    std::future::pending().await
}

const BEFORE_ATTRIBUTES: usize = size_of::<libc::nlmsghdr>() + size_of::<libc::ifaddrmsg>();
const EACH_STARTS_ON_A_MULTIPLE_OF: usize = 4;

fn takes(told: &[u8], own: IpAddr) -> bool {
    let message_length = |held: &[u8]| Some(u32::from_ne_bytes(*held.first_chunk()?) as usize);
    records(told, message_length).any(|message| {
        let is_taken = number(message, 4) == Some(libc::RTM_DELADDR);
        is_taken && addresses(message).any(|address| address == own)
    })
}

fn addresses(message: &[u8]) -> impl Iterator<Item = IpAddr> {
    let attributes = message.get(BEFORE_ATTRIBUTES..).unwrap_or_default();
    let attribute_length = |held: &[u8]| number(held, 0).map(usize::from);
    records(attributes, attribute_length).filter_map(|attribute| {
        let is_an_address = matches!(number(attribute, 2)?, libc::IFA_ADDRESS | libc::IFA_LOCAL);
        let address = attribute.get(4..).filter(|_| is_an_address)?;
        let short = <[u8; 4]>::try_from(address).map(IpAddr::from);
        short
            .or_else(|_| <[u8; 16]>::try_from(address).map(IpAddr::from))
            .ok()
    })
}

fn number(held: &[u8], at: usize) -> Option<u16> {
    let number = held.get(at..)?.first_chunk()?;
    Some(u16::from_ne_bytes(*number))
}

fn records(
    mut held: &[u8],
    length: impl Fn(&[u8]) -> Option<usize>,
) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let length = length(held).filter(|length| *length > 0)?;
        let record = held.get(..length)?;
        let next = length.next_multiple_of(EACH_STARTS_ON_A_MULTIPLE_OF);
        held = held.get(next..).unwrap_or_default();
        Some(record)
    })
}

impl AsyncRead for EndsWithItsAddress {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        read: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let is_gone = match &mut self.until_gone {
            Some(until_gone) => until_gone.as_mut().poll(cx).is_ready(),
            None => true,
        };
        if is_gone {
            self.until_gone = None;
            return Poll::Ready(Err(io::Error::from_raw_os_error(libc::EADDRNOTAVAIL)));
        }
        Pin::new(&mut self.tcp).poll_read(cx, read)
    }
}

impl AsyncWrite for EndsWithItsAddress {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        written: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.tcp).poll_write(cx, written)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        written: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.tcp).poll_write_vectored(cx, written)
    }

    fn is_write_vectored(&self) -> bool {
        self.tcp.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::FutureExt as _;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    fn told(kind: u16, attributes: &[(u16, &[u8])]) -> Vec<u8> {
        let mut body = vec![0; size_of::<libc::ifaddrmsg>()];
        for (kind, value) in attributes {
            let length = u16::try_from(4 + value.len()).unwrap();
            body.extend([length.to_ne_bytes(), kind.to_ne_bytes()].concat());
            body.extend(*value);
            body.resize(body.len().next_multiple_of(4), 0);
        }
        let length = u32::try_from(size_of::<libc::nlmsghdr>() + body.len()).unwrap();
        let head = [&length.to_ne_bytes()[..], &kind.to_ne_bytes(), &[0; 10]];
        [&head.concat()[..], &body].concat()
    }

    #[test]
    fn the_address_that_was_taken_is_told_from_one_given_and_from_another() {
        const LABEL: u16 = 3;
        let own: IpAddr = "192.168.0.7".parse().unwrap();
        let named: [(u16, &[u8]); 3] = [
            (libc::IFA_ADDRESS, &[192, 168, 0, 7]),
            (libc::IFA_LOCAL, &[192, 168, 0, 7]),
            (LABEL, b"wlan0\0"),
        ];
        let taken = told(libc::RTM_DELADDR, &named);
        assert!(takes(&taken, own));
        assert!(!takes(&taken, "192.168.0.8".parse().unwrap()));
        assert!(!takes(&told(libc::RTM_NEWADDR, &named), own));

        let over_a_tunnel: [(u16, &[u8]); 2] = [
            (libc::IFA_ADDRESS, &[10, 0, 0, 1]),
            (libc::IFA_LOCAL, &[192, 168, 0, 7]),
        ];
        assert!(takes(&told(libc::RTM_DELADDR, &over_a_tunnel), own));

        let own: std::net::Ipv6Addr = "fd99::7".parse().unwrap();
        let octets = own.octets();
        let sixth = told(libc::RTM_DELADDR, &[(libc::IFA_ADDRESS, &octets)]);
        assert!(takes(&sixth, own.into()));
        assert!(takes(&[taken.clone(), sixth].concat(), own.into()));
        for cut in 0..taken.len() {
            assert!(!takes(&taken[..cut], own.into()));
        }
    }

    #[tokio::test]
    async fn a_read_that_waits_ends_as_its_address_goes_and_every_one_after_it_too() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let (tcp, node) = tokio::join!(TcpStream::connect(at), listener.accept());
        let (goes, gone) = futures::channel::oneshot::channel::<()>();
        let mut stream = EndsWithItsAddress {
            tcp: tcp.unwrap(),
            until_gone: Some(gone.map(|_| ()).boxed()),
        };
        let (mut node, _) = node.unwrap();
        node.write_all(b"a").await.unwrap();
        assert_eq!(stream.read_u8().await.unwrap(), b'a');

        let (ended, _) = tokio::join!(stream.read_u8(), async { goes.send(()).unwrap() });
        assert_eq!(ended.unwrap_err().raw_os_error(), Some(libc::EADDRNOTAVAIL));
        node.write_all(b"b").await.unwrap();
        assert!(stream.read_u8().await.is_err());
    }

    #[tokio::test]
    async fn a_stream_whose_address_stays_is_read_and_written_as_before() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let (tcp, node) = tokio::join!(TcpStream::connect(at), listener.accept());
        let (mut stream, (mut node, _)) = (EndsWithItsAddress::new(tcp.unwrap()), node.unwrap());
        stream.write_all(b"asked").await.unwrap();
        let mut asked = [0; 5];
        node.read_exact(&mut asked).await.unwrap();
        node.write_all(&asked).await.unwrap();
        stream.read_exact(&mut asked).await.unwrap();
        assert_eq!(&asked, b"asked");
    }
}
