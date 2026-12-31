//! The node's sockets end only on what a connection to it reports: a node that closes or drops the
//! connection ends each one, a way one of them showed to be gone ends them all, and every socket rides
//! a TCP connection the OS keeps alive and the TLS rt decides, whatever providers rustls was built with.
use super::*;
use futures::SinkExt as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

mod coded;
mod kept;

const IDLE: Duration = Duration::from_secs(2);

fn reading_within(base: &str, connect: Duration, idle: Duration) -> crate::Client {
    let nets = |_| Net::new(Some((connect, idle)));
    crate::Client::on(base.to_owned(), crate::session::Session::over(nets))
}

async fn listening() -> (tokio::net::TcpListener, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    (listener, format!("ws://{at}/v1/heads"))
}

/// Answers what the node serves beyond the contract as a node from before the route does.
async fn names_nothing(listener: &tokio::net::TcpListener) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let (mut asked, mut byte) = (Vec::new(), [0; 1]);
    while !asked.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).await.unwrap();
        asked.push(byte[0]);
    }
    let none = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    stream.write_all(none).await.unwrap();
}

#[tokio::test]
async fn a_socket_rides_a_connection_the_os_keeps_alive() {
    let (listener, url) = listening().await;
    let uri: Uri = url.parse().unwrap();
    let stream = reached(&uri).await.unwrap();
    let socket = socket2::SockRef::from(&stream);
    assert!(socket.keepalive().unwrap());
    assert_eq!(
        socket.tcp_keepalive_time().unwrap(),
        TCP_KEEPALIVE_IDLE_AND_INTERVAL
    );
    assert_eq!(
        socket.tcp_keepalive_interval().unwrap(),
        TCP_KEEPALIVE_IDLE_AND_INTERVAL
    );
    drop(listener);
}

#[tokio::test]
async fn a_socket_hands_on_each_message_and_ends_when_the_node_closes_it() {
    let (listener, url) = listening().await;
    let served = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        socket
            .send(Message::Binary(b"head".to_vec()))
            .await
            .unwrap();
        socket.close(None).await.unwrap();
        while socket.next().await.is_some() {}
    });
    let mut kept = Net::new(None).socket_kept(&url, None).await.unwrap();
    let first = kept.next().await;
    assert!(
        matches!(&first, Some(Ok(bytes)) if bytes == b"head"),
        "the first head: {first:?}"
    );
    let ended = kept.next().await;
    assert!(ended.is_none(), "a closed socket went on: {ended:?}");
    served.await.unwrap();
}

#[tokio::test]
async fn a_socket_whose_node_drops_the_connection_ends_as_lost() {
    let (listener, url) = listening().await;
    let served = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        socket
            .send(Message::Binary(b"head".to_vec()))
            .await
            .unwrap();
    });
    let mut kept = Net::new(None).socket_kept(&url, None).await.unwrap();
    assert!(matches!(kept.next().await, Some(Ok(_))), "the first head");
    let lost = kept.next().await;
    assert!(
        matches!(lost, Some(Err(Error::Transport(_)))),
        "a dropped connection kept the socket: {lost:?}"
    );
    assert!(kept.next().await.is_none(), "a lost socket went on");
    served.await.unwrap();
}

#[tokio::test]
async fn a_status_the_node_never_answers_ends_at_the_reads_bound() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (hold, held) = futures::channel::oneshot::channel::<()>();
    let served = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let _ = held.await;
        drop(stream);
    });
    let client = reading_within(&base, IDLE, IDLE);
    let error = client.status().await.err();
    assert!(
        matches!(error, Some(Error::Transport(_))),
        "a status the node never answered was waited on: {error:?}"
    );
    let _ = hold.send(());
    served.await.unwrap();
}

#[tokio::test]
async fn a_way_told_lost_ends_what_every_client_of_its_node_keeps_open_over_it() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let base = format!("http://{at}");
    let (learned, other) = (crate::Client::new(&base), crate::Client::new(&base));
    let answered_once = async {
        let (mut kept, _) = listener.accept().await.unwrap();
        let _ = kept.read(&mut [0; 4096]).await.unwrap();
        let nothing_here = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        kept.write_all(nothing_here).await.unwrap();
        kept
    };
    let (refused, mut kept) = tokio::join!(other.status(), answered_once);
    assert!(refused.is_err());
    let heads = format!("ws://{at}/v1/heads");
    let served = async {
        let (stream, _) = listener.accept().await.unwrap();
        tokio_tungstenite::accept_async(stream).await.unwrap()
    };
    let (socket, _node) = tokio::join!(other.http().socket_kept(&heads, None), served);
    let mut socket = socket.unwrap();

    learned.way_lost();
    assert!(socket.next().await.is_none(), "the node never closed it");
    let over_the_old_connection = async {
        match kept.read(&mut [0; 1]).await {
            Ok(0) | Err(_) => std::future::pending().await,
            Ok(_) => (),
        }
    };
    tokio::select! {
        _ = other.status() => panic!("answered by no one"),
        () = over_the_old_connection => panic!("asked over the way that is gone"),
        _ = listener.accept() => {}
    }
}

#[tokio::test]
async fn a_socket_is_to_leave_the_address_once_a_link_carries_and_that_link_once_it_falls() {
    use crate::ways::tests::{Linking, NODE};
    let base = "https://leaves.invalid";
    let linking = Linking::to(base);
    let mut settled = Settled::by(Some(Went::ToTheAddress(base.to_owned())));
    let mut leaves = settled.leaves();
    assert!(futures::poll!(leaves.next()).is_pending(), "no way is held");
    let opener: Arc<dyn Opener> = linking.clone();
    crate::ways::hold(base, opener.clone(), At::Node(NODE));
    let way = crate::ways::of(base).unwrap();
    way.took(Route::Address);
    linking.stands.send_replace(true);
    assert!(
        futures::poll!(leaves.next()).is_pending(),
        "it carries nothing"
    );
    way.took(Route::Way);
    assert_eq!(leaves.next().await, Some(()));
    assert!(futures::poll!(leaves.next()).is_pending(), "told once");
    drop(settled);
    assert_eq!(
        way.route(),
        Route::Way,
        "the end of a socket at the address says nothing of the way"
    );
    way.took(Route::Undecided);
    linking.stands.send_replace(false);
    assert!(futures::poll!(leaves.next()).is_pending(), "no link stands");
    linking.stands.send_replace(true);
    way.took(Route::Way);
    assert_eq!(leaves.next().await, Some(()));
    let mut leaves = Settled::by(Some(Went::Over(way.clone()))).leaves();
    way.took(Route::Way);
    assert!(
        futures::poll!(leaves.next()).is_pending(),
        "its link stands"
    );
    linking.stands.send_replace(false);
    assert_eq!(leaves.next().await, Some(()));
    assert_eq!(way.route(), Route::Undecided);
    assert!(futures::poll!(leaves.next()).is_pending(), "told once");
    crate::ways::release(base, &opener);
}

#[tokio::test]
async fn heads_end_as_lost_when_the_node_drops_the_connection() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = tokio::spawn(async move {
        names_nothing(&listener).await;
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let head = crate::wire::Head {
            height: 7,
            id: [0; 32],
            time: 0,
        };
        socket
            .send(Message::Binary(abi::encode(&head)))
            .await
            .unwrap();
    });
    let client = crate::Client::new(base);
    client.heard_capabilities(Default::default());
    let mut heads = client.heads_kept().await.unwrap();
    let first = heads.next().await.map(|head| head.map(|head| head.height));
    assert!(matches!(first, Some(Ok(7))), "the first head: {first:?}");
    let lost = heads.next().await.map(|head| head.map(|head| head.height));
    assert!(
        matches!(lost, Some(Err(Error::Transport(_)))),
        "a dropped connection kept the heads: {lost:?}"
    );
    served.await.unwrap();
}

#[tokio::test]
async fn a_changes_stream_whose_node_drops_the_connection_ends_as_lost() {
    let (listener, _) = listening().await;
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = tokio::spawn(async move {
        names_nothing(&listener).await;
        let (stream, _) = listener.accept().await.unwrap();
        drop(tokio_tungstenite::accept_async(stream).await.unwrap());
    });
    let client = crate::Client::new(base);
    client.heard_capabilities(Default::default());
    let mut changes = client.changes("chat").await.unwrap();
    let lost = changes
        .next()
        .await
        .map(|change| change.map(|change| change.height));
    assert!(
        matches!(lost, Some(Err(Error::Transport(_)))),
        "a dropped connection kept a changes stream: {lost:?}"
    );
    served.await.unwrap();
}

#[tokio::test]
async fn a_watch_whose_node_drops_the_connection_ends_as_lost() {
    let (listener, _) = listening().await;
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = tokio::spawn(async move {
        names_nothing(&listener).await;
        let (stream, _) = listener.accept().await.unwrap();
        drop(tokio_tungstenite::accept_async(stream).await.unwrap());
    });
    let client = crate::Client::new(base);
    client.heard_capabilities(Default::default());
    let (_watching, mut heard) = client
        .watch("chat", crate::wire::Writes::Every)
        .await
        .unwrap();
    assert!(matches!(heard.next().await, Some(Ok(crate::Heard::Stands))));
    let lost = heard.next().await.map(|heard| heard.map(|_| ()));
    assert!(
        matches!(lost, Some(Err(Error::Transport(_)))),
        "a dropped connection kept a watch: {lost:?}"
    );
    served.await.unwrap();
}

#[tokio::test]
async fn a_name_that_does_not_resolve_is_this_device_offline_only_where_it_has_no_way_out() {
    let missed = crate::Client::new("http://ducktape.invalid").status().await;
    let as_the_device_is = match is_offline() {
        true => matches!(missed, Err(Error::Offline(_))),
        false => matches!(missed, Err(Error::Unreachable(_))),
    };
    assert!(as_the_device_is, "{missed:?}");
}

#[test]
fn an_address_only_this_device_answers_at_is_no_way_out() {
    let here = IpAddr::from(Ipv4Addr::LOCALHOST);
    assert!(!is_routed(here, here));
}

#[tokio::test]
async fn a_port_nothing_listens_on_is_the_node_away() {
    let missed = crate::Client::new("http://127.0.0.1:9").status().await;
    assert!(matches!(missed, Err(Error::Unreachable(_))), "{missed:?}");
}

#[tokio::test]
async fn a_wss_socket_speaks_its_own_tls_whatever_providers_rustls_was_built_with() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("wss://{}/v1/heads", listener.local_addr().unwrap());
    let hung_up = tokio::spawn(async move { drop(listener.accept().await.unwrap()) });
    let opened = Net::new(None)
        .kept(&url, None, futures::stream::pending())
        .await;
    hung_up.await.unwrap();
    assert!(matches!(opened, Err(Error::Transport(_))));
}
