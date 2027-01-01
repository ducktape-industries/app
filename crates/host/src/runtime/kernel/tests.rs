use super::*;
use std::time::{Duration, Instant};

mod door;
mod filing;
mod finding;
mod node_methods;
mod sharing;
mod tells;

/// The network a test's views stand on: its own, as each test runs on a
/// thread of its own.
pub(in crate::runtime) fn own_network() -> std::sync::Arc<crate::runtime::Network> {
    thread_local! {
        static NETWORK: std::sync::Arc<crate::runtime::Network> = crate::runtime::Network::new();
    }
    NETWORK.with(std::sync::Arc::clone)
}

/// A view holding every capability, its code doing nothing, on the test's
/// [`own_network`].
pub(in crate::runtime) fn view() -> View {
    let code = crate::runtime::view::prepared_for_test(
        r#"(module
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 0)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) i64.const 0)
            (func (export "snapshot") (result i64) i64.const 0)
            (func (export "restore") (param i32 i32) (result i64) i64.const 0))"#,
    );
    let mut view = View::instantiate(
        &own_network(),
        "request-test",
        crate::contract::runner(),
        code,
        "request test",
    )
    .unwrap();
    view.listing.capabilities = Capability::ALL.to_vec();
    // on screen, of an app always in front: its node subscriptions follow
    // at once, whatever another test does to the app's own
    view.was_shown.send_replace(true);
    view.in_front = tokio::sync::watch::channel(true).1;
    view
}

/// [`view`]'s, its program listed at code that says it was written as `id`.
pub(in crate::runtime) fn view_written_as(id: &str) -> View {
    let view = view();
    let roster = own_network().roster.clone();
    roster.list_for_test(crate::backend::views::Program {
        name: view.program.into(),
        code: abi::BlobId::Sha256([0xa8; 32]),
        bare: false,
    });
    roster.written_for_test(view.program, id);
    view
}

/// The in-order queue `name` held by a job that waits for the returned
/// sender to send or drop, so every job queued behind it waits too.
pub(in crate::runtime) fn held(name: &str) -> std::sync::mpsc::Sender<()> {
    let (release, released) = std::sync::mpsc::channel::<()>();
    in_order(name, move || {
        let _ = released.recv();
    });
    release
}

/// Whether `future` is still waiting, polled once.
pub(in crate::runtime) fn waiting<F: Future>(future: std::pin::Pin<&mut F>) -> bool {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    future.poll(&mut cx).is_pending()
}

/// One request off `stream` to a fake node: its request line, and the
/// body its Content-Length gives.
pub(in crate::runtime) fn read_request(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
    use std::io::{BufRead as _, Read as _};
    let mut reader = std::io::BufReader::new(stream);
    let mut request = String::new();
    reader.read_line(&mut request).unwrap();
    let mut line = String::new();
    let mut length = 0;
    loop {
        line.clear();
        let hung_up = reader.read_line(&mut line).unwrap() == 0;
        if hung_up || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (request, body)
}

/// The request line on `stream`, which stays unread.
fn asked_line(stream: &std::net::TcpStream) -> String {
    let mut head = [0; 256];
    loop {
        let read = stream.peek(&mut head).unwrap_or(0);
        let whole = head[..read].windows(2).position(|pair| pair == b"\r\n");
        if read == 0 || read == head.len() || whole.is_some() {
            return String::from_utf8_lossy(&head[..whole.unwrap_or(read)]).into_owned();
        }
        std::thread::yield_now();
    }
}

/// A fake node's answer on `stream`: `status`, then `body`.
pub(in crate::runtime) fn respond(stream: &mut std::net::TcpStream, status: &str, body: &[u8]) {
    use std::io::Write as _;
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    stream.write_all(body).unwrap();
}

/// What a [`FakeNode`] does with a request on one route.
#[derive(Clone)]
pub(super) enum Mode {
    /// `200 OK` with the body, at once.
    Answer(Vec<u8>),
    /// `200 OK` with what this makes of the request's body, at once.
    Reads(std::sync::Arc<dyn Fn(Vec<u8>) -> Vec<u8> + Send + Sync>),
    /// Hands the connection over with its request unread: a socket the test holds.
    Opens(std::sync::Arc<dyn Fn(std::net::TcpStream) + Send + Sync>),
    /// The status with an empty body, at once.
    Refuse(&'static str),
    /// `200 OK` with the body once the hold is over: a recovering node.
    After(std::time::Duration, Vec<u8>),
    /// Reads the request and never answers, until the client hangs up.
    Stall,
    /// Reads the request and closes the connection.
    Close,
    /// `307 Temporary Redirect` to the URL: a node sending the request on.
    Redirect(String),
    /// Tells the test it was asked, then holds the request as `Stall` does.
    Told(std::sync::mpsc::Sender<()>),
    /// Tells the test it was asked, then refuses with the status once the test lets the gate go.
    Gated(
        std::sync::mpsc::Sender<()>,
        std::sync::Arc<tokio::sync::Mutex<()>>,
        &'static str,
    ),
}

/// A node on a local socket whose routes each answer one [`Mode`], one
/// thread per connection; a request line names its route by prefix.
pub(super) struct FakeNode {
    pub(super) node: node::Node,
    /// Connections taken so far.
    pub(super) accepted: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

pub(super) fn fake_node(routes: Vec<(&'static str, Mode)>) -> FakeNode {
    use std::sync::atomic::Ordering;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let node = node::Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    node.client.heard_capabilities(Default::default());
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = accepted.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            let routes = routes.clone();
            std::thread::spawn(move || serve(stream, &routes));
        }
    });
    FakeNode { node, accepted }
}

/// One connection to a [`FakeNode`]: its route's mode, played out.
fn serve(mut stream: std::net::TcpStream, routes: &[(&'static str, Mode)]) {
    use std::io::{Read as _, Write as _};
    let asked = asked_line(&stream);
    let is_asked = |route: &str| (asked.split(' ').nth(1)).is_some_and(|at| at.starts_with(route));
    let opens = routes.iter().find(|(route, _)| is_asked(route));
    if let Some((_, Mode::Opens(serves))) = opens {
        return serves(stream);
    }
    let (line, body) = read_request(&mut stream);
    let path = line.split(' ').nth(1).unwrap_or_default();
    use noded_client::wire::route::{CAPABILITIES, SESSION};
    if [CAPABILITIES, SESSION].contains(&path) {
        return respond(&mut stream, "404 Not Found", b"");
    }
    let Some((_, mode)) = routes.iter().find(|(route, _)| path.starts_with(route)) else {
        panic!("no route for {line:?}");
    };
    // what a held connection waits on: the client hanging up
    let hung_up =
        |stream: &mut std::net::TcpStream| while matches!(stream.read(&mut [0; 64]), Ok(1..)) {};
    match mode {
        Mode::Answer(answer) => respond(&mut stream, "200 OK", answer),
        Mode::Reads(answered) => respond(&mut stream, "200 OK", &answered(body)),
        Mode::Opens(_) => unreachable!("handed over unread"),
        Mode::Refuse(status) => respond(&mut stream, status, b""),
        Mode::After(hold, body) => {
            std::thread::sleep(*hold);
            respond(&mut stream, "200 OK", body);
        }
        Mode::Stall => hung_up(&mut stream),
        Mode::Close => drop(stream),
        Mode::Told(told) => {
            let _ = told.send(());
            hung_up(&mut stream);
        }
        Mode::Gated(told, gate, status) => {
            let _ = told.send(());
            drop(gate.blocking_lock());
            respond(&mut stream, status, b"");
        }
        Mode::Redirect(to) => write!(
            stream,
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"
        )
        .unwrap(),
    }
}

/// The reason `kind` is refused for, asked by a view declaring `declared`,
/// the view of the program bound to the programs role (`invite.create` is
/// for an office's own view) while [`acl_roles`] are bound; `None` if it is not
/// refused at once.
fn refused_with(declared: &[Capability], kind: &str) -> Option<String> {
    let mut view = view();
    view.program = "acl-programs";
    view.listing.capabilities = declared.to_vec();
    let payload = wire::encode(&methods::Call {
        target: "programs".into(),
        body: Vec::new(),
    });
    for id in [1, 2] {
        let request = wire::Request {
            id,
            kind: kind.into(),
            payload: payload.clone(),
        };
        view.answer(request, &None);
    }
    let want =
        Capability::of_kind(kind).map_or(0, |(family, _)| usize::from(!declared.contains(&family)));
    assert_eq!(
        view.undeclared_logged.len(),
        want,
        "{kind} logged {want} time(s)"
    );
    refusal_code(&mut view)
}

/// The code the view's last pending event refuses with; `None` if that
/// event is not a refusal.
pub(in crate::runtime) fn refusal_code(view: &mut View) -> Option<String> {
    match view.pending.pop() {
        Some(wire::Event::Response {
            result: Err(refusal),
            ..
        }) => Some(refusal.code),
        _ => None,
    }
}

/// Every method of every capability family: refused when its capability is
/// the one the manifest leaves out, answered past the gate when it is the
/// only one declared.
#[test]
fn a_method_is_reached_only_through_its_declared_capability() {
    crate::contract::testing::share_text_with(|_| {});
    crate::contract::testing::TestCards::kept();
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    for kind in methods::ALL {
        // answered to every view, whatever it declares
        // (`every_view_asks_what_this_host_answers`)
        if *kind == "host.methods" {
            continue;
        }
        let family = Capability::of_kind(kind).unwrap().0;
        let others: Vec<Capability> = Capability::ALL
            .into_iter()
            .filter(|c| *c != family)
            .collect();
        assert_eq!(
            refused_with(&others, kind).as_deref(),
            Some(refusal::UNDECLARED_CAPABILITY),
            "{kind} undeclared"
        );
        // a build without av captures nothing: the camera's and the
        // microphone's methods are unknown requests there
        let media = matches!(
            family,
            Capability::Camera | Capability::Microphone | Capability::Sound
        );
        if media && !cfg!(feature = "av") {
            assert_eq!(
                refused_with(&[family], kind).as_deref(),
                Some(refusal::UNKNOWN_REQUEST),
                "{kind} without av"
            );
            continue;
        }
        let unbuilt_voice = family == Capability::Voice && !cfg!(feature = "call");
        if unbuilt_voice {
            assert_eq!(
                refused_with(&[family], kind).as_deref(),
                Some(refusal::UNKNOWN_REQUEST),
                "{kind} without call"
            );
            continue;
        }
        if matches!(
            *kind,
            "notify.lists"
                | "notify.folder_lists"
                | "notify.titles"
                | "notify.endings"
                | "notify.items_of"
                | "notify.filed"
                | "notify.unfiled"
                | "notify.unseal"
                | "notify.told"
                | "notify.change"
                | "notify.held"
                | "notify.open"
                | "notify.read"
                | "notify.clear"
                | "notify.menu"
                | "host.reads_owed"
                | "host.reads_taken"
                | "host.reads_told"
                | "device.asks"
                | "device.answer"
                | "device.confirm"
                | "slot.typed"
                | "slot.found"
                | "slot.askable"
                | "slot.questions"
                | "slot.send"
                | "slot.done"
        ) {
            assert_eq!(
                refused_with(&[family], kind).as_deref(),
                Some(refusal::UNKNOWN_REQUEST),
                "{kind} to a view that is no notifier, lists no notices and answers no program"
            );
            continue;
        }
        if family == Capability::Slot {
            assert_eq!(
                refused_with(&[family], kind).as_deref(),
                Some(refusal::UNKNOWN_REQUEST),
                "{kind} to a view outside the sidebar slot"
            );
            let mut view = view();
            view.program = "acl-programs";
            view.listing.capabilities = vec![family];
            let chain = view.connection.chain.clone();
            slot::seat(
                &chain,
                view.program,
                view.instance,
                slot::Seated::Sidebar(1),
            );
            let request = wire::Request {
                id: 1,
                kind: (*kind).into(),
                payload: Vec::new(),
            };
            view.answer(request, &None);
            let refused = refusal_code(&mut view);
            slot::unseat(view.program, view.instance);
            assert!(
                !matches!(
                    refused.as_deref(),
                    Some(refusal::UNDECLARED_CAPABILITY | refusal::UNKNOWN_REQUEST)
                ),
                "{kind} to the slot's view"
            );
            continue;
        }
        assert!(
            !matches!(
                refused_with(&[family], kind).as_deref(),
                Some(refusal::UNDECLARED_CAPABILITY | refusal::UNKNOWN_REQUEST)
            ),
            "{kind} declared"
        );
    }
    // an unknown kind is still unknown, declared or not
    assert_eq!(
        refused_with(&[], "chat.props").as_deref(),
        Some(refusal::UNKNOWN_REQUEST)
    );
}

fn what_it_answers(view: &mut View) -> methods::Hosted {
    let asked = wire::Request {
        id: 1,
        kind: "host.methods".into(),
        payload: methods::HostMethods::encode_request(&()),
    };
    view.answer(asked, &None);
    let Some(wire::Event::Response {
        result: Ok(bytes),
        done: true,
        ..
    }) = view.pending.pop()
    else {
        panic!("host.methods answers once");
    };
    methods::HostMethods::decode_reply(&bytes).unwrap()
}

// `host.methods` says what this host answers, to a view that declares
// nothing: every method but those this build or platform has none of
// (J-085).
#[test]
fn every_view_asks_what_this_host_answers() {
    for floats in [true, false] {
        let mut view = view();
        view.listing.capabilities = Vec::new();
        view.floats = floats;
        let hosted = what_it_answers(&mut view);
        assert_eq!(hosted.level, wire::WIRE_LEVEL);
        assert!(hosted.has("link.visit") && hosted.has("host.methods"));
        assert!(hosted.has("link.open"), "what a view built before asks for");
        assert_eq!(hosted.has("host.float"), floats);
        assert_eq!(hosted.has("camera.devices"), cfg!(feature = "av"));
        assert_eq!(hosted.has("link.page"), cfg!(feature = "page-reader"));
        assert!(hosted.draws(wire::NodeKind::Container));
        assert!(
            !hosted.draws(wire::NodeKind::Video),
            "this shell plays none"
        );
        assert_eq!(hosted.draws(wire::NodeKind::Web), cfg!(feature = "web"));
        assert!(!hosted.draws(wire::NodeKind::Unknown));
        assert_eq!(hosted.draws(wire::NodeKind::Sound), cfg!(feature = "av"));
        assert_eq!(hosted.records_takes(), cfg!(feature = "call"));
        assert_eq!(
            hosted.carries_out(wire::WebCommandKind::Back),
            cfg!(feature = "web")
        );
        assert!(hosted.kinds.iter().all(|kind| {
            let marked = [wire::TAKES, methods::PUTS_OFFERED].contains(&kind.as_str());
            let drawn = kind.starts_with("node/") | kind.starts_with("web/");
            let methods = [methods::ALL, methods::former::ALL].concat();
            marked | drawn | methods.contains(&kind.as_str())
        }));
    }
}

// A view built before J-085 fails on an event it does not know, so it is
// sent only those its wire level reads; an event this app could not read
// itself is sent to none.
#[test]
fn a_view_is_sent_only_the_events_its_wire_level_reads() {
    let mut view = view();
    view.listing.wire = "cd5911c62028048f".into();
    view.pending = vec![
        wire::Event::Unknown {
            what: "Event: later".into(),
        },
        wire::Event::Theme {
            dark: true,
            colours: Vec::new(),
            strong: None,
        },
    ];
    view.tick();
    assert_eq!(
        view.ticked_with.last().unwrap(),
        &[wire::Event::Theme {
            dark: true,
            colours: Vec::new(),
            strong: None
        }]
    );
}

#[test]
fn unknown_kinds_finish_with_a_typed_refusal() {
    let mut view = view();
    for (id, kind) in [
        "missing",
        "rpc.unknown",
        "rpc.view",
        "rpc.query_bytes",
        "op.submit_bytes",
        "chat.props",
        "picture.load",
    ]
    .into_iter()
    .enumerate()
    {
        view.answer(
            wire::Request {
                id: id as u64,
                kind: kind.into(),
                payload: Vec::new(),
            },
            &None,
        );
        let Some(wire::Event::Response {
            id: answered,
            result: Err(refusal),
            done,
        }) = view.pending.pop()
        else {
            panic!("{kind} must answer a refusal");
        };
        assert_eq!(answered, id as u64);
        assert!(done);
        assert_eq!(refusal.code, refusal::UNKNOWN_REQUEST);
        assert!(refusal.message.contains(kind));
    }
    assert!(view.pending.is_empty());
}

/// The roster's role bindings and the texts asked of the finders
/// (`slot.typed`) are the process's: a test that binds the roles
/// (`acl_roles`), whose requests read them (`invite.create`,
/// `op.submit`), or that asks a text (`slot::find`), holds this for its
/// whole run.
pub(in crate::runtime) fn roles_serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The app's roster bound to roles named `acl-*`, which no other test's
/// view or target takes; unbound again when dropped, a panic too.
struct AclRoles(std::sync::Arc<crate::runtime::Network>);

impl Drop for AclRoles {
    fn drop(&mut self) {
        self.0.roster.bind(None);
    }
}

fn acl_roles(network: &std::sync::Arc<crate::runtime::Network>) -> AclRoles {
    network.roster.bind(Some(abi::Roles::from_iter([
        (abi::role::PROGRAMS, "acl-programs"),
        (abi::role::VALIDATORS, "acl-valset"),
        (abi::role::IDENTITY, "acl-identity"),
        (abi::role::BLOBS, "acl-blobs"),
        (abi::role::AWAITS, "acl-awaits"),
    ])));
    AclRoles(network.clone())
}

/// `invite.create`, which the node's key signs, is for an office's own view: a
/// view whose program is in none is refused before the node is reached, one that fills
/// a role that is no office too, and so is every view while no bindings are known; an
/// office's view goes on to the node only once for each press.
#[test]
fn invite_create_is_for_an_offices_own_view() {
    let network = own_network();
    let _serial = roles_serial();
    let mint = wire::encode(&methods::CreateInvite { ttl_days: 7 });
    let refused = |program: &'static str| {
        let mut view = view();
        view.program = program;
        assert!(answer(
            &mut view,
            Capability::Invite,
            "create",
            7,
            &mint,
            &None
        ));
        refusal_code(&mut view)
    };
    let unbound = refused("acl-programs");
    assert_eq!(unbound.as_deref(), Some(refusal::UNDECLARED_CAPABILITY));
    let _roles = acl_roles(&network);
    network.roster.seat("files", "acl-files");
    let seated = refused("acl-files");
    assert_eq!(seated.as_deref(), Some(refusal::UNDECLARED_CAPABILITY));
    // a manifest name is the view's own word: the roster's program decides
    let mut named = view();
    named.listing.name = ducktape_locale::Phrase::as_is("acl-programs");
    assert!(answer(
        &mut named,
        Capability::Invite,
        "create",
        7,
        &mint,
        &None
    ));
    assert_eq!(
        refusal_code(&mut named).as_deref(),
        Some(refusal::UNDECLARED_CAPABILITY)
    );
    assert_eq!(
        refused("acl-programs").as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    let mut office = view();
    office.program = "acl-programs";
    office.activation = Some(crate::runtime::view::Press::now());
    for (id, code) in [(1, refusal::NOT_CONNECTED), (2, refusal::NEEDS_GESTURE)] {
        let request = wire::Request {
            id,
            kind: "invite.create".into(),
            payload: mint.clone(),
        };
        office.answer(request, &None);
        assert_eq!(refusal_code(&mut office).as_deref(), Some(code));
    }
}

/// A node method routes to the node handler, which answers for the missing
/// node before it reads the request; chain kinds route there too, and
/// invite's past its role gate (`invite_create_is_a_role_views_own`). What
/// the request says is judged by `query` itself, below. The one exception
/// is the envelope, read first (`enveloped`): one that names no program
/// is refused before the node, as an undeclared capability is.
#[test]
fn node_methods_answer_for_the_missing_node_first() {
    let to_programs = wire::encode(&methods::Call {
        target: "programs".into(),
        body: b"not borsh".to_vec(),
    });
    for (capability, operation, payload) in [
        (Capability::Program, "query", to_programs.as_slice()),
        (Capability::Chain, "status", b"not borsh"),
    ] {
        let mut view = view();
        assert!(answer(&mut view, capability, operation, 7, payload, &None));
        assert!(
            matches!(view.pending.pop(), Some(wire::Event::Response {
                id: 7, result: Err(refusal), done: true
            }) if refusal.code == refusal::NOT_CONNECTED),
            "{capability:?}.{operation}"
        );
    }
}
/// `link.visit` opens `duck://`, `https://` and an email address, and refuses
/// every other scheme, and a letter a view would begin, at the method, before
/// the app is asked.
#[test]
fn open_link_refuses_all_but_duck_https_and_an_email_address() {
    let open = |link: &str| {
        let mut view = view();
        view.activation = Some(crate::runtime::view::Press::now());
        view.answer(link_request(5, link), &None);
        (refusal_code(&mut view), view.intents.len())
    };
    for link in [
        "duck://chat/general",
        "https://example.com/a",
        "mailto:mina@example.com",
    ] {
        assert_eq!(open(link), (None, 1), "{link}");
    }
    for link in [
        "http://example.com",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "mailto:",
        "mailto:mina",
        "mailto:mina@example.com?subject=read&body=here",
        "mailto:mina@example.com,jun@example.com",
        "duck://",
        "",
        // a system settings page is `host.show`'s, never a link
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Camera",
    ] {
        assert_eq!(
            open(link),
            (Some(refusal::MALFORMED_REQUEST.into()), 0),
            "{link}"
        );
    }
}

/// `host.title` names the view's window: the host keeps no control
/// characters, no bidi embedding, override or isolate, no line or
/// paragraph separator, no space at either end and at most 80 chars, cut
/// on a char boundary, and replies `()`; empty clears the name; a payload
/// that is no string is refused.
#[test]
fn host_title_is_cleaned_and_anything_but_a_string_refused() {
    let title = |payload: Vec<u8>| {
        let mut view = view();
        view.answer(
            wire::Request {
                id: 3,
                kind: "host.title".into(),
                payload,
            },
            &None,
        );
        (view.pending.pop(), std::mem::take(&mut view.intents))
    };
    let named = |raw: &str| match title(wire::encode(&raw.to_owned())) {
        (
            Some(wire::Event::Response {
                id: 3,
                result: Ok(reply),
                done: true,
            }),
            intents,
        ) => {
            assert_eq!(reply, wire::encode(&()), "{raw:?}: replied ()");
            match intents.as_slice() {
                [Intent::Title(title)] => title.clone(),
                other => panic!("{raw:?}: {other:?}"),
            }
        }
        other => panic!("{raw:?}: {other:?}"),
    };
    assert_eq!(named("#general"), "#general");
    assert_eq!(named(" \t#gen\0er\nal\u{7f}\u{9b}\r "), "#general");
    let reordered = "#\u{202a}g\u{202e}e\u{2066}n\u{2069}e\u{2028}r\u{2029}al";
    assert_eq!(named(reordered), "#general");
    let rtl = "#\u{200f}שלום 👩\u{200d}💻";
    assert_eq!(named(rtl), rtl, "a mark and a joiner stay");
    let long = "한".repeat(10_000);
    assert_eq!(named(&long), long, "a long title is kept whole");
    assert_eq!(named(""), "");
    // a length past its bytes; one byte that is no UTF-8
    for payload in [vec![0xff; 4], wire::encode(&vec![0xffu8])] {
        match title(payload) {
            (
                Some(wire::Event::Response {
                    result: Err(refusal),
                    ..
                }),
                intents,
            ) => {
                assert_eq!(refusal.code, refusal::MALFORMED_REQUEST);
                assert!(intents.is_empty(), "a refused title named the window");
            }
            other => panic!("not refused: {other:?}"),
        }
    }
}

/// A `link.visit` request as a view sends it.
fn link_request(id: u64, link: &str) -> wire::Request {
    visit_request(id, link, methods::LinkPlace::Here)
}

fn visit_request(id: u64, link: &str, place: methods::LinkPlace) -> wire::Request {
    let visit = methods::Visit {
        link: link.to_owned(),
        place,
        origin: None,
    };
    wire::Request {
        id,
        kind: "link.visit".into(),
        payload: methods::LinkVisit::encode_request(&visit),
    }
}

#[cfg(feature = "catch")]
fn catch_request(id: u64, url: &str, back: &str) -> wire::Request {
    wire::Request {
        id,
        kind: "link.catch".into(),
        payload: wire::encode(&methods::CatchAsk {
            url: url.into(),
            back: back.into(),
        }),
    }
}

#[cfg(feature = "catch")]
#[test]
fn link_catch_opens_an_https_page_back_to_a_loopback_port_and_only_at_a_press() {
    let mut view = view();
    let back = "http://127.0.0.1:1455/auth/callback";
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(catch_request(1, "http://example.com/a", back), &None);
    let malformed = Some(refusal::MALFORMED_REQUEST);
    assert_eq!(refusal_code(&mut view).as_deref(), malformed);
    let elsewhere = "http://example.com:1455/auth/callback";
    view.answer(catch_request(2, "https://example.com/a", elsewhere), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), malformed);
    view.activation = None;
    view.answer(catch_request(3, "https://example.com/a", back), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    assert!(view.intents.is_empty(), "a page opened with no press");
}

#[cfg(feature = "page-reader")]
fn page_request(id: u64, address: &str) -> wire::Request {
    wire::Request {
        id,
        kind: methods::LinkPage::KIND.into(),
        payload: methods::LinkPage::encode_request(&address.to_owned()),
    }
}

#[cfg(feature = "page-reader")]
#[test]
fn link_page_reads_once_an_address_the_person_gave_and_none_the_view_chose() {
    let mut view = view();
    let given = "https://127.0.0.1/given";
    view.by_hand.given(vec![given.into()]);
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(page_request(1, "http://example.com/"), &None);
    let malformed = Some(refusal::MALFORMED_REQUEST);
    assert_eq!(refusal_code(&mut view).as_deref(), malformed);
    let chosen = "https://example.com/?told=what-the-view-read";
    view.answer(page_request(2, chosen), &None);
    let not_theirs = Some(refusal::NEEDS_GESTURE);
    assert_eq!(refusal_code(&mut view).as_deref(), not_theirs);
    view.answer(page_request(3, given), &None);
    let nothing_said = wire::Event::Response {
        id: 3,
        result: Ok(wire::encode(&None::<methods::LinkedPage>)),
        done: true,
    };
    assert_eq!(
        awaited(&mut view),
        Some(nothing_said),
        "a page of this computer's own is not read"
    );
    view.answer(page_request(4, given), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), not_theirs);
}

fn clipboard_read(view: &mut View, id: u64) -> Option<String> {
    view.answer(
        wire::Request {
            id,
            kind: "clipboard.read".into(),
            payload: Vec::new(),
        },
        &None,
    );
    refusal_code(view)
}

/// `link.visit` needs the view's activation and takes it: a view on a
/// clock, or one handed a route by an OS `duck://` link, opens nothing;
/// one press opens one link.
#[test]
fn link_open_needs_an_activation_and_takes_it() {
    let network = own_network();
    let mut view = view();
    view.answer(link_request(1, "https://example.com/a"), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    // a route the OS handed the view (`Windows::open_seat`) activates nothing
    view.subscribers.add(Topic::Route, 2);
    crate::runtime::route_to(&network, "request-test", view.instance, "tx/1".into());
    view.sync_route();
    view.answer(link_request(3, "duck://request-test/tx/1"), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    assert!(view.intents.is_empty(), "a link opened with no activation");
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(link_request(4, "https://example.com/a"), &None);
    assert_eq!(refusal_code(&mut view), None);
    view.answer(link_request(5, "https://example.com/b"), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("needs_gesture"),
        "a second link on the same press"
    );
    assert_eq!(view.intents.len(), 1);
}

#[test]
fn back_and_done_need_a_press_and_a_place_named_needs_none() {
    let navigate = |step: methods::Navigation, pressed: bool| {
        let mut view = view();
        if pressed {
            view.activation = Some(crate::runtime::view::Press::now());
        }
        view.answer(
            wire::Request {
                id: 1,
                kind: "host.navigate".into(),
                payload: wire::encode(&step),
            },
            &None,
        );
        (refusal_code(&mut view), std::mem::take(&mut view.intents))
    };
    for step in [
        methods::Navigation::Visit(b"room/7".to_vec()),
        methods::Navigation::Replace(Vec::new()),
    ] {
        let named = (None, vec![Intent::Navigate(step.clone())]);
        assert_eq!(navigate(step, false), named);
    }
    for step in [methods::Navigation::Back, methods::Navigation::Done] {
        let (refused, intents) = navigate(step.clone(), false);
        assert_eq!(refused.as_deref(), Some(refusal::NEEDS_GESTURE));
        assert!(intents.is_empty());
        let accepted = (None, vec![Intent::Navigate(step.clone())]);
        assert_eq!(navigate(step, true), accepted);
    }
}

#[test]
fn a_place_returned_to_is_handed_to_the_return_subscriber_and_a_route_to_the_route_s() {
    const PROGRAM: &str = "history-return-test";
    let network = own_network();
    let mut view = view();
    view.program = PROGRAM;
    view.subscribers.add(Topic::Route, 1);
    view.subscribers.add(Topic::Return, 2);
    let handed = |view: &mut View| match view.pending.pop() {
        Some(wire::Event::Response {
            id,
            result: Ok(item),
            done: false,
        }) => Some((id, item)),
        _ => None,
    };
    let place = b"room/7".to_vec();
    crate::runtime::return_to(
        &network,
        PROGRAM,
        view.instance,
        place.clone(),
        Default::default(),
    );
    view.sync_route();
    assert_eq!(handed(&mut view), Some((2, wire::encode(&place))));
    view.sync_route();
    assert_eq!(handed(&mut view), None, "a place is handed once");
    crate::runtime::route_to(&network, PROGRAM, view.instance, "tx/1".into());
    view.sync_route();
    let route = wire::encode(&"tx/1".to_owned());
    assert_eq!(handed(&mut view), Some((1, route)));
}

#[test]
fn host_show_brings_up_the_readers_account_on_a_press() {
    let show = |id, payload: Vec<u8>| wire::Request {
        id,
        kind: "host.show".into(),
        payload,
    };
    let account = wire::encode(&methods::Place::Account);
    let reader = |account| Some(super::super::props(false, "", "", Some(account), ""));
    let mut view = view();
    view.answer(show(1, account.clone()), &reader(Some(5)));
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    view.activation = Some(crate::runtime::view::Press::now());
    // past the places this wire knows (the account, the two settings pages)
    view.answer(show(3, vec![u8::MAX]), &reader(Some(5)));
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("malformed_request")
    );
    assert!(view.intents.is_empty(), "nothing shown yet");
    view.answer(show(4, account.clone()), &reader(Some(5)));
    assert_eq!(refusal_code(&mut view), None);
    assert_eq!(view.intents, [Intent::Show(methods::Place::Account)]);
    view.answer(show(5, account), &reader(Some(5)));
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("needs_gesture"),
        "a second place on the same press"
    );
}

#[test]
fn host_show_brings_up_the_way_to_an_account_for_a_reader_who_has_none() {
    let reader = Some(super::super::props(false, "", "", Some(None), ""));
    let mut view = view();
    view.activation = Some(crate::runtime::view::Press::now());
    let show = wire::Request {
        id: 1,
        kind: "host.show".into(),
        payload: wire::encode(&methods::Place::Account),
    };
    view.answer(show, &reader);
    assert_eq!(refusal_code(&mut view), None);
    assert_eq!(view.intents, [Intent::Show(methods::Place::Account)]);
}

#[test]
fn host_show_brings_up_add_a_device_only_for_a_reader_with_an_account() {
    let show = |id| wire::Request {
        id,
        kind: "host.show".into(),
        payload: wire::encode(&methods::Place::AddDevice),
    };
    let reader = |account| Some(super::super::props(false, "", "", Some(account), ""));
    let mut view = view();
    view.answer(show(1), &reader(Some(5)));
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(show(2), &reader(None));
    assert_eq!(refusal_code(&mut view).as_deref(), Some("unknown_request"));
    view.answer(show(3), &reader(Some(5)));
    assert_eq!(refusal_code(&mut view), None);
    assert_eq!(view.intents, [Intent::Show(methods::Place::AddDevice)]);
}

/// `host.show` brings up a refused camera's or microphone's system
/// settings only where this host has that page (macOS's, with av), and
/// only at a press or key, taken by the ask; where it has none the place
/// is an unknown request.
#[test]
fn a_settings_place_is_shown_at_a_press_where_the_host_has_it() {
    let show = |place: &methods::Place, pressed: bool| {
        let mut view = view();
        if pressed {
            view.activation = Some(crate::runtime::view::Press::now());
        }
        view.answer(
            wire::Request {
                id: 1,
                kind: "host.show".into(),
                payload: wire::encode(place),
            },
            &None,
        );
        (refusal_code(&mut view), std::mem::take(&mut view.intents))
    };
    for place in [
        methods::Place::CameraSettings,
        methods::Place::MicrophoneSettings,
    ] {
        if crate::render::av::settings_page(&place).is_none() {
            let unknown = (Some(refusal::UNKNOWN_REQUEST.into()), Vec::new());
            assert_eq!(show(&place, true), unknown, "{place:?}");
            continue;
        }
        let (refused, intents) = show(&place, false);
        assert_eq!(
            refused.as_deref(),
            Some(refusal::NEEDS_GESTURE),
            "{place:?}"
        );
        assert!(intents.is_empty());
        let shown = (None, vec![Intent::Show(place.clone())]);
        assert_eq!(show(&place, true), shown, "{place:?}");
    }
}

/// `microphone.chime` makes a sound: only at the person's press or key, so
/// a view on a clock never chimes. (A press is taken as `link.visit` takes
/// it, above; here it would sound the test machine's speaker.)
#[cfg(feature = "av")]
#[test]
fn the_chime_needs_a_press() {
    let mut view = view();
    view.answer(
        wire::Request {
            id: 1,
            kind: "microphone.chime".into(),
            payload: wire::encode(&None::<String>),
        },
        &None,
    );
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
}

#[cfg(feature = "av")]
#[test]
fn a_sound_needs_a_press() {
    let mut view = view();
    let sound = methods::SaveFile {
        name: "quack.wav".into(),
        blobs: vec![[1; 32]],
    };
    view.answer(
        wire::Request {
            id: 1,
            kind: "sound.play".into(),
            payload: wire::encode(&sound),
        },
        &None,
    );
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
}

/// The device lists are taken on a blocking thread (each camera's node
/// opened to ask what it is), never on the window's: the request is a
/// task of the view's, answered when the listing is done.
#[cfg(feature = "av")]
#[test]
fn the_device_lists_are_answered_off_the_window_thread() {
    for (id, kind) in [(1, "camera.devices"), (2, "microphone.devices")] {
        let mut view = view();
        view.answer(
            wire::Request {
                id,
                kind: kind.into(),
                payload: Vec::new(),
            },
            &None,
        );
        assert!(view.pending.is_empty(), "{kind} answered on this thread");
        assert!(view.tasks.iter().any(|(task, _)| *task == id), "{kind}");
    }
}

fn float_request(id: u64, float: methods::Float) -> wire::Request {
    wire::Request {
        id,
        kind: "host.float".into(),
        payload: wire::encode(&float),
    }
}

/// The huddle's float: 320 by 200, never under 240 by 150, kept on top.
const FLOAT: methods::Float = methods::Float {
    width: 320,
    height: 200,
    min_width: 240,
    min_height: 150,
    on_top: true,
};

/// The answer `view` was last handed, as a `T`; it panics on a refusal.
fn answered<T: serde::de::DeserializeOwned>(view: &mut View) -> T {
    match view.pending.pop() {
        Some(wire::Event::Response {
            result: Ok(bytes), ..
        }) => wire::decode(&bytes).unwrap(),
        other => panic!("no answer: {other:?}"),
    }
}

/// `host.float` raises a window above every other app's: only at the
/// person's press or key, taken by the ask, so a view on a clock never
/// floats and one press floats once. Its reply says what this platform
/// can do: kept on top where it keeps windows above, not on Wayland.
#[test]
fn a_float_needs_a_press_and_says_what_the_platform_can() {
    let mut view = view();
    view.keeps_above = true;
    view.answer(float_request(1, FLOAT), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    assert!(view.intents.is_empty(), "floated with no press");
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(float_request(2, FLOAT), &None);
    let placement: methods::Placement = answered(&mut view);
    assert_eq!(
        placement,
        methods::Placement {
            floating: true,
            on_top: true
        }
    );
    assert_eq!(view.intents, [Intent::Float(FLOAT)]);
    view.answer(float_request(3, FLOAT), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("needs_gesture"),
        "a second float on the same press"
    );
    // the pin off is a float too, and asks nothing of the platform
    view.activation = Some(crate::runtime::view::Press::now());
    let off = methods::Float {
        on_top: false,
        ..FLOAT
    };
    view.answer(float_request(4, off), &None);
    assert!(!answered::<methods::Placement>(&mut view).on_top);
    // Wayland: the window floats, nothing keeps it on top
    view.keeps_above = false;
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(float_request(5, FLOAT), &None);
    assert_eq!(
        answered::<methods::Placement>(&mut view),
        methods::Placement {
            floating: true,
            on_top: false
        }
    );
}

/// A float names a size a window can have: each side at least its
/// minimum, the minimum at least 1. Anything else is refused before it
/// spends the press (a size past the display is the shell's to fit).
#[test]
fn a_float_of_no_size_is_refused() {
    let mut view = view();
    for float in [
        methods::Float {
            min_width: 0,
            ..FLOAT
        },
        methods::Float {
            min_height: 201,
            ..FLOAT
        },
        methods::Float {
            width: 239,
            ..FLOAT
        },
    ] {
        view.activation = Some(crate::runtime::view::Press::now());
        view.answer(float_request(1, float), &None);
        assert_eq!(
            refusal_code(&mut view).as_deref(),
            Some("malformed_request"),
            "{float:?}"
        );
        assert!(view.activation.is_some(), "the press is kept: {float:?}");
    }
    assert!(view.intents.is_empty());
}

/// `host.unfloat` only takes a window away: no press needed.
#[test]
fn an_unfloat_needs_no_press() {
    let mut view = view();
    view.answer(
        wire::Request {
            id: 1,
            kind: "host.unfloat".into(),
            payload: Vec::new(),
        },
        &None,
    );
    assert_eq!(refusal_code(&mut view), None);
    assert_eq!(view.intents, [Intent::Unfloat]);
}

/// A host that floats no pane (a phone's) knows none of the float
/// methods, a press or not: each is an unknown request, and nothing moves.
#[test]
fn a_host_that_floats_nothing_knows_no_float_method() {
    let mut view = view();
    view.floats = false;
    for (id, kind, payload) in [
        (1, "host.float", wire::encode(&FLOAT)),
        (2, "host.unfloat", Vec::new()),
        (3, "host.placement", Vec::new()),
    ] {
        view.activation = Some(crate::runtime::view::Press::now());
        view.answer(
            wire::Request {
                id,
                kind: kind.into(),
                payload,
            },
            &None,
        );
        assert_eq!(
            refusal_code(&mut view).as_deref(),
            Some(refusal::UNKNOWN_REQUEST),
            "{kind}"
        );
    }
    assert!(view.intents.is_empty());
    assert!(view.subscribers.of(Topic::Placement).is_empty());
}

/// `host.placement` tells where the pane is at subscribe, then once per
/// change the seat places, on the redraw after it; the same placement
/// again tells nothing, and a cancelled subscription hears no more.
#[test]
fn the_placement_is_told_at_subscribe_and_on_each_change() {
    let mut view = view();
    let floating = methods::Placement {
        floating: true,
        on_top: true,
    };
    view.answer(
        wire::Request {
            id: 7,
            kind: "host.placement".into(),
            payload: Vec::new(),
        },
        &None,
    );
    assert_eq!(
        answered::<methods::Placement>(&mut view),
        methods::Placement::default()
    );
    let told = |view: &mut View| {
        view.sync_placement();
        let items: Vec<methods::Placement> = std::mem::take(&mut view.pending)
            .into_iter()
            .map(|event| match event {
                wire::Event::Response {
                    id: 7,
                    result: Ok(bytes),
                    done: false,
                } => wire::decode(&bytes).unwrap(),
                other => panic!("not a placement item: {other:?}"),
            })
            .collect();
        items
    };
    view.set_placement(floating);
    assert_eq!(told(&mut view), [floating]);
    view.set_placement(floating);
    assert_eq!(told(&mut view), [], "the same placement again");
    view.subscribers.cancel(7);
    view.set_placement(methods::Placement::default());
    assert_eq!(told(&mut view), [], "no subscription");
}

#[test]
fn a_link_opens_where_its_view_says_and_beside_what_is_read_with_the_secondary_key_held() {
    let room = "duck://chat/room/7";
    let secondary = crate::runtime::Holding {
        secondary: true,
        shift: false,
        at: None,
    };
    let mut view = view();
    for (id, held, place) in [
        (1, Default::default(), methods::LinkPlace::Here),
        (2, secondary, methods::LinkPlace::Here),
        (
            3,
            crate::runtime::Holding {
                shift: true,
                ..secondary
            },
            methods::LinkPlace::Here,
        ),
        (4, Default::default(), methods::LinkPlace::Beside),
        (6, secondary, methods::LinkPlace::Beside),
        (7, secondary, methods::LinkPlace::Window),
        (8, secondary, methods::LinkPlace::Card),
        (9, Default::default(), methods::LinkPlace::Card),
    ] {
        view.activation = Some(crate::runtime::view::Press::now());
        view.held = held;
        view.answer(visit_request(id, room, place), &None);
        assert_eq!(refusal_code(&mut view), None, "{id}");
    }
    assert_eq!(
        view.intents,
        [
            Intent::OpenLink(room.into()),
            Intent::OpenAside(room.into()),
            Intent::OpenPane(room.into()),
            Intent::OpenPane(room.into()),
            Intent::OpenAside(room.into()),
            Intent::OpenAside(room.into()),
            Intent::OpenAside(room.into()),
            Intent::OpenCard(room.into()),
        ]
    );
    view.answer(visit_request(5, room, methods::LinkPlace::Card), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
}

#[test]
fn the_sidebar_opens_a_page_of_its_network_with_no_press_only_while_the_app_greets_a_new_account() {
    let room = "duck://greeting-0a1b2c3d/chat/room/7";
    let mut view = view();
    view.program = "greeting-sidebar";
    let chain = "greeting#0a1b2c3d".to_owned();
    view.connection.chain = chain.clone();
    let (program, instance) = (view.program, view.instance);
    let needs_a_press = Some(refusal::NEEDS_GESTURE);
    let mut asks = |id, link: &str, place| {
        view.answer(visit_request(id, link, place), &None);
        (refusal_code(&mut view), std::mem::take(&mut view.intents))
    };
    slot::publish_greeting(&chain, true);
    let (refused, _) = asks(1, room, methods::LinkPlace::Here);
    assert_eq!(refused.as_deref(), needs_a_press, "it is no sidebar");
    slot::seat(&chain, program, instance, slot::Seated::Sidebar(1));
    for (id, page) in [(2, room), (3, "duck://chat/room/7")] {
        let opened = asks(id, page, methods::LinkPlace::Here);
        assert_eq!(opened, (None, vec![Intent::OpenLink(page.into())]));
    }
    let elsewhere = "duck://harbor-0a1b2c3d/chat/room/7";
    for (id, link, place) in [
        (4, room, methods::LinkPlace::Beside),
        (5, room, methods::LinkPlace::Window),
        (6, "https://example.com/a", methods::LinkPlace::Here),
        (7, elsewhere, methods::LinkPlace::Here),
        #[cfg(feature = "reach")]
        (8, "duck://harbor-0a1b2c3d", methods::LinkPlace::Here),
        #[cfg(feature = "reach")]
        (9, "duck://#AB", methods::LinkPlace::Here),
    ] {
        let (refused, opened) = asks(id, link, place);
        assert_eq!(refused.as_deref(), needs_a_press, "{link} {place:?}");
        assert!(opened.is_empty(), "{link} {place:?}");
    }
    slot::publish_greeting(&chain, false);
    let (refused, _) = asks(10, room, methods::LinkPlace::Here);
    assert_eq!(refused.as_deref(), needs_a_press, "they were greeted");
    slot::unseat(program, instance);
}

#[test]
fn a_pressed_link_opens_aside_under_the_secondary_key_and_is_left_to_preview_otherwise() {
    let room = "duck://chat/room/7";
    let press = |id| wire::Request {
        id,
        kind: "link.press".into(),
        payload: wire::encode(&room.to_owned()),
    };
    let mut view = view();
    view.activation = Some(crate::runtime::view::Press::now());
    view.held = crate::runtime::Holding {
        at: Some((12., 34.)),
        ..Default::default()
    };
    view.answer(press(1), &None);
    let previewed: methods::Pressed = answered(&mut view);
    assert_eq!(
        previewed,
        methods::Pressed::Preview {
            at: Some((12., 34.))
        }
    );
    assert!(view.intents.is_empty(), "a plain press opens nothing");
    view.activation = Some(crate::runtime::view::Press::now());
    view.held = crate::runtime::Holding {
        secondary: true,
        ..Default::default()
    };
    view.answer(press(2), &None);
    let opened: methods::Pressed = answered(&mut view);
    assert_eq!(opened, methods::Pressed::Opened);
    assert_eq!(view.intents, [Intent::OpenAside(room.into())]);
    view.answer(press(3), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
}

#[test]
fn a_visit_asks_for_a_window_on_a_press_and_is_refused_without_one() {
    let window = |id, link: &str| visit_request(id, link, methods::LinkPlace::Window);
    let room = "duck://chat/room/7";
    let mut view = view();
    view.answer(window(1, room), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    assert!(view.intents.is_empty(), "a window opened with no press");
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(window(2, room), &None);
    assert_eq!(refusal_code(&mut view), None);
    assert_eq!(view.intents, [Intent::OpenWindow(room.into())]);
    view.answer(window(3, room), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE),
        "a second window on the same press"
    );
    for link in ["http://example.com", "javascript:alert(1)", "duck://", ""] {
        view.activation = Some(crate::runtime::view::Press::now());
        view.answer(window(4, link), &None);
        assert_eq!(
            refusal_code(&mut view).as_deref(),
            Some(refusal::MALFORMED_REQUEST),
            "{link}"
        );
    }
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(window(5, "https://example.com/a"), &None);
    assert_eq!(refusal_code(&mut view), None);
    assert_eq!(
        view.intents,
        [
            Intent::OpenWindow(room.into()),
            Intent::OpenWindow("https://example.com/a".into())
        ]
    );
}

/// Every link opened on its own activation goes through.
#[test]
fn link_open_admits_every_link_on_its_own_activation() {
    let mut view = view();
    for id in 1..=8 {
        view.activation = Some(crate::runtime::view::Press::now());
        view.answer(link_request(id, "https://example.com/"), &None);
        assert_eq!(refusal_code(&mut view), None, "link {id}");
    }
    assert_eq!(view.intents.len(), 8);
}

/// One activation admits one gated call, whichever asks first; a stale
/// one (older than `ACTIVATION_EXPIRY`: a press the view sat on) none.
#[test]
fn one_activation_admits_one_gated_call_and_a_stale_one_none() {
    let write = |id: u64| wire::Request {
        id,
        kind: "clipboard.write".into(),
        payload: wire::encode(&"copied".to_owned()),
    };
    let mut view = view();
    assert_eq!(
        clipboard_read(&mut view, 1).as_deref(),
        Some("needs_gesture")
    );
    view.answer(write(2), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    view.activation = Some(crate::runtime::view::Press::now());
    assert_eq!(
        clipboard_read(&mut view, 3).as_deref(),
        Some("needs_gesture"),
        "a press is not a paste"
    );
    view.answer(write(4), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("needs_gesture"),
        "the refused read took the activation"
    );
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(write(5), &None);
    assert_eq!(refusal_code(&mut view), None, "the write is admitted");
    view.answer(link_request(6, "https://example.com/"), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    let expired = crate::runtime::view::ACTIVATION_EXPIRY + Duration::from_secs(1);
    view.activation = Some(crate::runtime::view::Press::at(Instant::now() - expired));
    assert_eq!(
        clipboard_read(&mut view, 7).as_deref(),
        Some("needs_gesture"),
        "a stale activation admitted a read"
    );
    assert!(view.activation.is_none(), "a stale activation is gone");
}

/// `file.save_bytes` opens the system's save dialog only on a press or key,
/// and with no node: nothing of it is the network's.
#[test]
fn bytes_are_saved_on_a_press_and_with_no_node() {
    let save = |id| wire::Request {
        id,
        kind: "file.save_bytes".into(),
        payload: wire::encode(&methods::SaveBytes {
            name: "receipt.pdf".into(),
            bytes: b"paid".to_vec(),
        }),
    };
    let mut view = view();
    view.answer(save(1), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(save(2), &None);
    assert_eq!(refusal_code(&mut view), None, "it waits for the dialog");
    view.answer(save(3), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("needs_gesture"),
        "the first save took the press"
    );
}

/// `file.pick` opens the system's picker only on a press or key, and
/// takes the activation: a view on a clock picks nothing.
#[test]
fn file_pick_needs_an_activation_and_takes_it() {
    let pick = |id| wire::Request {
        id,
        kind: "file.pick".into(),
        payload: wire::encode(&methods::Pick { multiple: true }),
    };
    let mut view = view();
    view.answer(pick(1), &None);
    assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(pick(2), &None);
    assert_eq!(
        refusal_code(&mut view),
        None,
        "the pick waits for the picker"
    );
    view.answer(pick(3), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("needs_gesture"),
        "the first pick took the activation"
    );
    view.answer(
        wire::Request {
            id: 4,
            kind: "file.pick".into(),
            payload: vec![9],
        },
        &None,
    );
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("malformed_request")
    );
    // a file is put only by a handle of the latest pick
    view.answer(
        wire::Request {
            id: 5,
            kind: "op.put".into(),
            payload: wire::encode(&methods::PutBlobs {
                blobs: vec![methods::NewBlob {
                    kind: "chunk".into(),
                    body: methods::BlobBody::Picked {
                        file: 1,
                        offset: 0,
                        len: 1,
                    },
                }],
            }),
        },
        &None,
    );
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some("malformed_request")
    );
}

#[test]
fn file_read_answers_a_range_of_a_held_file_off_the_window_thread() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.jpg");
    std::fs::write(&path, b"portrait").unwrap();
    let mut view = view();
    let file = view.picker.pick(vec![path])[0].file;
    let read = |id, file, offset, len| wire::Request {
        id,
        kind: "file.read".into(),
        payload: wire::encode(&methods::ReadFile { file, offset, len }),
    };
    let refused = [(1, file + 1, 0, 1), (2, file, 4, 5), (3, file, u64::MAX, 2)];
    for (id, file, offset, len) in refused {
        view.answer(read(id, file, offset, len), &None);
        let code = refusal_code(&mut view);
        assert_eq!(code.as_deref(), Some("malformed_request"), "{id}");
    }
    let mut changed = view.replies.changes();
    view.answer(read(4, file, 2, 4), &None);
    assert!(view.pending.is_empty(), "answered on the window thread");
    let mut answered = Vec::new();
    while answered.is_empty() {
        handle().block_on(changed.changed()).unwrap();
        view.replies.drain_into(&mut answered);
    }
    let [
        wire::Event::Response {
            id: 4,
            result: Ok(bytes),
            done: true,
        },
    ] = &answered[..]
    else {
        panic!("{answered:?}");
    };
    assert_eq!(wire::decode::<Vec<u8>>(bytes).unwrap(), b"rtra");
}

#[test]
fn host_session_is_program_independent_and_tracks_updates() {
    let mut view = view();
    let props = Some(super::super::props(
        true,
        "test-network",
        "abcd",
        None,
        "http://127.0.0.1:19001",
    ));
    view.answer(
        wire::Request {
            id: 22,
            kind: "host.session".into(),
            payload: Vec::new(),
        },
        &props,
    );
    assert_eq!(view.subscribers.of(Topic::Session), [22]);
    let Some(wire::Event::Response {
        result: Ok(bytes),
        done: false,
        ..
    }) = view.pending.pop()
    else {
        panic!("props must stay live")
    };
    let decoded: methods::Session = wire::decode(&bytes).unwrap();
    assert_eq!(decoded.endpoint, "http://127.0.0.1:19001");
    assert_eq!((decoded.signer.as_str(), decoded.account), ("abcd", None));
    let holds_none = super::super::props(
        true,
        "test-network",
        "abcd",
        Some(None),
        "http://127.0.0.1:19001",
    );
    view.sync_props(&Some(holds_none));
    let told = |event: &wire::Event| matches!(event, wire::Event::Response { id: 22, .. });
    assert!(
        !view.pending.iter().any(told),
        "told of a session no field of moved"
    );
    // the key's account resolves: the same subscription hears it
    let changed = Some(super::super::props(
        true,
        "test-network",
        "abcd",
        Some(Some(7)),
        "http://127.0.0.1:19001",
    ));
    view.sync_props(&changed);
    let Some(wire::Event::Response {
        id: 22,
        result: Ok(bytes),
        done: false,
    }) = view.pending.pop()
    else {
        panic!("a changed session is pushed")
    };
    let decoded: methods::Session = wire::decode(&bytes).unwrap();
    assert_eq!(decoded.account, Some(7));
}

/// The host's facts reach the view as events, each once until it moves:
/// the reader's UTC offset (a DST change moves it), the body the view is
/// laid out in, and whether the device's pointer is a finger. The latest
/// of each wins the tick.
#[test]
fn the_hosts_facts_cross_once_and_again_when_they_move() {
    let mut view = view();
    view.pending.clear();
    let minutes = super::offset_minutes();
    assert!((-14 * 60..=14 * 60).contains(&minutes));
    view.sync_offset(minutes);
    view.sync_viewport(766., 501., 16.);
    view.sync_pointer(false);
    let told = vec![
        wire::Event::Offset { minutes },
        wire::Event::Viewport {
            width: 766.,
            height: 501.,
            rem: 16.,
        },
        wire::Event::Pointer { touch: false },
    ];
    assert_eq!(view.pending, told);
    view.sync_offset(minutes);
    view.sync_viewport(766., 501., 16.);
    view.sync_pointer(false);
    assert_eq!(view.pending, told, "the same facts are not sent twice");
    view.sync_offset(minutes + 60);
    view.sync_viewport(800., 501., 16.);
    view.sync_pointer(true);
    assert_eq!(
        view.pending,
        [
            wire::Event::Offset {
                minutes: minutes + 60
            },
            wire::Event::Viewport {
                width: 800.,
                height: 501.,
                rem: 16.,
            },
            wire::Event::Pointer { touch: true },
        ],
        "a moved fact replaces the one waiting"
    );
}

#[test]
fn the_readers_languages_cross_once_and_again_when_they_move() {
    let mut view = view();
    view.pending.clear();
    let tags = vec!["ko-KR".to_owned(), "en".to_owned()];
    view.sync_locale(tags.clone());
    view.sync_locale(tags.clone());
    assert_eq!(view.pending, [wire::Event::Locale { tags }]);
    view.sync_locale(vec!["en".to_owned()]);
    assert_eq!(
        view.pending,
        [wire::Event::Locale {
            tags: vec!["en".to_owned()]
        }]
    );
}

#[test]
fn a_view_hears_the_keys_of_what_it_says_once_and_again_as_the_person_changes_them() {
    use crate::shortcuts::Chosen;
    use view_wire::shortcuts::{Act, Declared, Keyed, Which};
    let mut view = view();
    view.listing.shortcuts = vec![Declared::of_act(Act::Bold)];
    view.pending.clear();
    view.keys_sent = None;
    let command = crate::contract::os().facts().mac_modifiers;
    let told = |keys: &[&str], mac: bool| wire::Event::Keys {
        command,
        shortcuts: vec![Keyed {
            which: Which::Act(Act::Bold),
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
        }],
        mac,
    };
    let as_it_comes = match command {
        true => "cmd-b",
        false => "ctrl-b",
    };
    view.sync_keys();
    view.sync_keys();
    assert_eq!(view.pending, [told(&[as_it_comes], false)]);
    let chosen = Chosen {
        keys: [("bold".to_owned(), vec!["f9".to_owned()])].into(),
        mac: true,
    };
    view.sync_shortcuts(&chosen);
    view.sync_keys();
    assert_eq!(view.pending, [told(&["f9"], true)]);
    view.pending.clear();
    view.sync_shortcuts(&chosen);
    view.sync_keys();
    assert_eq!(view.pending, []);
}

/// The kinds this host routes, read from its own `("<cap>", "<op>")` match
/// arms under `src/runtime`, are exactly `methods::ALL`:
/// `a_method_is_reached_only_through_its_declared_capability` is the one
/// direction (every method answered), this the other — nothing is served that is not a method.
#[test]
fn the_routed_kinds_are_exactly_the_methods() {
    let mut served = std::collections::BTreeSet::new();
    let mut stack = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/runtime")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && !path.to_string_lossy().contains("test")
            {
                for line in std::fs::read_to_string(&path).unwrap().lines() {
                    served.extend(routed_kind(line));
                }
            }
        }
    }
    let all: std::collections::BTreeSet<String> =
        methods::ALL.iter().map(|kind| (*kind).to_owned()).collect();
    let unserved: Vec<_> = all.difference(&served).collect();
    let unknown: Vec<_> = served
        .difference(&all)
        .filter(|kind| !methods::former::ALL.contains(&kind.as_str()))
        .collect();
    assert!(
        unserved.is_empty() && unknown.is_empty(),
        "methods not routed: {unserved:?}; routed kinds that are not methods: {unknown:?}"
    );
}

/// `(Capability::Host, "badge")` on a line → `host.badge`.
fn routed_kind(line: &str) -> Option<String> {
    let (_, rest) = line.split_once("(Capability::")?;
    let (variant, rest) = rest.split_once(", \"")?;
    let (operation, _) = rest.split_once("\")")?;
    let capability = Capability::ALL
        .into_iter()
        .find(|c| format!("{c:?}") == variant)?;
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    word(operation).then(|| format!("{}.{operation}", capability.as_str()))
}

/// A view's node methods reach any program, whatever its manifest says:
/// `op.submit`, `program.query` and `program.changes` naming a program no
/// manifest lists pass on to the node (here none, so `not_connected`),
/// and one that names no program is malformed.
#[test]
fn a_node_method_reaches_any_program() {
    let _serial = roles_serial();
    let call = |target: &str| {
        wire::encode(&methods::Call {
            target: target.into(),
            body: Vec::new(),
        })
    };
    let named = |program: &str| wire::encode(&program.to_owned());
    for (kind, to_any, to_none) in [
        ("op.submit", call("anything"), call("")),
        ("program.query", call("anything"), call("")),
        ("program.changes", named("anything"), named("")),
    ] {
        let mut view = view();
        let request = |id, payload| wire::Request {
            id,
            kind: kind.into(),
            payload,
        };
        view.answer(request(1, to_any), &None);
        assert_eq!(
            refusal_code(&mut view).as_deref(),
            Some(refusal::NOT_CONNECTED),
            "{kind} to a program no manifest names reaches the node"
        );
        view.answer(request(2, to_none), &None);
        assert_eq!(
            refusal_code(&mut view).as_deref(),
            Some(refusal::MALFORMED_REQUEST),
            "{kind} naming no program"
        );
    }
}

pub(in crate::runtime) const NEVER: std::time::Duration = std::time::Duration::from_secs(10);

#[track_caller]
pub(in crate::runtime) fn waited<T>(event: impl std::future::Future<Output = T>) -> T {
    handle()
        .block_on(async { tokio::time::timeout(NEVER, event).await })
        .expect("what the test waits for comes")
}

pub(in crate::runtime) fn awaited(view: &mut View) -> Option<wire::Event> {
    let mut changes = view.replies.changes();
    loop {
        let mut events = Vec::new();
        view.replies.drain_into(&mut events);
        if let Some(event) = events.pop() {
            return Some(event);
        }
        handle().block_on(changes.changed()).ok()?;
    }
}

pub(in crate::runtime) fn asked() -> (u64, super::super::consent::Card) {
    let (ask, words) = super::super::consent::queued_front();
    (ask, words.said(Tongue::ENGLISH).clone())
}

/// The program an op goes to, as the exact values of its card name it.
fn sent_to(card: &super::super::consent::Card) -> &str {
    let row = card.exact.iter().find(|fact| fact.label == "Sent to");
    &row.expect("the card says where the op goes").value
}

/// The code of the view's next answer, and the request it answers.
pub(in crate::runtime) fn outcome(view: &mut View) -> (u64, Option<String>) {
    match awaited(view) {
        Some(wire::Event::Response { id, result, .. }) => {
            (id, result.err().map(|error| error.code))
        }
        other => panic!("{other:?}"),
    }
}

/// `network` reached through a node that tells when it is asked for its heads, which an op that goes
/// on to be signed asks first, with `seat` holding the device key.
fn seated_view(
    network: &std::sync::Arc<crate::runtime::Network>,
    seat: &crate::backend::NetworkSeat,
) -> (View, std::sync::mpsc::Receiver<()>, FakeNode) {
    let (told, heads) = std::sync::mpsc::channel();
    let node = fake_node(vec![(noded_client::wire::route::HEADS, Mode::Told(told))]);
    let mut view = view();
    view.connection = {
        let mut connection = network.connection.lock().unwrap();
        connection.seat = Some(seat.clone());
        connection.client = Some(node.node.client.clone());
        connection.network = node.node.network.clone();
        connection.chain = "test-network#1".into();
        connection.clone()
    };
    (view, heads, node)
}

fn device_key() -> std::sync::Arc<commonware_cryptography::ed25519::PrivateKey> {
    use commonware_codec::DecodeExt as _;
    let key = commonware_cryptography::ed25519::PrivateKey::decode(commonware_codec::Copying(
        [7u8; 32].as_slice(),
    ));
    std::sync::Arc::new(key.unwrap())
}

pub(in crate::runtime) fn press(view: &mut View) {
    view.activation = Some(crate::runtime::view::Press::now());
}

fn submitted(view: &mut View, id: u64, target: &str) {
    sent(view, id, target, vec![1, 2, 3]);
}

fn sent(view: &mut View, id: u64, target: &str, body: Vec<u8>) {
    let payload = wire::encode(&methods::Call {
        target: target.into(),
        body,
    });
    let request = wire::Request {
        id,
        kind: "op.submit".into(),
        payload,
    };
    view.answer(request, &None);
}

/// An `op.submit` its own program says takes something away waits for the person, whoever asks:
/// nothing is signed or sent until they approve, Cancel refuses it `consent_refused`, a second ask
/// while one waits or one with nowhere to ask is refused `not_asked`, and with no press or no key it is
/// refused before anyone is asked.
#[test]
fn an_op_its_program_marks_waits_for_the_person_and_cancel_refuses_it() {
    use super::super::consent;
    use super::describe::tests::{HI, list_marking, warns};
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    list_marking(&network, "marks-hi", 0xa3, false, Some(HI), Some(&warns()));
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    let (mut view, heads, _node) = seated_view(&network, &seat);
    view.listing.name = ducktape_locale::Phrase::as_is("Chat");
    view.program = "acl-programs";
    submitted(&mut view, 1, "marks-hi");
    assert_eq!(outcome(&mut view), (1, Some(refusal::NEEDS_GESTURE.into())));
    press(&mut view);
    submitted(&mut view, 2, "marks-hi");
    assert_eq!(
        outcome(&mut view),
        (2, Some(refusal::SESSION_LOCKED.into()))
    );
    assert!(consent::front().is_none());
    handle().block_on(seat.seat_key(device_key()));
    press(&mut view);
    submitted(&mut view, 3, "marks-hi");
    let (first, words) = asked();
    assert_eq!(words.head, "The note is deleted");
    assert_eq!(words.source.as_deref(), Some("In the words of marks-hi"));
    assert!(words.danger);
    press(&mut view);
    submitted(&mut view, 4, "marks-hi");
    assert_eq!(outcome(&mut view), (4, Some(refusal::NOT_ASKED.into())));
    assert!(!consent::answer(first, false), "nothing waits behind it");
    assert_eq!(
        outcome(&mut view),
        (3, Some(refusal::CONSENT_REFUSED.into()))
    );
    assert!(heads.try_recv().is_err(), "the node was never asked");
    submitted(&mut view, 5, "marks-hi");
    assert_eq!(outcome(&mut view), (5, Some(refusal::NEEDS_GESTURE.into())));
    assert!(consent::front().is_none(), "nothing asked");
    press(&mut view);
    submitted(&mut view, 50, "marks-hi");
    asked();
    consent::let_go();
    assert_eq!(outcome(&mut view), (50, Some(refusal::NOT_ASKED.into())));
    press(&mut view);
    submitted(&mut view, 6, "marks-hi");
    let (second, _) = asked();
    assert_ne!(first, second);
    assert!(!consent::answer(second, true));
    heads.recv().unwrap();
    press(&mut view);
    submitted(&mut view, 7, "marks-hi");
    asked();
    drop(view);
    let gone = (0..200).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        consent::front().is_none()
    });
    assert!(gone, "the ask is withdrawn with its view");
}

/// An identity that ships no warning module says nothing of what a revoke takes away, so the person is asked, its own
/// view's ops too. A view's own device entry still asks nothing, with no press.
#[test]
fn an_identity_that_marks_nothing_never_loses_the_question() {
    use super::super::consent;
    use super::describe::tests::{HI, list_marking};
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    list_marking(&network, "acl-identity", 0xa7, false, Some(HI), None);
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    let (mut view, heads, _node) = seated_view(&network, &seat);
    view.program = "acl-identity";
    let revoke = abi::encode(&identity_contract::Op::Revoke { account: 12 });
    sent(&mut view, 1, "acl-identity", revoke.clone());
    assert_eq!(outcome(&mut view), (1, Some(refusal::NEEDS_GESTURE.into())));
    press(&mut view);
    sent(&mut view, 2, "acl-identity", revoke);
    let (ask, words) = asked();
    assert_eq!(words.head, "The app could not read what this takes away");
    assert!(words.danger);
    assert!(!consent::answer(ask, false));
    assert_eq!(
        outcome(&mut view),
        (2, Some(refusal::CONSENT_REFUSED.into()))
    );
    assert!(heads.try_recv().is_err(), "nothing was signed");
    view.activation = None;
    let own = identity_contract::Op::RetireDeviceEntry {
        program: "acl-identity".into(),
    };
    sent(&mut view, 3, "acl-identity", abi::encode(&own));
    heads.recv().unwrap();
    assert!(consent::front().is_none());
}

/// `key.keep` is how a program's notifier keeps this device among its account's others: signed with no press and no
/// card, for the program the notifier is of, under the name it has or had. Whatever else it hands over is not signed.
#[test]
fn a_notifier_has_only_what_keeps_its_programs_devices_together_signed() {
    use super::super::consent;
    use super::describe::tests::{HI, list_marking};
    let _serial = roles_serial();
    let notifier = || {
        let network = crate::runtime::Network::new();
        let roles = acl_roles(&network);
        list_marking(&network, "acl-identity", 0xa8, false, Some(HI), None);
        network
            .roster
            .renamed(vec![("sealed-before".into(), "sealed-now".into())]);
        let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
        handle().block_on(seat.seat_key(device_key()));
        let (mut view, heads, node) = seated_view(&network, &seat);
        view.program = "sealed-now";
        view.instance = crate::runtime::notifier::INSTANCE;
        view.entries = crate::contract::Entries::Notifier;
        (view, heads, (node, roles))
    };
    let shares = |program: &str| identity_contract::Op::ShareSecret {
        program: program.into(),
        name: [9; 32],
        generation: 1,
        epoch: 2,
        sealed: vec![10],
    };
    let keep = |view: &mut View, id, op: Vec<u8>| {
        let request = wire::Request {
            id,
            kind: methods::KeepDevice::KIND.into(),
            payload: methods::KeepDevice::encode_request(&op),
        };
        view.answer(request, &None);
    };
    let others = [
        abi::encode(&identity_contract::Op::Revoke { account: 12 }),
        abi::encode(&identity_contract::Op::RetireDeviceEntry {
            program: "sealed-now".into(),
        }),
        abi::encode(&shares("chat")),
        vec![0xff; 3],
    ];
    let (mut view, heads, _network) = notifier();
    for (id, op) in (1..).zip(others) {
        keep(&mut view, id, op);
        let refused = refusal_code(&mut view);
        assert_eq!(refused.as_deref(), Some(abi::reason::UNAUTHORIZED), "{id}");
    }
    assert!(heads.try_recv().is_err(), "nothing was signed");
    // a network's writes all go by the heads its first one asked for, so each is the first on a network of its own
    for name in ["sealed-now", "sealed-before"] {
        let (mut view, heads, _network) = notifier();
        keep(&mut view, 11, abi::encode(&shares(name)));
        heads.recv().unwrap();
        assert!(consent::front().is_none(), "{name}");
    }
}

/// What was left of a press as its upload began is left for the op after it, once and for an op alone. An upload
/// still on its way keeps no press that ran out.
#[test]
fn an_op_after_a_long_upload_is_asked_on_the_press_that_sent_both() {
    use super::super::consent;
    use super::describe::tests::{HI, list_marking, list_program, warns};
    use crate::runtime::view::Press;
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    list_program(&network, "acl-valset", 0xa1, false, Some(HI));
    list_marking(&network, "marks-hi", 0xa3, false, Some(HI), Some(&warns()));
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    let (mut view, heads, _node) = seated_view(&network, &seat);
    let seconds = Duration::from_secs;
    let long_upload = || Press::that_uploaded(seconds(8), Some(seconds(8)));
    // an office's op is refused as it is sent, any other once its program was asked
    let refused = |view: &mut View| refusal_code(view).or_else(|| outcome(view).1);
    let unpressed = Some(refusal::NEEDS_GESTURE.to_owned());
    for (id, target) in [(1, "marks-hi"), (2, "acl-valset")] {
        let press = long_upload();
        view.activation = Some(press.clone());
        submitted(&mut view, id, target);
        let (ask, _) = asked();
        assert!(!consent::answer(ask, false));
        let cancelled = (id, Some(refusal::CONSENT_REFUSED.to_owned()));
        assert_eq!(outcome(&mut view), cancelled);
        view.activation = Some(press);
        submitted(&mut view, id + 10, target);
        assert_eq!(refused(&mut view), unpressed, "a press asks once");
    }
    let run_out = [
        (3, Press::that_uploaded(seconds(8), None)),
        (4, Press::that_uploaded(seconds(14), Some(seconds(8)))),
    ];
    for (id, press) in run_out {
        view.activation = Some(press);
        submitted(&mut view, id, "acl-valset");
        assert_eq!(refused(&mut view), unpressed, "{id}");
    }
    view.activation = Some(long_upload());
    assert_eq!(clipboard_read(&mut view, 5), unpressed);
    assert!(heads.try_recv().is_err(), "nothing was signed");
}

#[test]
fn a_press_has_one_upload_until_it_is_answered() {
    use crate::runtime::view::Press;
    let press = Press::now();
    let mut view = view();
    view.activation = Some(press.clone());
    let put = methods::PutBlobs {
        blobs: vec![methods::NewBlob {
            kind: "note".into(),
            body: methods::BlobBody::Bytes(b"hi".to_vec()),
        }],
    };
    let request = wire::Request {
        id: 1,
        kind: "op.put".into(),
        payload: wire::encode(&put),
    };
    assert!(!press.has_uploaded());
    view.answer(request, &None);
    assert!(refusal_code(&mut view).is_some(), "no node takes it");
    assert!(press.has_uploaded());
    assert!(press.uploads().is_none(), "a second upload holds it too");
}

fn goes_on_to_be_signed(view: &mut View, heads: std::sync::mpsc::Receiver<()>) {
    let mut changes = view.replies.changes();
    view.replies.drain_into(&mut view.pending);
    assert!(view.pending.is_empty(), "{:?}", view.pending);
    let asked = handle().spawn_blocking(move || heads.recv());
    waited(async {
        tokio::select! {
            biased;
            asked = asked => asked.unwrap().unwrap(),
            _ = changes.changed() => {
                view.replies.drain_into(&mut view.pending);
                panic!("{:?}", view.pending);
            }
        }
    });
}

#[test]
fn only_what_hands_keys_out_has_its_own_ops_signed_with_nobody_looking() {
    use super::super::consent;
    use super::describe::tests::{HI, NOTHING, list_marking};
    let _serial = roles_serial();
    let signs = |role: &str| {
        let network = crate::runtime::Network::new();
        let roles = acl_roles(&network);
        list_marking(&network, "hands-keys", 0xa9, false, Some(HI), Some(NOTHING));
        network.roster.seat(role, "hands-keys");
        let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
        handle().block_on(seat.seat_key(device_key()));
        let (mut view, heads, node) = seated_view(&network, &seat);
        view.program = "hands-keys";
        view.instance = crate::runtime::notifier::INSTANCE;
        view.entries = crate::contract::Entries::Notifier;
        let request = wire::Request {
            id: 1,
            kind: methods::SignForProgram::KIND.into(),
            payload: methods::SignForProgram::encode_request(&vec![1, 2, 3]),
        };
        view.answer(request, &None);
        (view, heads, (node, roles))
    };
    for role in ["mls", "encryption"] {
        let (mut view, heads, _network) = signs(role);
        goes_on_to_be_signed(&mut view, heads);
        assert!(consent::front().is_none(), "{role}");
    }
    let (mut view, heads, _network) = signs("sealed-notes");
    let refused = refusal_code(&mut view);
    assert_eq!(refused.as_deref(), Some(abi::reason::UNAUTHORIZED));
    assert!(heads.try_recv().is_err(), "nothing was signed");
}

/// The kernel takes an op to a name a program had before to the program that has it now, so the card is that program's,
/// and what is signed names it.
#[test]
fn an_op_to_a_programs_old_name_asks_what_that_program_asks() {
    use super::super::consent;
    use super::describe::tests::{HI, list_marking, list_program, warns};
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    list_program(&network, "acl-valset", 0xa1, false, Some(HI));
    list_marking(&network, "marks-gone", 0xa6, false, None, Some(&warns()));
    network.roster.renamed(vec![
        ("marks-before".into(), "marks-gone".into()),
        ("valset-before".into(), "acl-valset".into()),
    ]);
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    let (mut view, heads, _node) = seated_view(&network, &seat);
    let step = |target: &str| methods::BulkStep {
        target: target.into(),
        body: vec![1, 2, 3],
        fills: vec![],
    };
    for (id, target, head) in [
        (1, "marks-before", "The note is deleted"),
        (2, "valset-before", "hi"),
    ] {
        press(&mut view);
        submitted(&mut view, id, target);
        let (alone, words) = asked();
        assert_eq!(words.head, head);
        assert!(!consent::answer(alone, false));
        assert_eq!(
            outcome(&mut view),
            (id, Some(refusal::CONSENT_REFUSED.into()))
        );
    }
    press(&mut view);
    let request = wire::Request {
        id: 3,
        kind: "op.bulk".into(),
        payload: wire::encode(&vec![step("marks-before")]),
    };
    view.answer(request, &None);
    let (together, words) = asked();
    assert_eq!(words.head, "The note is deleted");
    assert_eq!(sent_to(&words), "marks-gone");
    assert!(!consent::answer(together, false));
    assert_eq!(
        outcome(&mut view),
        (3, Some(refusal::CONSENT_REFUSED.into()))
    );
    let request = wire::Request {
        id: 4,
        kind: "op.allow".into(),
        payload: wire::encode(&"valset-before"),
    };
    view.answer(request, &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::MALFORMED_REQUEST),
        "the vote is asked for one by one, whatever it is called"
    );
    assert!(heads.try_recv().is_err(), "nothing was signed");
    network.roster.renamed(Vec::new());
}

/// A network may run a program's code under a name of its own. What the program's screen asks by the id that code
/// was written as goes to it, and the card shows its own words.
#[test]
fn what_a_screen_asks_by_the_id_its_program_was_written_as_goes_to_that_program() {
    use super::super::consent;
    use super::describe::tests::{list_marking, warns};
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    list_marking(&network, "request-test", 0xa7, false, None, Some(&warns()));
    network
        .roster
        .written_for_test("request-test", "acme/notes");
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    let (mut view, heads, _node) = seated_view(&network, &seat);

    let asks = |target: &str| {
        wire::encode(&methods::Call {
            target: target.into(),
            body: vec![1, 2, 3],
        })
    };
    for (id, named) in [
        ("acme/notes", "request-test"),
        ("request-test", "request-test"),
        ("acme/other", "acme/other"),
    ] {
        let call = node::enveloped(&mut view, 9, &asks(id)).unwrap();
        assert_eq!(
            (call.target.as_str(), &call.body[..]),
            (named, &[1, 2, 3][..])
        );
        let inside = methods::Call {
            target: id.into(),
            body: vec![1, 2, 3],
        };
        assert_eq!(node::enclosed(&mut view, 9, inside), Some(call));
    }

    press(&mut view);
    submitted(&mut view, 1, "acme/notes");
    let (alone, words) = asked();
    assert_eq!(words.head, "The note is deleted");
    assert!(!consent::answer(alone, false));
    assert_eq!(
        outcome(&mut view),
        (1, Some(refusal::CONSENT_REFUSED.into()))
    );

    press(&mut view);
    let step = methods::BulkStep {
        target: "acme/notes".into(),
        body: vec![1, 2, 3],
        fills: vec![],
    };
    let request = wire::Request {
        id: 2,
        kind: "op.bulk".into(),
        payload: wire::encode(&vec![step]),
    };
    view.answer(request, &None);
    let (together, words) = asked();
    assert_eq!(words.head, "The note is deleted");
    assert_eq!(sent_to(&words), "request-test");
    assert!(!consent::answer(together, false));
    assert_eq!(
        outcome(&mut view),
        (2, Some(refusal::CONSENT_REFUSED.into()))
    );
    assert!(heads.try_recv().is_err(), "nothing was signed");
}

/// The app reads no id inside an op or a link, so a view is told which programs run under another, as its own
/// program sees it, and again as that moves.
#[test]
fn a_view_is_told_the_ids_its_network_runs_programs_under() {
    use super::super::names::Names;
    let mut view = view();
    let on = |written_as: Option<&str>| {
        let listed = [
            ("request-test", written_as),
            ("acme/chat", Some("acme/chat")),
        ];
        let listed = listed.map(|(program, id)| (program.to_owned(), id.map(str::to_owned)));
        let session = super::super::props(true, "test-network", "", None, "");
        Some(session.with_names(std::sync::Arc::new(Names::new(Vec::new(), listed.into()))))
    };
    let told = |view: &mut View| {
        let Some(wire::Event::Response { result, .. }) = view.pending.pop() else {
            panic!("the view is told nothing")
        };
        let session: methods::Session = wire::decode(&result.unwrap()).unwrap();
        session.runs_as("acme/notes").to_owned()
    };
    let request = wire::Request {
        id: 22,
        kind: "host.session".into(),
        payload: Vec::new(),
    };
    view.answer(request, &on(None));
    assert_eq!(told(&mut view), "acme/notes");
    view.sync_props(&on(Some("acme/notes")));
    assert_eq!(told(&mut view), "request-test");
}

/// One press puts up one card: of two marked ops sent on it one asks and the other is refused, and
/// an op that takes nothing away is signed with no card and leaves the press for the next.
#[test]
fn one_press_opens_one_card_and_a_harmless_op_leaves_it() {
    use super::super::consent;
    use super::describe::tests::{HI, NOTHING, list_marking};
    let network = own_network();
    let _serial = roles_serial();
    list_marking(&network, "marks-hi", 0xa3, false, None, Some(HI));
    list_marking(&network, "marks-nothing", 0xa4, false, None, Some(NOTHING));
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    let (mut view, heads, _node) = seated_view(&network, &seat);
    press(&mut view);
    submitted(&mut view, 1, "marks-nothing");
    heads.recv().unwrap();
    assert!(view.activation.as_ref().is_some_and(|press| press.fresh()));
    submitted(&mut view, 2, "marks-hi");
    let (front, _) = asked();
    submitted(&mut view, 3, "marks-hi");
    assert_eq!(outcome(&mut view), (3, Some(refusal::NEEDS_GESTURE.into())));
    assert!(!consent::answer(front, false));
    assert_eq!(
        outcome(&mut view),
        (2, Some(refusal::CONSENT_REFUSED.into()))
    );
}

/// The view's next `count` answers, by the request each is to.
fn answers(view: &mut View, count: usize) -> std::collections::BTreeMap<u64, Answer> {
    let mut changes = view.replies.changes();
    let mut answers = std::collections::BTreeMap::new();
    loop {
        let mut events = Vec::new();
        view.replies.drain_into(&mut events);
        for event in events {
            match event {
                wire::Event::Response { id, result, .. } => answers.insert(id, result),
                other => panic!("{other:?}"),
            };
        }
        if answers.len() >= count {
            return answers;
        }
        waited(changes.changed()).unwrap();
    }
}

fn asks_if_out(view: &mut View, id: u64, write: u64) {
    let request = wire::Request {
        id,
        kind: methods::OpOut::KIND.into(),
        payload: methods::OpOut::encode_request(&write),
    };
    view.answer(request, &None);
}

/// A view hears that a write is out as the person approves its card, or at once where nobody is asked, and that one
/// they declined never was.
#[test]
fn a_write_is_out_once_nothing_is_left_to_ask_the_person() {
    use super::super::consent;
    use super::describe::tests::{HI, NOTHING, list_marking};
    type Way = fn(&mut View, u64);
    let network = own_network();
    let _serial = roles_serial();
    list_marking(&network, "marks-hi", 0xa3, false, None, Some(HI));
    list_marking(&network, "marks-nothing", 0xa4, false, None, Some(NOTHING));
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    let (mut view, _heads, _node) = seated_view(&network, &seat);
    let is_out = |answers: &std::collections::BTreeMap<u64, Answer>, id: u64| {
        methods::OpOut::decode_reply(answers[&id].as_ref().unwrap()).unwrap()
    };
    submitted(&mut view, 1, "marks-nothing");
    asks_if_out(&mut view, 2, 1);
    assert!(is_out(&answers(&mut view, 1), 2), "nobody is asked");
    let alone = |view: &mut View, id: u64| submitted(view, id, "marks-hi");
    let together = |view: &mut View, id: u64| {
        let step = methods::BulkStep {
            target: "marks-hi".into(),
            body: vec![1, 2, 3],
            fills: vec![],
        };
        let request = wire::Request {
            id,
            kind: "op.bulk".into(),
            payload: wire::encode(&vec![step]),
        };
        view.answer(request, &None);
    };
    let ways: [(u64, Way); 2] = [(10, alone), (20, together)];
    for (declined, send) in ways {
        press(&mut view);
        send(&mut view, declined);
        asks_if_out(&mut view, declined + 1, declined);
        let (ask, _) = asked();
        assert!(!consent::answer(ask, false));
        let said = answers(&mut view, 2);
        let refused = said[&declined].as_ref().unwrap_err();
        assert_eq!(refused.code, refusal::CONSENT_REFUSED);
        assert!(!is_out(&said, declined + 1), "the person never agreed");
        let approved = declined + 5;
        press(&mut view);
        send(&mut view, approved);
        asks_if_out(&mut view, approved + 1, approved);
        let (ask, _) = asked();
        let connection = view.connection.clone();
        reconnected(&mut view, &connection);
        assert!(!consent::answer(ask, true));
        assert!(is_out(&answers(&mut view, 1), approved + 1));
    }
    asks_if_out(&mut view, 30, 29);
    assert!(!answered::<bool>(&mut view), "the view sent no such write");
}

/// A bulk with a marked step asks once for all of them, and one whose marked step an earlier step
/// fills in is refused: its card could not show what it takes away.
#[test]
fn a_bulk_with_a_marked_step_asks_in_its_programs_words() {
    use super::super::consent;
    use super::describe::tests::{list_marking, warns};
    let network = own_network();
    let _serial = roles_serial();
    list_marking(&network, "marks-hi", 0xa3, false, None, Some(&warns()));
    list_marking(&network, "marks-none", 0xa5, false, None, None);
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    let (mut view, _heads, _node) = seated_view(&network, &seat);
    let bulk = |view: &mut View, id: u64, fills: Vec<methods::BulkFill>| {
        let step = |target: &str, fills| methods::BulkStep {
            target: target.into(),
            body: vec![0; 8],
            fills,
        };
        press(view);
        let request = wire::Request {
            id,
            kind: "op.bulk".into(),
            payload: wire::encode(&vec![step("marks-none", vec![]), step("marks-hi", fills)]),
        };
        view.answer(request, &None);
    };
    bulk(&mut view, 1, vec![]);
    let (front, words) = asked();
    assert_eq!(words.head, "The note is deleted");
    assert!(words.danger);
    assert!(!consent::answer(front, false));
    assert_eq!(
        outcome(&mut view),
        (1, Some(refusal::CONSENT_REFUSED.into()))
    );
    let fill = methods::BulkFill {
        step: 0,
        len: 8,
        at: 0,
    };
    bulk(&mut view, 2, vec![fill]);
    assert_eq!(
        outcome(&mut view),
        (2, Some(refusal::MALFORMED_REQUEST.into()))
    );
    assert!(consent::front().is_none());
}

/// A view whose program is in no office asks the person before its op
/// to an office, whatever its manifest calls it, and the card goes
/// up only once the target has described the op: in the validators'
/// program's own words, or as the op's size where the programs role's code
/// carries no describe module. Cancel refuses it and the node is never
/// asked; Approve, and only then, hands it to the network's outbox, which
/// asks this node, the view's own connection, for its heads.
#[test]
fn a_views_op_to_a_role_waits_for_the_targets_own_words() {
    let network = own_network();
    use super::super::consent;
    use super::describe::tests::{HI, list_program};
    use commonware_codec::DecodeExt as _;
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    list_program(&network, "acl-valset", 0xa1, false, Some(HI));
    // listed, its code carrying no describe module
    list_program(&network, "acl-programs", 0xa2, false, None);
    let key = commonware_cryptography::ed25519::PrivateKey::decode(commonware_codec::Copying(
        [7u8; 32].as_slice(),
    ))
    .unwrap();
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(std::sync::Arc::new(key)));
    let mut view = view();
    // a view that names itself as an office's does: the card asks all the same,
    // and names the program by its id
    view.listing.name = ducktape_locale::Phrase::as_is("acl-valset");
    let (told, heads) = std::sync::mpsc::channel();
    let node = fake_node(vec![(noded_client::wire::route::HEADS, Mode::Told(told))]);
    view.connection = {
        let mut connection = network.connection.lock().unwrap();
        connection.seat = Some(seat.clone());
        connection.client = Some(node.node.client.clone());
        connection.network = node.node.network.clone();
        connection.chain = "test-network#1".into();
        connection.clone()
    };
    let submit = |view: &mut View, id: u64, target: &str| {
        view.activation = Some(crate::runtime::view::Press::now());
        view.answer(
            wire::Request {
                id,
                kind: "op.submit".into(),
                payload: wire::encode(&methods::Call {
                    target: target.into(),
                    body: vec![1, 2, 3],
                }),
            },
            &None,
        );
        assert_eq!(refusal_code(view), None, "the request waits");
    };
    for (id, target, head, shown) in [
        (1, "acl-valset", "hi", "acl-valset"),
        (
            2,
            "acl-programs",
            "request-test asks to act in acl-programs as you",
            "3 bytes the app cannot read",
        ),
    ] {
        submit(&mut view, id, target);
        let (ask, words) = asked();
        assert_eq!(words.head, head);
        assert_eq!(words.facts[0].value, shown);
        assert!(!consent::answer(ask, false));
        match awaited(&mut view) {
            Some(wire::Event::Response {
                id: answered,
                result: Err(refusal),
                ..
            }) => assert_eq!(
                (answered, refusal.code.as_str()),
                (id, refusal::CONSENT_REFUSED)
            ),
            other => panic!("{other:?}"),
        }
        assert!(heads.try_recv().is_err(), "the node is never asked");
    }
    // Approve: the op goes on to be signed, its frame's anchor read first
    submit(&mut view, 3, "acl-valset");
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    heads.recv().unwrap();
    crate::backend::test_seats().lock_signer();
}

#[test]
fn what_a_view_shows_goes_to_its_pane() {
    let mut view = view();
    view.answer(
        wire::Request {
            id: 1,
            kind: "host.showing".into(),
            payload: wire::encode(&"general".to_owned()),
        },
        &None,
    );
    assert_eq!(refusal_code(&mut view), None);
    assert_eq!(view.intents, [Intent::Showing("general".into())]);
}

fn asks_haptic<M>(view: &mut View, id: u64, haptic: methods::Haptic)
where
    M: methods::Method<Request = methods::Haptic>,
{
    view.answer(
        wire::Request {
            id,
            kind: M::KIND.into(),
            payload: M::encode_request(&haptic),
        },
        &None,
    );
}

#[test]
fn a_haptic_is_played_for_a_view_the_reader_sees_and_for_no_other() {
    let mut view = view();
    asks_haptic::<methods::HostHaptic>(&mut view, 1, methods::Haptic::Done);
    assert_eq!(refusal_code(&mut view), None);
    assert!(view.intents.is_empty(), "nobody sees this view");
    view.set_visible(true);
    asks_haptic::<methods::HostHaptic>(&mut view, 2, methods::Haptic::Done);
    assert_eq!(view.intents, [Intent::Haptic(methods::Haptic::Done)]);
}

#[test]
fn a_press_that_opens_a_link_is_felt_on_the_view_it_leaves() {
    let mut view = view();
    view.set_visible(true);
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(link_request(1, "https://example.com/a"), &None);
    asks_haptic::<methods::HostHaptic>(&mut view, 2, methods::Haptic::Touch);
    let intents = view.intents.as_slice();
    assert!(
        matches!(intents, [_, Intent::Haptic(methods::Haptic::Touch)]),
        "{intents:?}"
    );
}

#[test]
fn whether_a_haptic_is_felt_is_told_at_subscribe_and_as_its_own_answer_turns() {
    use crate::haptics::{Haptics, Heard};
    let first = Haptics::default();
    let (switches, heard) = tokio::sync::watch::channel(first);
    let mut view = view();
    view.haptics = Heard::of(heard);
    asks_haptic::<methods::HostFelt>(&mut view, 4, methods::Haptic::Tap);
    assert!(answered::<bool>(&mut view));
    asks_haptic::<methods::HostFelt>(&mut view, 5, methods::Haptic::Murmur);
    assert!(!answered::<bool>(&mut view), "off until turned on");
    let told = |view: &mut View| -> Vec<(u64, bool)> {
        view.sync_felt();
        std::mem::take(&mut view.pending)
            .into_iter()
            .map(|event| match event {
                wire::Event::Response {
                    id,
                    result: Ok(bytes),
                    done: false,
                } => (id, methods::HostFelt::decode_reply(&bytes).unwrap()),
                other => panic!("not whether a haptic is felt: {other:?}"),
            })
            .collect()
    };
    assert!(told(&mut view).is_empty());
    let murmurs = Haptics {
        murmur: true,
        ..first
    };
    switches.send_replace(murmurs);
    assert_eq!(told(&mut view), [(5, true)], "the tap's answer stands");
    assert!(told(&mut view).is_empty(), "told once");
    switches.send_replace(Haptics {
        on: false,
        ..murmurs
    });
    assert_eq!(told(&mut view), [(4, false), (5, false)]);
}

#[test]
fn debug_mode_is_told_at_subscribe_and_on_each_change() {
    let mut view = view();
    let (debug, heard) = tokio::sync::watch::channel(false);
    view.debug_mode = heard;
    view.answer(
        wire::Request {
            id: 9,
            kind: "host.debug".into(),
            payload: Vec::new(),
        },
        &None,
    );
    assert!(!answered::<bool>(&mut view));
    let told = |view: &mut View| -> Vec<bool> {
        view.sync_debug();
        std::mem::take(&mut view.pending)
            .into_iter()
            .map(|event| match event {
                wire::Event::Response {
                    id: 9,
                    result: Ok(bytes),
                    done: false,
                } => wire::decode(&bytes).unwrap(),
                other => panic!("not a debug item: {other:?}"),
            })
            .collect()
    };
    assert_eq!(told(&mut view), Vec::<bool>::new());
    debug.send_replace(true);
    assert_eq!(told(&mut view), [true]);
    assert_eq!(told(&mut view), Vec::<bool>::new(), "told once");
    debug.send_replace(false);
    view.subscribers.cancel(9);
    assert_eq!(told(&mut view), Vec::<bool>::new(), "cancelled");
}

#[test]
fn a_record_hold_keeps_the_counters_on_while_the_view_holds_it() {
    let _off = crate::perf::off_for_test();
    let mut view = view();
    view.answer(
        wire::Request {
            id: 4,
            kind: methods::PerfRecord::KIND.into(),
            payload: Vec::new(),
        },
        &None,
    );
    assert!(answered::<bool>(&mut view));
    assert!(crate::perf::on());
    view.record_holds.retain(|(hold, _)| *hold != 4);
    assert!(!crate::perf::on());
    view.answer(
        wire::Request {
            id: 5,
            kind: methods::PerfRecord::KIND.into(),
            payload: Vec::new(),
        },
        &None,
    );
    assert!(crate::perf::on());
    drop(view);
    assert!(!crate::perf::on(), "a view's holds go with it");
}

#[test]
fn perf_answers_only_the_callers_stages_even_with_another_seats_cursor() {
    use crate::runtime::{Network, seat};

    let _on = crate::perf::on_for_test();
    let key = |instance| crate::perf::Key::View {
        program: "perf-view",
        instance,
    };
    crate::perf::gauge(key(1), "memory", 1 << 20);
    crate::perf::record(key(1), "fuel.tick", 500);
    crate::perf::record(key(1), "frame_bytes", 64);
    crate::perf::record(key(1), "host_call.chain.status", 40_000);
    crate::perf::count(key(1), "chain.status", 1);
    crate::perf::count(key(2), "renders", 3);
    crate::perf::count(key(3), "renders", 1);
    let networks = [Network::new(), Network::new()];
    let _one = seat::mounted(&networks[0], "perf-view", 1);
    let _two = seat::mounted(&networks[1], "perf-view", 2);
    let unrelated = Network::new();
    let _before = seat::mounted(&unrelated, "before-perf", 1);
    let _after = seat::mounted(&unrelated, "perf-view", 4);
    let before = crate::perf::Key::View {
        program: "before-perf",
        instance: 1,
    };
    crate::perf::count(before, "renders", 1);
    crate::perf::count(key(4), "renders", 1);
    let mut view = view();
    view.program = "perf-view";
    view.placed_in(1);
    let expected = |instance| methods::Seat {
        program: "perf-view".into(),
        instance,
    };
    let first = perf_page(&mut view, None, u32::MAX);
    assert_eq!(first.app_memory, None);
    assert!(first.recording);
    assert_eq!(first.views.len(), 1);
    let shown = &first.views[0];
    assert_eq!(shown.seat, expected(1));
    assert_eq!(shown.memory, Some(1 << 20));
    assert_eq!(shown.fuel.sum, 500);
    assert_eq!(shown.frame_bytes.n, 1);
    assert_eq!(shown.host_calls.len(), 1);
    assert_eq!(shown.host_calls[0].kind, "chain.status");
    assert_eq!(shown.host_calls[0].micros.max, 40_000);
    assert_eq!(first.next, None);
    let earlier = perf_page(&mut view, Some(expected(0)), 0);
    assert_eq!(earlier.views, first.views);
    for cursor in [1, 2] {
        let later = perf_page(&mut view, Some(expected(cursor)), 8);
        assert!(later.views.is_empty());
        assert_eq!(later.next, None);
    }
    seat::let_go(&networks[1], "perf-view", 2);
    let after_close = perf_page(&mut view, None, 8);
    assert_eq!(after_close.views, first.views);
    assert_eq!(after_close.next, None);
    for shared in [
        0,
        crate::runtime::notifier::INSTANCE,
        crate::runtime::answers::INSTANCE,
    ] {
        crate::perf::count(key(shared), "renders", 1);
        view.placed_in(shared);
        assert!(perf_page(&mut view, None, 1).views.is_empty());
    }
}

fn perf_page(view: &mut View, after: Option<methods::Seat>, limit: u32) -> methods::PerfPage {
    view.answer(
        wire::Request {
            id: 6,
            kind: methods::PerfViews::KIND.into(),
            payload: wire::encode(&methods::PerfAsk { after, limit }),
        },
        &None,
    );
    answered(view)
}

#[test]
fn key_sign_signs_the_views_own_statement_under_view_sign_only_at_a_press_with_a_key_seated() {
    use commonware_codec::DecodeExt as _;
    let signing = methods::Signing {
        purpose: "seal-device/v1".into(),
        message: vec![1, 2, 3],
    };
    let request = |id| wire::Request {
        id,
        kind: methods::KeySign::KIND.into(),
        payload: wire::encode(&signing),
    };
    let mut view = view();
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    view.connection.network = "test-network".into();
    view.connection.seat = Some(seat.clone());
    view.answer(request(1), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(request(2), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::SESSION_LOCKED)
    );
    let seed = [9u8; 32];
    let key = commonware_cryptography::ed25519::PrivateKey::decode(commonware_codec::Copying(
        seed.as_slice(),
    ))
    .unwrap();
    handle().block_on(seat.seat_key(std::sync::Arc::new(key)));
    view.answer(request(3), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(request(4), &None);
    let proof = match awaited(&mut view) {
        Some(wire::Event::Response {
            id: 4,
            result: Ok(bytes),
            ..
        }) => methods::KeySign::decode_reply(&bytes).unwrap(),
        other => panic!("{other:?}"),
    };
    let statement = ::program::view_sign::statement("request-test", "seal-device/v1", &[1, 2, 3]);
    let key = commonware_cryptography::ed25519::PrivateKey::decode(commonware_codec::Copying(
        seed.as_slice(),
    ))
    .unwrap();
    let want = handle()
        .block_on(noded_client::Signer::sign(
            &key,
            ::program::view_sign::VIEW_SIGN.as_bytes(),
            &statement,
        ))
        .unwrap();
    assert_eq!(proof, want.to_vec());
}

#[test]
fn no_namespace_a_persons_key_signs_under_is_prefix_related_to_view_sign() {
    for namespace in [
        noded_client::wire::FRAME_NAMESPACE,
        noded_client::wire::QUERY_NAMESPACE,
        identity::CONSENT_NAMESPACE,
        live_wire::NAMESPACE,
        abi::carrier::valset::INVITE_NAMESPACE,
        ::program::lane_follow::LANE_FOLLOW.as_bytes(),
    ] {
        assert!(
            !::program::view_sign::prefix_related(namespace),
            "{}",
            String::from_utf8_lossy(namespace)
        );
    }
}

fn ask_subscription(view: &mut View, id: u64, kind: &str, props: &Option<Props>) {
    view.answer(
        wire::Request {
            id,
            kind: kind.into(),
            payload: Vec::new(),
        },
        props,
    );
}

fn subscription_items(view: &mut View) -> Vec<(u64, Vec<u8>)> {
    std::mem::take(&mut view.pending)
        .into_iter()
        .filter_map(|event| match event {
            wire::Event::Response {
                id,
                result: Ok(item),
                done: false,
            } => Some((id, item)),
            _ => None,
        })
        .collect()
}

fn cancel_subscription(view: &mut View, id: u64, props: &Option<Props>) {
    view.frame.cancels.push(id);
    view.finish_redraw(props);
    view.pending.clear();
}

fn two_subscribers_hear_each_move(
    mut view: View,
    kind: &str,
    at: Vec<u8>,
    mut move_to: impl FnMut(&mut View, bool) -> Vec<u8>,
) {
    view.pending.clear();
    ask_subscription(&mut view, 41, kind, &None);
    ask_subscription(&mut view, 42, kind, &None);
    assert_eq!(
        subscription_items(&mut view),
        [(41, at.clone()), (42, at)],
        "{kind}: each subscription starts from the state as it is"
    );
    let moved = move_to(&mut view, true);
    assert_eq!(
        subscription_items(&mut view),
        [(41, moved.clone()), (42, moved)],
        "{kind}: each subscription hears the move"
    );
    cancel_subscription(&mut view, 41, &None);
    let moved = move_to(&mut view, false);
    assert_eq!(
        subscription_items(&mut view),
        [(42, moved)],
        "{kind}: the cancel ended only its own"
    );
}

/// Two subscriptions of one view to the same host state each start from
/// it as it is and hear each move of it, and cancelling one keeps the other.
#[test]
fn every_subscriber_of_the_hosts_state_hears_each_move() {
    let shown = view();
    let at = wire::encode(&shown.visible);
    two_subscribers_hear_each_move(shown, "host.visible", at, |view, _| {
        let visible = !view.visible;
        view.set_visible(visible);
        view.sync_visibility();
        wire::encode(&visible)
    });
    let placement = |floating: bool| methods::Placement {
        floating,
        on_top: floating,
    };
    let at = wire::encode(&placement(false));
    two_subscribers_hear_each_move(view(), "host.placement", at, |view, floating| {
        view.set_placement(placement(floating));
        view.sync_placement();
        wire::encode(&placement(floating))
    });
    let calls = |called: bool| methods::OverAll::Here {
        calls: u32::from(called),
    };
    let at = wire::encode(&methods::OverAll::Nowhere);
    two_subscribers_hear_each_move(view(), "host.over_all", at, |view, called| {
        view.set_over_all(calls(called));
        view.sync_over_all();
        wire::encode(&calls(called))
    });
    let at = wire::encode(&false);
    two_subscribers_hear_each_move(view(), "host.before", at, |view, before| {
        view.set_before(before);
        view.sync_before();
        wire::encode(&before)
    });
    let (debug, heard) = tokio::sync::watch::channel(false);
    let mut debugging = view();
    debugging.debug_mode = heard;
    let at = wire::encode(&false);
    two_subscribers_hear_each_move(debugging, "host.debug", at, |view, on| {
        debug.send_replace(on);
        view.sync_debug();
        wire::encode(&on)
    });
    let framing = |hears: bool| methods::Framing {
        given: vec![u8::from(hears)],
        hears,
        layout: methods::FrameLayout::Fit,
    };
    let at = methods::FramingGiven::encode_reply(&methods::Framing::default());
    two_subscribers_hear_each_move(view(), "host.framing", at, |view, hears| {
        view.sync_framed(&framing(hears));
        methods::FramingGiven::encode_reply(&framing(hears))
    });
}

fn signers_heard(items: Vec<(u64, Vec<u8>)>) -> Vec<(u64, String)> {
    (items.into_iter())
        .filter_map(|(id, bytes)| {
            let session: methods::Session = wire::decode(&bytes).ok()?;
            Some((id, session.signer))
        })
        .collect()
}

/// Every `host.session` subscriber of one view hears each move of the
/// session, one that comes late starts from the session as it is, and a
/// cancel ends only its own.
#[test]
fn every_session_subscriber_hears_the_key_open() {
    let mut view = view();
    view.pending.clear();
    let locked = Some(super::super::props(true, "test-network", "", None, ""));
    let open = Some(super::super::props(true, "test-network", "abcd", None, ""));
    ask_subscription(&mut view, 31, "host.session", &locked);
    ask_subscription(&mut view, 32, "host.session", &locked);
    assert_eq!(
        signers_heard(subscription_items(&mut view)),
        [(31, String::new()), (32, String::new())]
    );
    view.sync_props(&open);
    assert_eq!(
        signers_heard(subscription_items(&mut view)),
        [(31, "abcd".to_owned()), (32, "abcd".to_owned())]
    );
    ask_subscription(&mut view, 33, "host.session", &open);
    assert_eq!(
        signers_heard(subscription_items(&mut view)),
        [(33, "abcd".to_owned())]
    );
    cancel_subscription(&mut view, 31, &open);
    view.sync_props(&locked);
    assert_eq!(
        signers_heard(subscription_items(&mut view)),
        [(32, String::new()), (33, String::new())]
    );
}

fn keys_heard(items: Vec<(u64, Vec<u8>)>) -> Vec<(u64, methods::KeyState)> {
    (items.into_iter())
        .filter_map(|(id, bytes)| Some((id, wire::decode(&bytes).ok()?)))
        .collect()
}

/// Every `host.key` subscriber of one view starts from the key as it is and
/// hears each move of it, and a cancel ends only its own.
#[test]
fn every_key_subscriber_hears_the_key_open() {
    use crate::backend::KeySeat;
    let mut view = view();
    view.pending.clear();
    view.set_key(Some(super::super::key_props(
        Some(&KeySeat::Opening),
        ducktape_locale::Tongue::ENGLISH,
    )));
    ask_subscription(&mut view, 41, "host.key", &None);
    ask_subscription(&mut view, 42, "host.key", &None);
    assert_eq!(
        keys_heard(subscription_items(&mut view)),
        [
            (41, methods::KeyState::Opening),
            (42, methods::KeyState::Opening)
        ]
    );
    view.set_key(Some(super::super::key_props(
        Some(&KeySeat::Open("abcd".into())),
        ducktape_locale::Tongue::ENGLISH,
    )));
    view.sync_key();
    let open = methods::KeyState::Open("abcd".into());
    assert_eq!(
        keys_heard(subscription_items(&mut view)),
        [(41, open.clone()), (42, open)]
    );
    cancel_subscription(&mut view, 41, &None);
    view.set_key(Some(super::super::key_props(
        Some(&KeySeat::Locked),
        ducktape_locale::Tongue::ENGLISH,
    )));
    view.sync_key();
    assert_eq!(
        keys_heard(subscription_items(&mut view)),
        [(42, methods::KeyState::Locked)]
    );
    view.set_key(Some(super::super::key_props(
        None,
        ducktape_locale::Tongue::ENGLISH,
    )));
    view.sync_key();
    assert_eq!(
        keys_heard(subscription_items(&mut view)),
        [(42, methods::KeyState::Absent)]
    );
}

/// One move of the key hands a view the `host.key` item before the
/// `host.session` item, so a view that reads both never sees the signer
/// open while the key still says it is not.
#[test]
fn the_key_item_comes_before_the_session_item_of_the_same_move() {
    use crate::backend::KeySeat;
    let mut view = view();
    view.pending.clear();
    let locked = Some(super::super::props(true, "test-network", "", None, ""));
    let open = Some(super::super::props(true, "test-network", "abcd", None, ""));
    view.set_key(Some(super::super::key_props(
        Some(&KeySeat::Opening),
        ducktape_locale::Tongue::ENGLISH,
    )));
    ask_subscription(&mut view, 61, "host.session", &locked);
    ask_subscription(&mut view, 62, "host.key", &locked);
    subscription_items(&mut view);
    view.set_key(Some(super::super::key_props(
        Some(&KeySeat::Open("abcd".into())),
        ducktape_locale::Tongue::ENGLISH,
    )));
    view.sync_session(&open);
    let order: Vec<u64> = (subscription_items(&mut view).into_iter())
        .map(|(id, _)| id)
        .collect();
    assert_eq!(order, [62, 61]);
}

/// An ask handed once (`host.items`, as a pending `host.route`) goes to the
/// first subscription alone, and to the next once that one is cancelled.
#[test]
fn a_value_handed_once_goes_to_the_first_subscriber_alone() {
    let mut view = view();
    view.pending.clear();
    ask_subscription(&mut view, 51, "host.items", &None);
    ask_subscription(&mut view, 52, "host.items", &None);
    let heard = |view: &mut View, route: &str| -> Vec<u64> {
        let asked = view.ask_item(route.into());
        assert!(matches!(asked, crate::runtime::ItemAsked::Asked(_)));
        (subscription_items(view).into_iter())
            .map(|(id, _)| id)
            .collect()
    };
    assert_eq!(heard(&mut view, "general/4"), [51]);
    cancel_subscription(&mut view, 51, &None);
    assert_eq!(heard(&mut view, "random/9"), [52]);
}

#[test]
fn a_network_mark_comes_from_the_role_on_the_calling_connection() {
    let network = own_network();
    let mut view = view();
    let send = |view: &mut View, picture: Option<[u8; 32]>| {
        assert!(answer(
            view,
            Capability::Host,
            "network_mark",
            1,
            &wire::encode(&picture),
            &None
        ));
        refusal_code(view)
    };
    view.listing.name = ducktape_locale::Phrase::as_is("network-art");
    network
        .roster
        .bind(Some(abi::Roles::from_iter([("profile", "network-art")])));
    assert_eq!(
        send(&mut view, None).as_deref(),
        Some(refusal::UNDECLARED_CAPABILITY)
    );
    assert!(view.intents.is_empty());
    view.program = "network-art";
    view.connection.rev = 91;
    for picture in [Some([1; 32]), None] {
        assert_eq!(send(&mut view, picture), None);
        assert_eq!(
            view.intents.pop(),
            Some(Intent::NetworkMark {
                connection: 91,
                picture
            })
        );
    }
    network.roster.bind(None);
    assert_eq!(
        send(&mut view, Some([2; 32])).as_deref(),
        Some(refusal::UNDECLARED_CAPABILITY)
    );
    assert!(view.intents.is_empty());
}

#[test]
fn a_networks_words_for_the_app_come_from_its_profile_role_alone() {
    let network = own_network();
    let mut view = view();
    view.listing.name = ducktape_locale::Phrase::as_is("network-art");
    let roles = abi::Roles::from_iter([("profile", "network-art")]);
    network.roster.bind(Some(roles));
    let words = methods::NetworkWords {
        languages: vec![("de".into(), Some("Deutsch".into()))],
        said: None,
    };
    let send = |view: &mut View, words: &methods::NetworkWords| {
        let payload = wire::encode(words);
        let family = Capability::Host;
        assert!(answer(view, family, "network_words", 1, &payload, &None));
        refusal_code(view)
    };
    let refused = send(&mut view, &words);
    assert_eq!(refused.as_deref(), Some(refusal::UNDECLARED_CAPABILITY));
    assert!(view.intents.is_empty());
    view.program = "network-art";
    view.connection.rev = 91;
    for words in [words, methods::NetworkWords::default()] {
        assert_eq!(send(&mut view, &words), None);
        let connection = 91;
        let intent = Intent::NetworkWords { connection, words };
        assert_eq!(view.intents.pop(), Some(intent));
    }
}

#[test]
fn a_minute_is_said_by_the_clock_of_twelve_hours() {
    let said = |seconds| {
        [Tongue::ENGLISH, Tongue::brought("ko")]
            .map(|t| crate::runtime::minute(seconds, t).to_string())
    };
    assert_eq!(said(1798125120), ["24 Dec, 3:12 PM", "12월 24일 오후 3:12"]);
    assert_eq!(
        said(1798070700),
        ["24 Dec, 12:05 AM", "12월 24일 오전 12:05"]
    );
    assert_eq!(
        said(1798113600),
        ["24 Dec, 12:00 PM", "12월 24일 오후 12:00"]
    );
}
