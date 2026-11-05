//! A native TCP socket's tuning only its OS does: how much of what it was handed it keeps unsent
//! (`TCP_NOTSENT_LOWAT`, on Linux and Apple), so a writer's wait follows the link.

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
