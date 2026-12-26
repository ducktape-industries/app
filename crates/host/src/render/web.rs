//! The web pieces (`wire::Node::Web`, `Node::Artifact`) on this host. With feature `web` a piece is a
//! `ducktape_web::Page`, kept from the frame that first has it to the one that no longer does; without it
//! its address is a link, or a line says that the page shows only in the app.

use super::*;
use crate::a11y::Control as _;
use crate::haptics::Pressed as _;
#[cfg(feature = "web")]
use crate::runtime::revised::Revised;

/// A CEF child process (this binary started with `--type=...`) runs CEF
/// and exits here; the app's own process returns at once.
pub fn subprocess() {
    #[cfg(feature = "web")]
    if let Some(code) = ducktape_web::child() {
        std::process::exit(code);
    }
}

/// CEF down, if a page started it: after the app's run returns.
pub fn shutdown() {
    #[cfg(feature = "web")]
    ducktape_web::shutdown();
}

#[cfg(all(feature = "door", feature = "web"))]
pub(crate) use ducktape_web::tree_owed;

#[cfg(all(feature = "door", not(feature = "web")))]
pub(crate) fn tree_owed(
    _windows: &[gpui_kit::WindowId],
) -> Option<futures::channel::oneshot::Receiver<()>> {
    None
}

#[derive(Clone)]
pub struct Opened(pub String);

/// An artifact asked to open in the Artifact window: its page in a pane of its own.
#[derive(Clone)]
pub struct OpenArtifact(pub String);

impl EventEmitter<Opened> for ViewTree {}
impl EventEmitter<OpenArtifact> for ViewTree {}

/// The pages of a tree's web pieces, by authored path.
#[derive(Default)]
pub(super) struct Pages {
    #[cfg(feature = "web")]
    pages: HashMap<Key, Piece>,
    #[cfg(feature = "web")]
    commands: Revised<wire::WebCommand>,
    #[cfg(feature = "web")]
    out_of_sight: bool,
}

#[cfg(feature = "web")]
type Key = (AuthoredPath, placed::Opens);

/// One web piece's page and the routes what it hears goes to.
#[cfg(feature = "web")]
struct Piece {
    page: Entity<ducktape_web::Page>,
    on_state: std::rc::Rc<std::cell::Cell<Option<u32>>>,
    on_socket: std::rc::Rc<std::cell::Cell<Option<u32>>>,
    serves: Vec<String>,
    height: std::rc::Rc<std::cell::Cell<Option<u32>>>,
    _state: Subscription,
    _sockets: Subscription,
    _leave: Subscription,
    _follow: Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)>,
}

#[cfg(feature = "web")]
impl Piece {
    fn steer(
        &mut self,
        node: &wire::Node,
        commands: Vec<wire::WebCommand>,
        cx: &mut gpui_kit::App,
    ) {
        let wire::Node::Web {
            serves, on_socket, ..
        } = node
        else {
            return;
        };
        self.on_socket.set(*on_socket);
        if self.serves != *serves {
            self.serves.clone_from(serves);
            self.page.update(cx, |page, _| page.serve(serves.clone()));
        }
        self.page.update(cx, |page, cx| {
            for command in commands {
                match command {
                    wire::WebCommand::Load(url) => page.load(&url, cx),
                    wire::WebCommand::Back => page.back(),
                    wire::WebCommand::Forward => page.forward(),
                    wire::WebCommand::Reload => page.reload(),
                    wire::WebCommand::Stop => page.stop(),
                    wire::WebCommand::SocketAccept(socket) => page.accept(socket),
                    wire::WebCommand::SocketSend { socket, text } => page.send(socket, &text),
                    wire::WebCommand::SocketClose(socket) => page.close(socket),
                    wire::WebCommand::Find { text, forward } => page.find(&text, forward),
                    wire::WebCommand::RetiredStopFinding => page.find("", true),
                    wire::WebCommand::Zoom(percent) => page.zoom(percent),
                    wire::WebCommand::RetiredPrint => {}
                }
            }
        });
    }
}

impl Pages {
    /// Holds what `node`'s frame commands of its page until the page takes it.
    pub(super) fn hold(&mut self, node: &wire::Node, path: &AuthoredPath, given: &Given) {
        #[cfg(feature = "web")]
        if let wire::Node::Web {
            revision, commands, ..
        } = node
        {
            let commands = given.to_web(path, commands);
            self.commands.heard(path, *revision, commands);
        }
        let _ = (node, path, given);
    }

    /// `node`, as its frame arrives and as it is drawn: a page already made does at once what the
    /// frame commands, drawn or not.
    pub(super) fn heard(
        &mut self,
        node: &wire::Node,
        path: &AuthoredPath,
        given: &Given,
        cx: &mut gpui_kit::App,
    ) {
        self.hold(node, path, given);
        #[cfg(feature = "web")]
        if let Some(piece) =
            placed::opens(node).and_then(|opens| self.pages.get_mut(&(path.clone(), opens)))
        {
            piece.steer(node, self.commands.take(path), cx);
        }
        let _ = cx;
    }

    /// Keeps the pages of the pieces still placed; the others close.
    pub(super) fn retain(&mut self, placed: &placed::Placed) {
        #[cfg(feature = "web")]
        {
            self.pages
                .retain(|(path, opens), _| placed.has(path, opens));
            self.commands
                .retain(|path| placed.has(path, &placed::Opens::Page(None)));
        }
        let _ = placed;
    }
}

impl ViewTree {
    pub(super) fn web(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Web {
            id,
            url,
            style,
            on_state,
            serves,
            ..
        } = node
        else {
            unreachable!()
        };
        if !self.places(node) {
            return self.unplaced(id, *style);
        }
        #[cfg(feature = "web")]
        if let Some(piece) = self.page(node, url, *on_state, false, window, cx) {
            let page = piece.page.clone();
            self.webs
                .heard(node, &self.authored_path, &Given::default(), cx);
            if !page.read(cx).unavailable() {
                return div()
                    .refine_style(&self.style(*style))
                    .id(native_id(id))
                    .overflow_hidden()
                    .bg(ground(cx))
                    .capture_any_mouse_down(
                        cx.listener(|this, _: &gpui_kit::MouseDownEvent, _, _| this.activate()),
                    )
                    .capture_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, _, _| {
                        super::interactivity::mark_key(this, event)
                    }))
                    .child(unconfined::beside(page, cx))
                    .into_any_element();
            }
        }
        let _ = (window, on_state);
        match opens_outside_the_app(url, serves) {
            true => link_line(id, url, self.author_of(&native_id(id)), cx),
            false => self.shown_only_in_the_app(id, *style, cx),
        }
    }

    fn shown_only_in_the_app(
        &self,
        id: &wire::ElementIdWire,
        style: wire::StyleId,
        cx: &App,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let said = match cfg!(feature = "web") {
            true => t.says(
                "This can't be shown on this device.",
                "이 기기에서는 이 화면을 볼 수 없습니다.",
            ),
            false => t.says(
                "This can't be shown in a browser. Open it in the ducktape app.",
                "이 화면은 브라우저에서 볼 수 없습니다. ducktape 앱에서 열어 주세요.",
            ),
        };
        div()
            .refine_style(&self.style(style))
            .id(native_id(id))
            .flex()
            .items_center()
            .justify_center()
            .p(px(design::spacing::BLOCK as f32))
            .text_center()
            .text_color(crate::theme::hsla(crate::theme::palette(cx).muted))
            .child(said)
            .into_any_element()
    }

    pub(super) fn artifact(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Artifact {
            id,
            link,
            style,
            open,
        } = node
        else {
            unreachable!()
        };
        if !self.places(node) {
            return self.unplaced(id, *style);
        }
        let content = div()
            .refine_style(&self.style(*style))
            .flex()
            .flex_col()
            .items_start()
            .min_w_0();
        #[cfg(feature = "web")]
        {
            let served = crate::runtime::artifact::serves(link) && ducktape_web::loads(link);
            let piece = match *open && served {
                true => self.page(node, link, None, true, window, cx),
                false => None,
            };
            if let Some(piece) = piece {
                let (page, height) = (piece.page.clone(), piece.height.get());
                let shown = page.read(cx);
                if shows_its_page(shown.unavailable(), shown.state()) {
                    let zoom = self.text_scale.unwrap_or(1.);
                    let height = height.map_or(window.viewport_size().height, |height| {
                        px(height as f32 * zoom)
                    });
                    let palette = crate::theme::palette(cx);
                    let frame = div()
                        .w_full()
                        .overflow_hidden()
                        .border_1()
                        .border_color(crate::theme::hsla(palette.border))
                        .rounded(px(design::radius::CARD as f32))
                        .bg(crate::theme::hsla(palette.surface))
                        .child(div().w_full().h(height).child(unconfined::beside(page, cx)));
                    return content.child(frame).into_any_element();
                }
            }
        }
        let _ = (window, open);
        let card = artifact_card(id, link, self.author_of(&native_id(id)), cx);
        content.child(card).into_any_element()
    }

    #[cfg(feature = "web")]
    fn page(
        &mut self,
        node: &wire::Node,
        address: &str,
        on_state: Option<u32>,
        follows: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<&mut Piece> {
        follow_the_app(cx);
        let zoom = f64::from(self.text_scale.unwrap_or(1.));
        let opens = placed::opens(node).expect("a web piece");
        let key = (self.authored_path.clone(), opens);
        if !self.webs.pages.contains_key(&key) {
            let path = self.authored_path.clone();
            let profile = self.supplies.web_profile.clone()?;
            let piece = open(address, on_state, follows, profile, path, window, cx);
            let hidden = self.webs.out_of_sight;
            piece
                .page
                .update(cx, |page, cx| page.set_hidden(hidden, cx));
            self.webs.pages.insert(key.clone(), piece);
        }
        let piece = self.webs.pages.get_mut(&key).expect("made above");
        piece.on_state.set(on_state);
        piece.page.read(cx).follow_app_zoom(zoom);
        Some(piece)
    }
}

impl ViewTree {
    pub(crate) fn set_web_in_sight(&mut self, in_sight: bool, cx: &mut gpui_kit::App) {
        #[cfg(feature = "web")]
        if self.webs.out_of_sight == in_sight {
            self.webs.out_of_sight = !in_sight;
            self.hide_pages(cx);
        }
        let _ = (in_sight, cx);
    }

    pub(crate) fn set_web_window(&self, window: gpui_kit::AnyWindowHandle, cx: &mut gpui_kit::App) {
        #[cfg(feature = "web")]
        for piece in self.webs.pages.values() {
            piece
                .page
                .update(cx, |page, cx| page.set_window(window, cx));
        }
        let _ = (window, cx);
    }

    #[cfg(feature = "web")]
    fn hide_pages(&self, cx: &mut gpui_kit::App) {
        let hidden = self.webs.out_of_sight;
        for piece in self.webs.pages.values() {
            piece.page.update(cx, |page, cx| {
                page.set_hidden(hidden, cx);
                // shown again: drawn again, so a page the OS draws is placed again, cached
                // ancestors and all
                if !hidden {
                    cx.notify();
                }
            });
        }
    }
}

#[cfg(feature = "web")]
fn follow_the_app(cx: &gpui_kit::App) {
    ducktape_web::color_scheme(gpui_kit::component::Theme::global(cx).is_dark());
}

#[cfg(all(feature = "web", feature = "test-support"))]
impl ViewTree {
    pub fn pages_for_test(&self) -> Vec<Entity<ducktape_web::Page>> {
        self.webs
            .pages
            .values()
            .map(|piece| piece.page.clone())
            .collect()
    }
}

#[cfg(feature = "web")]
fn open(
    address: &str,
    on_state: Option<u32>,
    follows: bool,
    profile: std::path::PathBuf,
    path: AuthoredPath,
    window: &mut Window,
    cx: &mut Context<ViewTree>,
) -> Piece {
    serve_the_network();
    let held =
        std::cell::RefCell::new((address.to_owned(), crate::runtime::artifact::hold(address)));
    let page = cx.new(|cx| ducktape_web::Page::new(address, profile, window, cx));
    let route = std::rc::Rc::new(std::cell::Cell::new(on_state));
    let height = std::rc::Rc::new(std::cell::Cell::new(None));
    let answered = std::cell::Cell::new(false);
    let (heard, measured) = (route.clone(), height.clone());
    let state = cx.subscribe(
        &page,
        move |tree, _, state: &ducktape_web::PageState, cx| {
            let moved_on = held.borrow().0 != state.url;
            let lands_elsewhere = moved_on && !state.url.is_empty();
            if lands_elsewhere {
                *held.borrow_mut() = (
                    state.url.clone(),
                    crate::runtime::artifact::hold(&state.url),
                );
            }
            let resized = measured.replace(state.height) != state.height;
            let answer_moved = answered.replace(state.failed()) != state.failed();
            let redraws = resized || answer_moved;
            if redraws {
                tree.touch(&path, cx);
            }
            if let Some(handler) = heard.get() {
                let state = told(state);
                cx.emit(wire::Event::Web { handler, state });
            }
        },
    );
    let on_socket = std::rc::Rc::new(std::cell::Cell::new(None));
    let socket_route = on_socket.clone();
    let sockets = cx.subscribe(&page, move |_, _, heard: &ducktape_web::SocketHeard, cx| {
        let Some(handler) = socket_route.get() else {
            return;
        };
        let event = match &heard.heard {
            ducktape_web::Heard::Opened(url) => wire::SocketEvent::Opened { url: url.clone() },
            ducktape_web::Heard::Text(text) => wire::SocketEvent::Text(text.clone()),
            ducktape_web::Heard::Closed => wire::SocketEvent::Closed,
        };
        cx.emit(wire::Event::WebSocket {
            handler,
            socket: heard.socket,
            event,
            at_micros: host_clock_micros(rt::time::Instant::now()),
        });
    });
    let leave = cx.subscribe(&page, |_, _, leave: &ducktape_web::Leave, cx| {
        cx.emit(Opened(leave.0.clone()))
    });
    let follow = match follows {
        true => reloading(address, &page, cx),
        false => None,
    };
    Piece {
        page,
        on_state: route,
        on_socket,
        serves: Vec::new(),
        height,
        _state: state,
        _sockets: sockets,
        _leave: leave,
        _follow: follow,
    }
}

#[cfg(feature = "web")]
fn serve_the_network() {
    ducktape_web::serve(ducktape_web::Network {
        read: Box::new(|address, answer| {
            crate::runtime::artifact::spawn_read(address, move |read| {
                answer(ducktape_web::Served {
                    status: read.status,
                    mime: read.mime.to_owned(),
                    body: read.body,
                    location: read.location,
                })
            })
        }),
        serves: crate::runtime::artifact::serves,
    });
}

#[cfg(feature = "web")]
fn reloading<T: 'static>(
    address: &str,
    page: &Entity<ducktape_web::Page>,
    cx: &mut Context<T>,
) -> Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)> {
    use futures::StreamExt as _;
    let (following, mut changed) = crate::runtime::artifact::follow(address)?;
    let shown = page.downgrade();
    let reloads = cx.spawn(async move |_, cx| {
        while changed.next().await.is_some() {
            if shown.update(cx, |page, _| page.reload()).is_err() {
                return;
            }
        }
    });
    Some((following, reloads))
}

#[cfg(feature = "web")]
fn shows_its_page(unavailable: bool, state: &ducktape_web::PageState) -> bool {
    !unavailable && !state.failed()
}

fn ground(cx: &App) -> gpui_kit::Hsla {
    crate::theme::hsla(crate::theme::palette(cx).surface)
}

mod artifact_page;
mod card;
#[cfg(feature = "web")]
mod unconfined;
pub use artifact_page::ArtifactPage;
use card::artifact_card;
pub(super) use card::link_card;

fn opens_outside_the_app(url: &str, serves: &[String]) -> bool {
    serves.is_empty() & !url.starts_with("data:")
}

fn link_line(
    id: &wire::ElementIdWire,
    link: &str,
    author: Option<String>,
    cx: &mut Context<ViewTree>,
) -> AnyElement {
    let opened = link.to_owned();
    let line = div()
        .id(native_id(id))
        .control(gpui_kit::Role::Link, Words::as_is(link.to_owned()));
    let line = match author {
        Some(author) => line.accessibility_id(author),
        None => line,
    };
    crate::a11y::keyboard(
        line.w_full()
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .text_color(crate::theme::hsla(crate::theme::palette(cx).link))
            .on_mouse_down(MouseButton::Left, super::ripple::takes_presses(cx))
            .on_press(cx.listener(move |_, _: &gpui_kit::ClickEvent, _, cx| {
                cx.emit(Opened(opened.clone()))
            }))
            .child(link.to_owned()),
        crate::a11y::ink(cx),
    )
    .into_any_element()
}

fn shown_in_its_sheet(
    link: &str,
    sheet: Option<&dyn crate::contract::Artifacts>,
    serves: fn(&str) -> bool,
) -> bool {
    let Some(sheet) = sheet else {
        return false;
    };
    let served = serves(link);
    if served {
        sheet.show(link);
    }
    served
}

/// What a view hears of its page. The page writes its address and title
/// (`history.pushState`, `document.title`), so both are bounded as
/// `wire::WebState` says: the title cleaned as a `host.title` is, the
/// address whole or else its origin (one cut short is another address):
/// the origin when it is not plain ASCII without control characters, as a
/// canonical address is. Never empty while the page has a site: a
/// same-document `pushState` meets no `loadable`, and an empty address
/// would hide which site the page is.
#[cfg(feature = "web")]
fn told(state: &ducktape_web::PageState) -> wire::WebState {
    let url = &state.url;
    let plain = url.is_ascii() && !url.contains(char::is_control);
    wire::WebState {
        url: match plain {
            true => url.clone(),
            false => ducktape_web::origin(url).unwrap_or_default(),
        },
        title: crate::runtime::shown_title(&state.title),
        loading: state.loading,
        can_go_back: state.can_go_back,
        can_go_forward: state.can_go_forward,
        icon: state.icon_png.clone(),
        found: (state.found).map(|found| wire::Found {
            matches: found.matches,
            active: found.active,
        }),
    }
}

/// A program's own cookies and cache, `<cache>/web/<program>`: the program
/// of the seat this tree draws for, as its own network names it.
#[cfg(feature = "web")]
impl ViewTree {
    pub fn with_web_profile(mut self, network: &crate::runtime::Network, program: &str) -> Self {
        self.supplies.web_profile = Some(profile_of(network, program));
        self
    }
}

#[cfg(feature = "web")]
fn profile_of(network: &crate::runtime::Network, program: &str) -> std::path::PathBuf {
    let root = crate::backend::dirs().cache.join("web");
    crate::runtime::carried(network, &root, program)
}

#[cfg(not(feature = "web"))]
impl ViewTree {
    pub fn with_web_profile(self, _: &crate::runtime::Network, _: &str) -> Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "web"))]
    fn web(url: &str, serves: Vec<String>) -> wire::Node {
        wire::Node::Web {
            id: wire::ElementIdWire::Name("page".into()),
            url: url.into(),
            style: crate::render::plain_style(),
            revision: 0,
            commands: Vec::new(),
            on_state: None,
            serves,
            on_socket: None,
            retired_on_open: None,
        }
    }

    #[cfg(not(feature = "web"))]
    fn holder(children: Vec<wire::Node>) -> wire::Node {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("root".into())),
            style: crate::render::plain_style(),
            interactivity: Default::default(),
            children,
        })
    }

    /// What a page says of itself reaches its view bounded: a long or
    /// unprintable address as none, the title as a window title.
    #[cfg(feature = "web")]
    #[test]
    fn a_page_tells_its_view_a_bounded_state() {
        let page = |url: &str, title: &str| ducktape_web::PageState {
            url: url.into(),
            title: title.into(),
            loading: true,
            ..Default::default()
        };
        let state = told(&page(
            "https://example.com/a?b",
            "  Example\u{202e}\n page  ",
        ));
        assert_eq!(state.url, "https://example.com/a?b");
        assert_eq!(state.title, "Example page");
        assert!(state.loading);
        let long = format!("https://example.com/{}", "a".repeat(4096));
        assert_eq!(
            told(&page(&long, "")).url,
            long,
            "a long address is told whole"
        );
        // one that cannot be told whole is told as its site
        for url in ["https://example.com/\u{2028}", "https://example.com/\t"] {
            assert_eq!(told(&page(url, "")).url, "https://example.com/", "{url:?}");
        }
        let title = told(&page("", &"x".repeat(500))).title;
        assert_eq!(title.chars().count(), 500);
    }

    #[cfg(feature = "web")]
    #[test]
    fn an_artifact_draws_its_page_only_while_its_document_answered_200() {
        let state = |loaded| ducktape_web::PageState {
            loaded,
            ..Default::default()
        };
        for (loaded, shows) in [
            (None, true),
            (Some(ducktape_web::Loaded::Answered(200)), true),
            (Some(ducktape_web::Loaded::Answered(404)), false),
            (Some(ducktape_web::Loaded::Failed), false),
        ] {
            assert_eq!(shows_its_page(false, &state(loaded)), shows, "{loaded:?}");
        }
        assert!(
            !shows_its_page(true, &state(None)),
            "with no web view, no page"
        );
    }

    const PLAN: &str = "duck://duckpond-725bcad1/@ducktape-industries/files/shared/plan.html";
    const NOTES: &str = "duck://duckpond-725bcad1/files/shared/notes.html";

    #[test]
    fn an_artifact_link_opens_in_the_shells_sheet_only_where_one_serves_it() {
        #[derive(Default)]
        struct Sheet(std::sync::Mutex<Vec<String>>);
        impl crate::contract::Artifacts for Sheet {
            fn show(&self, address: &str) {
                self.0.lock().unwrap().push(address.to_owned());
            }
        }
        let sheet = Sheet::default();
        assert!(
            !shown_in_its_sheet(PLAN, None, |_| true),
            "with no sheet the link opens as any link"
        );
        assert!(
            !shown_in_its_sheet(PLAN, Some(&sheet), |link| link == NOTES),
            "an address no read serves opens as a link"
        );
        assert!(
            sheet.0.lock().unwrap().is_empty(),
            "an address no read serves opens no sheet"
        );
        assert!(shown_in_its_sheet(NOTES, Some(&sheet), |link| link == NOTES));
        assert_eq!(*sheet.0.lock().unwrap(), [NOTES]);
    }

    #[cfg(not(feature = "web"))]
    fn artifact() -> wire::Node {
        wire::Node::Artifact {
            id: wire::ElementIdWire::Name("plan".into()),
            link: PLAN.into(),
            style: crate::render::plain_style(),
            open: false,
        }
    }

    #[cfg(not(feature = "web"))]
    #[gpui_kit::test]
    fn without_the_web_view_a_key_opens_a_card_and_a_link_and_no_page_of_the_app(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::px;
        cx.update(gpui_kit::init);
        let site = "https://example.com";
        let its_view_serves = vec!["wss://canvas.example/".to_owned()];
        for (node, opens) in [
            (artifact(), Some(PLAN)),
            (web(site, Vec::new()), Some(site)),
            (web(site, its_view_serves), None),
            (web("data:text/html;base64,PGh0bWw+", Vec::new()), None),
        ] {
            let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
                ViewTree::new(holder(vec![node]))
            });
            let tree = window.root(cx).unwrap();
            let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
            let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let _opened = native.update(|_, cx| {
                let heard = heard.clone();
                cx.subscribe(&tree, move |_, opened: &Opened, _| {
                    heard.borrow_mut().push(opened.0.clone())
                })
            });
            let focused = native.update(|window, cx| {
                crate::render::draw_frame(window, cx);
                window.focus_next(cx);
                crate::render::draw_frame(window, cx);
                window.focused(cx).is_some()
            });
            assert!(focused | opens.is_none(), "Tab reaches {opens:?}");
            let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
            native.simulate_event(gpui_kit::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            native.simulate_event(gpui_kit::KeyUpEvent { keystroke });
            assert_eq!(heard.borrow().as_slice(), opens.as_slice());
        }
    }

    #[cfg(feature = "web")]
    #[test]
    fn an_artifact_keeps_its_page_while_its_link_holds_and_a_web_piece_while_its_node_does() {
        let artifact = |link: &str| wire::Node::Artifact {
            id: wire::ElementIdWire::Name("plan".into()),
            link: link.into(),
            style: crate::render::plain_style(),
            open: false,
        };
        let web = |url: &str| wire::Node::Web {
            id: wire::ElementIdWire::Name("page".into()),
            url: url.into(),
            style: crate::render::plain_style(),
            revision: 0,
            commands: Vec::new(),
            on_state: None,
            serves: Vec::new(),
            on_socket: None,
            retired_on_open: None,
        };
        let other = "duck://duckpond-725bcad1/@ducktape-industries/files/shared/other.html";
        assert_eq!(
            placed::opens(&artifact(PLAN)),
            placed::opens(&artifact(PLAN))
        );
        assert_ne!(
            placed::opens(&artifact(PLAN)),
            placed::opens(&artifact(other))
        );
        assert_eq!(
            placed::opens(&web("https://example.com")),
            placed::opens(&web("https://example.org"))
        );
        assert_eq!(placed::opens(&wire::Node::Space), None);
    }

    #[cfg(feature = "web")]
    #[gpui_kit::test]
    fn a_page_not_made_yet_is_held_the_commands_of_frames_nobody_drew(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let page = |revision, commands| wire::Node::Web {
            id: wire::ElementIdWire::Name("page".into()),
            url: "https://example.com".into(),
            style: crate::render::plain_style(),
            revision,
            commands,
            on_state: None,
            serves: vec!["wss://canvas.example/".into()],
            on_socket: Some(1),
            retired_on_open: None,
        };
        let sent = wire::WebCommand::SocketSend {
            socket: 1,
            text: "show".into(),
        };
        cx.update(gpui_kit::init);
        let accepted = page(1, vec![wire::WebCommand::SocketAccept(1)]);
        let tree = cx.new(|_| ViewTree::new(accepted));
        for frame in [page(2, vec![sent.clone()]), page(2, Vec::new())] {
            tree.update(cx, |tree, cx| tree.replace(frame, &[], cx));
        }
        let path = vec![wire::ElementIdWire::Name("page".into())];
        let held = tree.update(cx, |tree, _| tree.webs.commands.take(&path));
        assert_eq!(held, [wire::WebCommand::SocketAccept(1), sent]);
    }
}
