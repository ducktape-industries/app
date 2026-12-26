//! The door's transport and its client: open on 127.0.0.1 while Debug mode is on ([`follow`]),
//! its `{port, token}` file written 0600, one HTTP/1.1 request per connection checked against the
//! token and routed to [`serve`]; `ducktape-app ax …` ([`cli`]) reads the same file.
use super::*;
use crate::session::{Prefs, Slice};
use gpui_kit::Entity;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Connections = Box<dyn FnMut() -> std::io::Result<TcpStream> + Send>;

/// The only listener the door opens: 127.0.0.1, on `port`, with the port it got.
fn listen(port: u16) -> std::io::Result<(u16, Connections)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let port = listener.local_addr()?.port();
    let next = move || listener.accept().map(|(stream, _)| stream);
    Ok((port, Box::new(next)))
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct DoorFile {
    port: u16,
    token: String,
}

/// `ax-door.json` in the shell's runtime directory (`Dirs::runtime`:
/// `$XDG_RUNTIME_DIR/ducktape` on the desktop, else its cache directory;
/// never the state directory, which is `~/Library/Logs` on macOS, where
/// support bundles collect).
fn door_file() -> PathBuf {
    crate::backend::dirs().runtime.join("ax-door.json")
}

/// The door file as this app wrote it. Dropped (the door closing), the file
/// goes, unless another app has written its own door there since.
pub struct Written {
    path: PathBuf,
    text: String,
}

impl Drop for Written {
    fn drop(&mut self) {
        if std::fs::read_to_string(&self.path).is_ok_and(|text| text == self.text) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Writes the door's port and token. Readable by this user only because
/// `Dirs::runtime` is: the shell makes that directory and makes it private
/// (`contract::Dirs`); it is never created here, so a shell that forgot
/// gets this error and no door, not a token in a directory anyone reads.
fn write_door_file(path: PathBuf, door: &DoorFile) -> std::io::Result<Written> {
    let mut file = std::fs::File::create(&path)?;
    let text = serde_json::to_string(door).unwrap_or_default();
    file.write_all(text.as_bytes())?;
    Ok(Written { path, text })
}

pub type Calls = futures::channel::mpsc::UnboundedReceiver<Call>;

/// An open door. Dropped, it returns once its listener is gone, whatever
/// connections are still being answered.
pub struct Opened {
    port: u16,
    closed: Arc<AtomicBool>,
    gone: std::sync::mpsc::Receiver<()>,
    _written: Written,
}

impl Drop for Opened {
    fn drop(&mut self) {
        if shut(self.port, &self.closed) {
            let _ = self.gone.recv();
        }
        tracing::info!(target: "ducktape::app", port = self.port, "ax_door_closed");
    }
}

/// Marks the door closed and wakes its accept loop; false when the loop
/// could not be reached, so nothing will wake it.
fn shut(port: u16, closed: &AtomicBool) -> bool {
    closed.store(true, Ordering::SeqCst);
    TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
}

/// What follow holds while the door is open: the shell's serving task,
/// dropped first so no call is answered past the close, then the door.
struct Following {
    _serving: gpui_kit::Task<()>,
    _door: Opened,
}

pub fn follow(
    port: u16,
    prefs: &Entity<Slice<Prefs>>,
    serving: impl Fn(Calls, &mut App) -> gpui_kit::Task<()> + 'static,
    cx: &mut App,
) {
    let held: Rc<RefCell<Option<Following>>> = Rc::default();
    let kept = held.clone();
    let turn = move |prefs: Entity<Slice<Prefs>>, cx: &mut App| {
        let on = prefs.read(cx).get().debug;
        let opened = held.borrow().is_some();
        match (on, opened) {
            (true, false) => {
                let Some((calls, door)) = open(port) else {
                    return;
                };
                super::natives::serve(cx);
                let serving = serving(calls, cx);
                *held.borrow_mut() = Some(Following {
                    _serving: serving,
                    _door: door,
                });
            }
            (false, true) => {
                held.borrow_mut().take();
                super::natives::stop(cx);
            }
            _ => {}
        }
    };
    turn(prefs.clone(), cx);
    cx.observe(prefs, turn).detach();
    cx.on_app_quit(move |_| {
        kept.borrow_mut().take();
        async {}
    })
    .detach();
}

pub fn open(port: u16) -> Option<(Calls, Opened)> {
    open_in(|| listen(port), Ok(door_file()))
}

fn open_in(
    listen: impl FnOnce() -> std::io::Result<(u16, Connections)>,
    file: Result<PathBuf, String>,
) -> Option<(Calls, Opened)> {
    // the door file's path is settled, and its directory there, before the
    // port is taken: a door no client can learn of is never opened. The
    // directory is the shell's to make and make private (`contract::Dirs`);
    // the door never makes it
    let file = match file {
        Ok(file) if file.parent().is_some_and(std::path::Path::is_dir) => file,
        Ok(file) => {
            let error = format!("{}: no runtime directory", file.display());
            tracing::warn!(target: "ducktape::app", reason = "ax_door_file_unwritten", %error, "the test door stays shut");
            return None;
        }
        Err(error) => {
            tracing::warn!(target: "ducktape::app", reason = "ax_door_file_unwritten", %error, "the test door stays shut");
            return None;
        }
    };
    let (port, connections) = match listen() {
        Ok(opened) => opened,
        Err(error) => {
            // a door file left by a run before names a door that is not
            // this app's: a client must not take its token to that port
            let _ = std::fs::remove_file(&file);
            tracing::warn!(target: "ducktape::app", reason = "ax_door_unbound", %error, "the test door stays shut");
            return None;
        }
    };
    let door = DoorFile {
        port,
        token: format!("{:032x}", rand::random::<u128>()),
    };
    let (sender, calls) = futures::channel::mpsc::unbounded();
    let token = door.token.clone();
    let closed = Arc::new(AtomicBool::new(false));
    let closing = closed.clone();
    let (left, gone) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("ax-door".into())
        .spawn(move || {
            accept(connections, &token, &closing, left, |request| {
                let (reply, answer) = oneshot::channel();
                sender.unbounded_send((request, reply)).ok()?;
                Some(answer)
            })
        })
        .ok()?;
    let written = match write_door_file(file, &door) {
        Ok(written) => written,
        Err(error) => {
            shut(port, &closed);
            tracing::warn!(target: "ducktape::app", reason = "ax_door_file_unwritten", %error, "the test door stays shut");
            return None;
        }
    };
    tracing::info!(target: "ducktape::app", port, "ax_door_open");
    Some((
        calls,
        Opened {
            port,
            closed,
            gone,
            _written: written,
        },
    ))
}

/// The door's HTTP/1.1 loop: one request per connection, each connection
/// read and answered on a thread of its own, so a caller that stalls or
/// trickles holds up no other. At the first connection after the door
/// closed the listener goes and `left` drops; the connections already taken
/// finish on their own threads. A listener that fails closes the door, since
/// nothing tells when it would take a connection again.
fn accept(
    mut connections: Connections,
    token: &str,
    closed: &AtomicBool,
    left: std::sync::mpsc::Sender<()>,
    answer: impl Fn(Request) -> Option<oneshot::Receiver<Reply>> + Sync,
) {
    std::thread::scope(|scope| {
        loop {
            let stream = connections();
            if closed.load(Ordering::SeqCst) {
                break;
            }
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionAborted => continue,
                Err(error) => {
                    tracing::warn!(target: "ducktape::app", reason = "ax_door_failed", %error, "the test door closed: turn Debug mode off and on to open it again");
                    break;
                }
            };
            let answer = &answer;
            scope.spawn(move || serve(stream, token, answer));
        }
        drop(connections);
        drop(left);
    });
}

/// One connection to the door: its request read, routed and answered.
fn serve(
    mut stream: TcpStream,
    token: &str,
    answer: &impl Fn(Request) -> Option<oneshot::Receiver<Reply>>,
) {
    let holds_the_token = |_: &str, _: &str, bearer: Option<&str>| {
        crate::http1::same(bearer.unwrap_or_default(), token)
    };
    let reply = match crate::http1::read_request(&stream, holds_the_token) {
        Err(_) => Reply::new(400, json!({ "error": "not an HTTP/1.1 request" })),
        Ok(request) if !holds_the_token("", "", request.bearer.as_deref()) => {
            Reply::new(401, json!({ "error": "the door's token is required" }))
        }
        Ok(request) => match route(&request.method, &request.target, &request.body) {
            Ok(request) => answer(request)
                .and_then(|owed| answered(&stream, owed))
                .unwrap_or_else(|| Reply::new(503, json!({ "error": "the app is closing" }))),
            Err(reply) => reply,
        },
    };
    let revision = reply.revision.map_or(String::new(), |revision| {
        format!("X-Ax-Revision: {revision}\r\n")
    });
    let working = match &reply.working[..] {
        [] => String::new(),
        working => format!("{WORKING}: {}\r\n", working.join(", ")),
    };
    let headers = revision + &working;
    let _ = crate::http1::write_reply(&mut stream, reply.status, &headers, &reply.body);
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// The answer owed to the caller on `stream`; none when the door closed or the caller left first, and then its call
/// ends with it. A thread of its own hears the caller leave, until `serve` shuts the stream.
fn answered(stream: &TcpStream, owed: oneshot::Receiver<Reply>) -> Option<Reply> {
    let heard = stream.try_clone().ok()?;
    let (here, left) = oneshot::channel::<()>();
    let hearing = move || {
        let _ = std::io::copy(&mut &heard, &mut std::io::sink());
        drop(here);
    };
    let thread = std::thread::Builder::new().name("ax-door-caller".into());
    thread.spawn(hearing).ok()?;
    match futures::executor::block_on(futures::future::select(owed, left)) {
        futures::future::Either::Left((answered, _)) => answered.ok(),
        futures::future::Either::Right(_) => None,
    }
}

fn route(method: &str, target: &str, body: &[u8]) -> Result<Request, Reply> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let params: HashMap<&str, &str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let filter = Filter {
        window: params.get("window").map(|value| value.to_string()),
        view: params.get("view").map(|value| value.to_string()),
    };
    let flag = |name| params.get(name) == Some(&"1");
    match (method, path.trim_start_matches('/')) {
        ("GET", "tree") => Ok(Request::Tree {
            filter,
            compact: flag("compact"),
            bounds: flag("bounds"),
        }),
        ("GET", "actions") => Ok(Request::Actions(filter)),
        ("POST", "act") => parse(body).map(Request::Act),
        ("POST", "wait") => parse(body).map(Request::Wait),
        ("POST", "key") => parse(body).map(Request::Key),
        ("GET", "keys") => Ok(Request::Keys(filter)),
        ("POST", "drag") => parse(body).map(Request::Drag),
        ("GET", "audit") => Ok(Request::Audit {
            filter,
            walk: flag("walk"),
            launcher: flag("launcher"),
        }),
        ("GET", "perf") => Ok(Request::Perf {
            by_instance: params.get("by") == Some(&"instance"),
        }),
        ("POST", "perf/reset") => Ok(Request::PerfReset),
        ("GET", "perf/frames") => Ok(Request::PerfFrames),
        ("POST", "motion") => parse(body).map(Request::Motion),
        ("GET", "inspect/tree") => Ok(Request::Inspect(inspect::Ask::Tree(
            params.get("in").map(|scope| scope.to_string()),
        ))),
        ("POST", "inspect/find") => {
            parse(body).map(|find| Request::Inspect(inspect::Ask::Find(find)))
        }
        ("POST", "inspect/press") => {
            parse(body).map(|press| Request::Inspect(inspect::Ask::Press(press)))
        }
        ("POST", "inspect/type") => {
            parse(body).map(|typed| Request::Inspect(inspect::Ask::Type(typed)))
        }
        ("POST", "inspect/wait") => {
            parse(body).map(|wait| Request::Inspect(inspect::Ask::Wait(wait)))
        }
        ("POST", "inspect/scroll") => {
            parse(body).map(|scroll| Request::Inspect(inspect::Ask::Scroll(scroll)))
        }
        ("GET", "inspect/screenshot") => Ok(Request::Inspect(inspect::Ask::Screenshot(
            params.get("window").map(|window| window.to_string()),
        ))),
        ("GET", "inspect/memory") => Ok(Request::Inspect(inspect::Ask::Memory {
            regions: flag("regions"),
        })),
        ("GET", "inspect/listeners") => {
            let number = |name: &str| params.get(name).and_then(|value| value.parse::<f32>().ok());
            match (number("x"), number("y")) {
                (Some(x), Some(y)) => Ok(Request::Inspect(inspect::Ask::Listeners {
                    window: params.get("window").map(|window| window.to_string()),
                    x,
                    y,
                })),
                _ => Err(Reply::new(
                    400,
                    json!({ "error": "listeners takes x and y, in window pixels" }),
                )),
            }
        }
        _ => {
            let endpoints = vec![
                "GET /tree",
                "GET /actions",
                "POST /act",
                "POST /wait",
                "POST /key",
                "GET /keys",
                "POST /drag",
                "GET /audit",
                "GET /perf",
                "POST /perf/reset",
                "GET /perf/frames",
                "POST /motion",
                "GET /inspect/tree",
                "POST /inspect/find",
                "POST /inspect/press",
                "POST /inspect/type",
                "POST /inspect/wait",
                "POST /inspect/scroll",
                "GET /inspect/screenshot",
                "GET /inspect/memory",
                "GET /inspect/listeners",
            ];
            Err(Reply::new(
                404,
                json!({ "error": "no such endpoint", "endpoints": endpoints }),
            ))
        }
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Reply> {
    serde_json::from_slice(body)
        .map_err(|error| Reply::new(400, json!({ "error": error.to_string() })))
}

struct Answered {
    status: u16,
    working: Option<String>,
    body: String,
}

/// One call to the door.
fn call(door: &DoorFile, method: &str, target: &str, body: &str) -> std::io::Result<Answered> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, door.port))?;
    write!(
        stream,
        "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        door.token,
        body.len()
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|status| status.parse().ok())
        .unwrap_or(0);
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or_default();
    let mut headers = head.lines().filter_map(|line| line.split_once(": "));
    let working = headers.find_map(|(name, value)| (name == WORKING).then(|| value.to_owned()));
    Ok(Answered {
        status,
        working,
        body: body.to_owned(),
    })
}

/// The seats the door did not wait for: a call into each has used a whole slice of fuel, so what the reply says of it
/// is as it was last drawn.
const WORKING: &str = "X-Ax-Working";

const USAGE: &str = "usage: ducktape-app ax tree [--window W] [--view V] [--compact] [--bounds]
       ducktape-app ax actions [--window W] [--view V]
       ducktape-app ax act <id> <press|focus|set_value|type|increment|decrement|expand|collapse|context_menu|scroll_into_view> [value]
       ducktape-app ax key <keys> [--text T] [--window W] [--no-read]   (keys: tab, shift-tab, enter, ctrl-k …; --no-read: press without reading any tree, answers {}, docs/perf/README.md)
       ducktape-app ax keys [--window W]
       ducktape-app ax drag <x1,y1> <x2,y2> [--id ID] [--steps N] [--window W]   (px; local to ID's bounds when given)
       ducktape-app ax audit [--window W] [--view V] [--walk] [--launcher]   (docs/ax.md; --launcher: the shell screen is not the desk)
       ducktape-app ax wait [--role R] [--name N] [--state S] [--in W[/V]] [--gone] [--deadline-ms MS]
       ducktape-app ax perf [--by instance | --reset]   (docs/perf/README.md; Debug mode on; --reset starts a measurement: counters, gpui histograms and frames from now)
       ducktape-app ax perf frames   (the frames since the read before, inside the measurement --reset started)
       ducktape-app ax inspect tree [--in W[:V]]   (the views' own trees by authored path, `undrawn` on what a list holds past the edge of the screen, and the shell's own controls by id; no accessibility tree)
       ducktape-app ax inspect find [--id ID] [--role R] [--label L] [--text T] [--in W[:V]]
       ducktape-app ax inspect press <id> [click|aux_click|submit|dismiss]   (scrolled into view first; a view's node: its own handler event; a native control: a pointer's click, refused when covered)
       ducktape-app ax inspect type <id> <text>   (scrolled into view first)
       ducktape-app ax inspect scroll <id> (--by X,Y | --to start|end --deadline-ms MS)   (a wheel at the node's middle: by px once, or to an end until a wheel moves nothing on screen; refused when covered)
       ducktape-app ax inspect wait [--id ID] [--role R] [--label L] [--text T] [--in W[:V]] [--gone] --deadline-ms MS   (408 carries the tree it last read)
       ducktape-app ax inspect screenshot [--window W]   (a PNG in base64, in a build with test-support; else 501 in its own words)
       ducktape-app ax inspect memory [--regions]   (the app's memory by owner beside the OS's own figures; --regions adds the OS's breakdown by region)";

/// `x,y` as the CLI takes a position.
fn point(word: &str) -> Option<[f32; 2]> {
    let (x, y) = word.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

/// `ducktape-app ax …`: prints the door's JSON. Exit 0 answered, 1 not
/// found, refused or timed out, 2 the door is not open.
pub fn cli(args: &[String]) -> i32 {
    let Some((method, target, body)) = request(args) else {
        eprintln!("{USAGE}");
        return 1;
    };
    let door = {
        let path = door_file();
        std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))
            .and_then(|text| {
                serde_json::from_str::<DoorFile>(&text).map_err(|error| error.to_string())
            })
    };
    let shut = "the door is not open: turn on Debug mode (Settings › About)";
    let door = match door {
        Ok(door) => door,
        Err(error) => {
            eprintln!("ax: {shut} ({error})");
            return 2;
        }
    };
    match call(&door, method, &target, &body) {
        Ok(answered) => {
            println!("{}", answered.body);
            if let Some(working) = answered.working {
                eprintln!("ax: still working, so as last drawn: {working}");
            }
            i32::from(answered.status != 200)
        }
        Err(error) => {
            eprintln!("ax: {shut} (127.0.0.1:{}: {error})", door.port);
            2
        }
    }
}

/// The door call the CLI's words ask for: method, target and body; `None`
/// for words the usage does not list.
fn request(args: &[String]) -> Option<(&'static str, String, String)> {
    let mut flags: HashMap<&str, &str> = HashMap::new();
    let mut words = Vec::new();
    let mut rest = args.iter().skip(1);
    while let Some(arg) = rest.next() {
        match arg.strip_prefix("--") {
            Some(
                name @ ("compact" | "bounds" | "gone" | "walk" | "launcher" | "reset" | "no-read"
                | "regions"),
            ) => {
                flags.insert(name, "1");
            }
            Some(name) => {
                flags.insert(name, rest.next().map_or("", String::as_str));
            }
            None => words.push(arg.as_str()),
        }
    }
    let query = |names: &[&str]| {
        names
            .iter()
            .filter_map(|name| flags.get(name).map(|value| format!("{name}={value}")))
            .collect::<Vec<_>>()
            .join("&")
    };
    let (method, target, body) = match (args.first().map(String::as_str), &words[..]) {
        (Some("tree"), []) => ("GET", format!("/tree?{}", query(&["window", "view", "compact", "bounds"])), String::new()),
        (Some("actions"), []) => ("GET", format!("/actions?{}", query(&["window", "view"])), String::new()),
        (Some("act"), [id, action, value @ ..]) if value.len() <= 1 => (
            "POST",
            "/act".to_owned(),
            json!({ "id": id, "action": action, "value": value.first() }).to_string(),
        ),
        (Some("key"), keys) if keys.len() <= 1 => (
            "POST",
            "/key".to_owned(),
            json!({ "keys": keys.first().copied().unwrap_or_default(), "text": flags.get("text").copied().unwrap_or_default(), "window": flags.get("window"), "delta": !flags.contains_key("no-read") }).to_string(),
        ),
        (Some("keys"), []) => ("GET", format!("/keys?{}", query(&["window"])), String::new()),
        (Some("audit"), []) => (
            "GET",
            format!("/audit?{}", query(&["window", "view", "walk", "launcher"])),
            String::new(),
        ),
        (Some("drag"), [from, to]) if point(from).is_some() && point(to).is_some() => (
            "POST",
            "/drag".to_owned(),
            json!({
                "id": flags.get("id"),
                "from": point(from),
                "to": point(to),
                "steps": flags.get("steps").and_then(|steps| steps.parse::<u32>().ok()),
                "window": flags.get("window"),
            })
            .to_string(),
        ),
        (Some("wait"), []) => (
            "POST",
            "/wait".to_owned(),
            json!({
                "role": flags.get("role"),
                "name": flags.get("name"),
                "state": flags.get("state"),
                "in": flags.get("in"),
                "gone": flags.contains_key("gone"),
                "deadline_ms": flags.get("deadline-ms").and_then(|ms| ms.parse::<u64>().ok()).unwrap_or(5000),
            })
            .to_string(),
        ),
        (Some("perf"), []) if !flags.contains_key("reset") => {
            ("GET", format!("/perf?{}", query(&["by"])), String::new())
        }
        (Some("perf"), []) if !flags.contains_key("by") => ("POST", "/perf/reset".to_owned(), String::new()),
        (Some("perf"), ["frames"]) if flags.is_empty() => ("GET", "/perf/frames".to_owned(), String::new()),
        (Some("inspect"), ["tree"]) => ("GET", format!("/inspect/tree?{}", query(&["in"])), String::new()),
        (Some("inspect"), ["find"]) => (
            "POST",
            "/inspect/find".to_owned(),
            json!({ "id": flags.get("id"), "role": flags.get("role"), "label": flags.get("label"), "text": flags.get("text"), "in": flags.get("in") }).to_string(),
        ),
        (Some("inspect"), ["press", id, press @ ..]) if press.len() <= 1 => (
            "POST",
            "/inspect/press".to_owned(),
            json!({ "id": id, "press": press.first().copied().unwrap_or("click") }).to_string(),
        ),
        (Some("inspect"), ["type", id, text]) => (
            "POST",
            "/inspect/type".to_owned(),
            json!({ "id": id, "text": text }).to_string(),
        ),
        (Some("inspect"), ["wait"]) if flags.get("deadline-ms").is_some_and(|ms| ms.parse::<u64>().is_ok()) => (
            "POST",
            "/inspect/wait".to_owned(),
            json!({
                "id": flags.get("id"),
                "role": flags.get("role"),
                "label": flags.get("label"),
                "text": flags.get("text"),
                "in": flags.get("in"),
                "gone": flags.contains_key("gone"),
                "deadline_ms": flags.get("deadline-ms").and_then(|ms| ms.parse::<u64>().ok()),
            })
            .to_string(),
        ),
        (Some("inspect"), ["scroll", id]) if flags.get("by").is_some_and(|by| point(by).is_some()) => (
            "POST",
            "/inspect/scroll".to_owned(),
            json!({ "id": id, "by": flags.get("by").and_then(|by| point(by)).map(|[x, y]| json!({ "x": x, "y": y })) }).to_string(),
        ),
        (Some("inspect"), ["scroll", id]) if flags.get("deadline-ms").is_some_and(|ms| ms.parse::<u64>().is_ok()) => (
            "POST",
            "/inspect/scroll".to_owned(),
            json!({ "id": id, "to": flags.get("to"), "deadline_ms": flags.get("deadline-ms").and_then(|ms| ms.parse::<u64>().ok()) }).to_string(),
        ),
        (Some("inspect"), ["screenshot"]) => ("GET", format!("/inspect/screenshot?{}", query(&["window"])), String::new()),
        (Some("inspect"), ["memory"]) => ("GET", format!("/inspect/memory?{}", query(&["regions"])), String::new()),
        (Some("inspect"), ["listeners"]) => ("GET", format!("/inspect/listeners?{}", query(&["window", "x", "y"])), String::new()),
        _ => return None,
    };
    Some((method, target, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    /// `/perf` reads, by program unless `?by=instance`; only a POST resets,
    /// and both are in the 404 list a wrong path gets.
    #[test]
    fn perf_routes() {
        assert_eq!(
            route("GET", "/perf", b""),
            Ok(Request::Perf { by_instance: false })
        );
        assert_eq!(
            route("GET", "/perf?by=instance", b""),
            Ok(Request::Perf { by_instance: true })
        );
        assert_eq!(route("POST", "/perf/reset", b""), Ok(Request::PerfReset));
        let Err(refused) = route("GET", "/perf/reset", b"") else {
            panic!("a GET never resets");
        };
        assert_eq!(refused.status, 404);
        assert!(refused.body.contains("POST /perf/reset"));
        assert!(refused.body.contains("GET /perf/frames"));
        assert_eq!(route("GET", "/perf/frames", b""), Ok(Request::PerfFrames));
        assert!(route("POST", "/perf/frames", b"").is_err());
    }

    /// `POST /motion` carries whether to ask for less motion; a body
    /// without it is refused, and the path is in the 404 list.
    #[test]
    fn motion_route() {
        assert_eq!(
            route("POST", "/motion", br#"{"reduce":true}"#),
            Ok(Request::Motion(crate::ax::Motion { reduce: true }))
        );
        let Err(refused) = route("POST", "/motion", b"{}") else {
            panic!("a motion request says which");
        };
        assert_eq!(refused.status, 400);
        let Err(refused) = route("GET", "/motion", b"") else {
            panic!("a GET never sets it");
        };
        assert!(refused.body.contains("POST /motion"));
    }

    /// `ax perf` is a GET of `/perf`, with `--by instance` carried as the
    /// query; `ax perf --reset` is the POST that zeroes it, and takes no `--by`.
    #[test]
    fn perf_cli_words() {
        assert_eq!(
            request(&words("perf")),
            Some(("GET", "/perf?".to_owned(), String::new()))
        );
        assert_eq!(
            request(&words("perf --by instance")),
            Some(("GET", "/perf?by=instance".to_owned(), String::new()))
        );
        assert_eq!(request(&words("perf extra")), None);
        assert_eq!(
            request(&words("perf --reset")),
            Some(("POST", "/perf/reset".to_owned(), String::new()))
        );
        assert_eq!(request(&words("perf --reset --by instance")), None);
        assert_eq!(
            request(&words("perf frames")),
            Some(("GET", "/perf/frames".to_owned(), String::new()))
        );
        assert_eq!(request(&words("perf frames --by instance")), None);
    }

    #[test]
    fn listeners_route_and_cli_words() {
        assert_eq!(
            route("GET", "/inspect/listeners?x=10&y=20.5&window=console", b""),
            Ok(Request::Inspect(inspect::Ask::Listeners {
                window: Some("console".into()),
                x: 10.,
                y: 20.5,
            }))
        );
        assert_eq!(
            route("GET", "/inspect/listeners?x=10", b"")
                .unwrap_err()
                .status,
            400
        );
        assert_eq!(
            request(&words("inspect listeners --x 10 --y 20")),
            Some((
                "GET",
                "/inspect/listeners?x=10&y=20".to_owned(),
                String::new()
            ))
        );
    }

    #[test]
    fn memory_route_and_cli_words() {
        assert_eq!(
            route("GET", "/inspect/memory?regions=1", b""),
            Ok(Request::Inspect(inspect::Ask::Memory { regions: true }))
        );
        assert_eq!(
            route("GET", "/inspect/memory", b""),
            Ok(Request::Inspect(inspect::Ask::Memory { regions: false }))
        );
        assert_eq!(
            request(&words("inspect memory --regions")),
            Some(("GET", "/inspect/memory?regions=1".to_owned(), String::new()))
        );
        assert_eq!(
            request(&words("inspect memory")),
            Some(("GET", "/inspect/memory?".to_owned(), String::new()))
        );
    }

    /// `POST /key` carries `"delta": false` when asked, and only then; a body
    /// without it means the delta, as before.
    #[test]
    fn key_route_parses_the_no_delta_flag() {
        let key = |body: &str| match route("POST", "/key", body.as_bytes()) {
            Ok(Request::Key(key)) => key,
            other => panic!("not a key request: {other:?}"),
        };
        assert!(key(r#"{"keys":"tab"}"#).delta);
        let bare = key(r#"{"keys":"tab","window":"console","delta":false}"#);
        assert!(!bare.delta);
        assert_eq!(bare.window.as_deref(), Some("console"));
    }

    /// `ax key … --no-read` sends `"delta": false`; without it the body says
    /// `true`, and the flag takes no value word.
    #[test]
    fn key_cli_words() {
        let body = |line: &str| {
            let (method, target, body) = request(&words(line)).expect("a key request");
            assert_eq!((method, target.as_str()), ("POST", "/key"));
            serde_json::from_str::<serde_json::Value>(&body).unwrap()
        };
        assert_eq!(body("key tab --window console")["delta"], true);
        let quiet = body("key tab --no-read --window console");
        assert_eq!(quiet["delta"], false);
        assert_eq!(
            (quiet["keys"].as_str(), quiet["window"].as_str()),
            (Some("tab"), Some("console"))
        );
        assert_eq!(body("key --no-read")["keys"], "");
    }

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    /// A door on an ephemeral port that answers `{}` to every request it
    /// routes, and what reached its `answer`. Its thread outlives the test:
    /// `accept` never returns.
    fn door() -> (u16, std::sync::mpsc::Receiver<Request>) {
        let (port, connections) = listen(0).unwrap();
        let (heard, seen) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let left = std::sync::mpsc::channel().0;
            accept(
                connections,
                TOKEN,
                &AtomicBool::new(false),
                left,
                move |request| {
                    heard.send(request).ok()?;
                    let (reply, owed) = oneshot::channel();
                    reply.send(Reply::ok(json!({}))).ok()?;
                    Some(owed)
                },
            )
        });
        (port, seen)
    }

    /// `bytes` sent as they are; the answer's status and body, or an error
    /// when none came within 3 s.
    fn send(port: u16, bytes: &[u8]) -> std::io::Result<(u16, String)> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(bytes)?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        let status = response
            .split_whitespace()
            .nth(1)
            .and_then(|status| status.parse().ok())
            .unwrap_or(0);
        let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        Ok((status, body.to_owned()))
    }

    /// A request as the CLI writes it, under `token`.
    fn request_with(token: &str, method: &str, target: &str, body: &str) -> Vec<u8> {
        format!(
            "{method} {target} HTTP/1.1\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    /// A wrong token, or none, is 401 and the app never hears of the
    /// request; the right one reaches it.
    #[test]
    fn a_wrong_token_is_refused_before_the_app_hears_of_it() {
        let (port, seen) = door();
        let wrong = TOKEN.replace('0', "1");
        let (status, _) = send(port, &request_with(&wrong, "GET", "/tree", "")).unwrap();
        assert_eq!(status, 401);
        let (status, _) = send(port, b"GET /tree HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(status, 401);
        let (status, _) = send(port, &request_with(TOKEN, "GET", "/tree", "")).unwrap();
        assert_eq!(status, 200);
        assert!(matches!(seen.try_recv(), Ok(Request::Tree { .. })));
        assert!(seen.try_recv().is_err(), "only the request with the token");
    }

    /// `POST /reveal` is no endpoint: a 404 whose endpoint list leaves it
    /// out, and the app never hears of it.
    #[test]
    fn reveal_is_no_endpoint() {
        let reveal = request_with(TOKEN, "POST", "/reveal", r#"{"id":"console:x"}"#);
        let (port, seen) = door();
        let (status, body) = send(port, &reveal).unwrap();
        assert_eq!(status, 404);
        assert!(body.contains("POST /act") && !body.contains("reveal"));
        assert!(seen.try_recv().is_err());
    }

    /// A caller that sends a byte now and then, never a whole request,
    /// holds up no other caller: the next one is answered while it is
    /// still sending.
    #[test]
    fn a_trickling_caller_holds_up_no_other() {
        let (port, seen) = door();
        let mut slow = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        slow.write_all(b"G").unwrap();
        let (status, _) = send(port, &request_with(TOKEN, "GET", "/tree", "")).unwrap();
        assert_eq!(status, 200);
        assert!(matches!(seen.try_recv(), Ok(Request::Tree { .. })));
        drop(slow);
    }

    type Listened = std::io::Result<(u16, Connections)>;

    fn told_when_let_go() -> (impl FnOnce() -> Listened, std::sync::mpsc::Receiver<()>) {
        let (held, let_go) = std::sync::mpsc::channel::<()>();
        let listen = move || {
            let (port, mut connections) = listen(0)?;
            let next = move || {
                let _listening = &held;
                connections()
            };
            Ok((port, Box::new(next) as Connections))
        };
        (listen, let_go)
    }

    fn is_let_go(listener: &std::sync::mpsc::Receiver<()>) -> bool {
        listener.try_recv() == Err(std::sync::mpsc::TryRecvError::Disconnected)
    }

    /// An open door has its file, naming a port that answers; closed, the
    /// file goes, its calls end once its thread let the listener go.
    #[test]
    fn a_closed_door_takes_its_file_and_frees_its_port() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ax-door.json");
        let (listen, listener) = told_when_let_go();
        let (calls, opened) = open_in(listen, Ok(path.clone())).unwrap();
        let door: DoorFile =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (status, _) = send(door.port, &request_with("wrong", "GET", "/tree", "")).unwrap();
        assert_eq!(status, 401);
        assert!(!is_let_go(&listener), "the open door let its port go");
        drop(opened);
        assert!(is_let_go(&listener), "the closed door still holds its port");
        assert!(!path.exists(), "the file outlived the door");
        assert!(futures::executor::block_on(calls.collect::<Vec<_>>()).is_empty());
    }

    /// Closing the door frees its port at once, while a call it took is
    /// still unanswered (a long `POST /wait`): Debug mode turned back on
    /// binds the same fixed port again, as the phone's door does. The call
    /// left behind is answered 503.
    #[test]
    fn a_closed_door_frees_its_port_with_a_call_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ax-door.json");
        let (listen, listener) = told_when_let_go();
        let (mut calls, opened) = open_in(listen, Ok(path.clone())).unwrap();
        let door: DoorFile =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut waiting = TcpStream::connect((Ipv4Addr::LOCALHOST, door.port)).unwrap();
        waiting
            .write_all(&request_with(&door.token, "GET", "/tree", ""))
            .unwrap();
        let (_, reply) = futures::executor::block_on(calls.next()).unwrap();
        drop(opened);
        assert!(is_let_go(&listener), "the closed door still holds its port");
        drop(reply);
        let mut answer = String::new();
        waiting.read_to_string(&mut answer).unwrap();
        assert_eq!(answer.split_whitespace().nth(1), Some("503"));
    }

    /// A caller that leaves ends its call: what would answer it hears so.
    #[test]
    fn a_caller_that_leaves_ends_its_call() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ax-door.json");
        let (mut calls, _opened) = open_in(|| listen(0), Ok(path.clone())).unwrap();
        let door: DoorFile =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut leaving = TcpStream::connect((Ipv4Addr::LOCALHOST, door.port)).unwrap();
        leaving
            .write_all(&request_with(&door.token, "GET", "/tree", ""))
            .unwrap();
        let (_, mut reply) = futures::executor::block_on(calls.next()).unwrap();
        assert!(!reply.is_canceled());
        drop(leaving);
        futures::executor::block_on(reply.cancellation());
    }

    /// A reply names the seats the door did not wait for, and the client reads them.
    #[test]
    fn a_reply_names_the_seats_still_working() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ax-door.json");
        let (mut calls, _opened) = open_in(|| listen(0), Ok(path.clone())).unwrap();
        let door: DoorFile =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let asked = |working: &[&str]| {
            let working = working.iter().map(ToString::to_string).collect();
            std::thread::scope(|scope| {
                let answered = scope.spawn(|| call(&door, "GET", "/tree", "").unwrap());
                let (_, reply) = futures::executor::block_on(calls.next()).unwrap();
                let sent = reply.send(Reply::ok(json!([])).revised(1, working));
                sent.expect("the caller waits");
                answered.join().unwrap()
            })
        };
        let mut asked = asked;
        let behind = asked(&["console/chat", "console2/forge"]);
        assert_eq!((behind.status, behind.body.as_str()), (200, "[]"));
        assert_eq!(
            behind.working.as_deref(),
            Some("console/chat, console2/forge")
        );
        assert_eq!(asked(&[]).working, None);
    }

    /// The door never makes its own directory: a runtime directory the
    /// shell did not make (and so did not make private) is no door at all,
    /// and the port stays free.
    #[test]
    fn a_door_makes_no_runtime_directory() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("forgotten");
        let path = missing.join("ax-door.json");
        let listen = || panic!("a door with no file took a port");
        assert!(open_in(listen, Ok(path)).is_none());
        assert!(!missing.exists(), "the door made the directory itself");
    }

    /// Quitting leaves a door file another app has since written in its
    /// place.
    #[test]
    fn quitting_leaves_another_apps_door_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ax-door.json");
        let ours = DoorFile {
            port: 1,
            token: "ours".into(),
        };
        let written = write_door_file(path.clone(), &ours).unwrap();
        std::fs::write(&path, r#"{"port":2,"token":"theirs"}"#).unwrap();
        drop(written);
        assert!(path.exists(), "another app's door file went");
    }

    /// A door that cannot bind its port takes away the file a run before
    /// left, so no client carries that run's token to whoever holds the
    /// port now.
    #[test]
    fn a_door_that_cannot_bind_takes_a_stale_file_away() {
        let (port, _held) = listen(0).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ax-door.json");
        std::fs::write(&path, r#"{"port":1,"token":"stale"}"#).unwrap();
        assert!(open_in(|| listen(port), Ok(path.clone())).is_none());
        assert!(!path.exists(), "the stale door file stayed");
    }

    /// A door file path that cannot be made leaves no listener: nothing is
    /// bound, so the port stays free.
    #[test]
    fn a_door_with_no_file_path_binds_nothing() {
        let listen = || panic!("a door no client can use took a port");
        assert!(open_in(listen, Err("no cache dir".into())).is_none());
    }

    /// A wrong token with a large declared body is 401 at once: the caller
    /// never sends the body, and the door does not wait for it.
    #[test]
    fn a_wrong_token_is_refused_without_reading_the_body() {
        let (port, seen) = door();
        let head = format!(
            "POST /act HTTP/1.1\r\nAuthorization: Bearer wrong\r\nContent-Length: {}\r\n\r\n",
            1u64 << 40
        );
        assert_eq!(send(port, head.as_bytes()).unwrap().0, 401);
        assert!(seen.try_recv().is_err());
    }

    /// `POST /key` and `POST /act` take typed text of any length.
    #[test]
    fn typed_text_is_taken_whole() {
        let status = |path: &str, body: serde_json::Value| {
            route("POST", path, body.to_string().as_bytes())
                .map_or_else(|reply| reply.status, |_| 200)
        };
        let long = "é".repeat(1 << 16);
        assert_eq!(status("/key", json!({ "text": long })), 200);
        assert_eq!(
            status(
                "/act",
                json!({ "id": "x", "action": "type", "value": long })
            ),
            200
        );
    }
}
