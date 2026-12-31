//! The web pieces (`wire::Node::Web`, `Node::Artifact`) on this host. With feature `web` a piece is a
//! `ducktape_web::Page`, kept from the frame that first has it to the one that no longer does; without it
//! its address is a link, or a line says that the page shows only in the app. An artifact's page is as tall
//! as what it holds, or takes the room its style gives it a share of and scrolls by itself; where the host
//! draws no page, the shell frames one that takes its room (`framed_page`), and any other is a card. A card
//! opens its link, or, for a blob, which no view opens, its page where it stands.

use super::*;
use crate::a11y::Control as _;
use crate::haptics::Pressed as _;
use crate::locale::{Tongue, Words};
#[cfg(feature = "web")]
use crate::runtime::revised::Revised;
use gpui_kit::prelude::FluentBuilder as _;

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

/// A press that opened `link` by the tree itself, which its view hears nothing of, and the keys held at it.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub link: String,
    pub held: crate::runtime::Holding,
}

impl EventEmitter<Opened> for ViewTree {}

impl Opened {
    pub(super) fn holding(link: String, held: gpui_kit::Modifiers) -> Self {
        Self {
            link,
            held: super::commands::holding(held),
        }
    }
}

/// The pages of a tree's web pieces, by authored path: those the host draws, and those its shell frames;
/// and the cards a press opened where they stand.
#[derive(Default)]
pub(super) struct Pages {
    #[cfg(feature = "web")]
    pages: HashMap<Key, Piece>,
    #[cfg(feature = "web")]
    commands: Revised<wire::WebCommand>,
    framed: HashMap<Key, Entity<framed_page::FramedPage>>,
    unfolded: std::collections::HashSet<Key>,
    out_of_sight: bool,
}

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
        self.framed
            .retain(|(path, opens), _| placed.has(path, opens));
        self.unfolded
            .retain(|(path, opens)| placed.has(path, opens));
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
                    .children(self.mark_page())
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
            true => say!(t, this_cant_be_shown_on),
            false => say!(t, this_cant_be_shown_in),
        };
        self.said_in_a_pages_place(id, said)
            .refine_style(&self.style(style))
            .flex()
            .items_center()
            .justify_center()
            .p(px(design::spacing::BLOCK as f32))
            .text_center()
            .text_color(crate::theme::hsla(crate::theme::palette(cx).muted))
            .children(self.mark_page())
            .into_any_element()
    }

    fn unopened(&self, id: &wire::ElementIdWire, cx: &App) -> gpui_kit::Stateful<Div> {
        let said = say!(Tongue::of(cx), this_page_could_not_be);
        self.said_in_a_pages_place(id, said)
            .size_full()
            .bg(ground(cx))
            .flex()
            .items_center()
            .justify_center()
            .text_color(crate::theme::hsla(crate::theme::palette(cx).muted))
    }

    /// What stands where a page would, drawn there and read out there.
    fn said_in_a_pages_place(
        &self,
        id: &wire::ElementIdWire,
        said: Words,
    ) -> gpui_kit::Stateful<Div> {
        let place = crate::a11y::read_as(div().id(native_id(id)), said.clone());
        self.named(place).child(said)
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
        let key = (
            self.authored_path.clone(),
            placed::opens(node).expect("a web piece"),
        );
        let open = *open || self.webs.unfolded.contains(&key);
        let style = self.style(*style);
        let share = share_of_its_room(&style);
        let content = div()
            .refine_style(&style)
            .flex()
            .flex_col()
            .items_start()
            .min_w_0()
            .when_some(share, |content, share| content.h(gpui_kit::relative(share)));
        if let Some(page) = share.and_then(|_| self.framed(link, open, &key, cx)) {
            return content.child(page).into_any_element();
        }
        #[cfg(feature = "web")]
        {
            let served = crate::runtime::artifact::serves(link) && ducktape_web::loads(link);
            let piece = match open && served {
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
                    let page = unconfined::beside(page, cx);
                    if share.is_some() {
                        let page = div().size_full().bg(ground(cx)).child(page);
                        return content.child(page).into_any_element();
                    }
                    let palette = crate::theme::palette(cx);
                    let frame = div()
                        .w_full()
                        .overflow_hidden()
                        .border_1()
                        .border_color(crate::theme::hsla(palette.border))
                        .rounded(px(design::radius::CARD as f32))
                        .bg(crate::theme::hsla(palette.surface))
                        .child(div().w_full().h(height).child(page));
                    return content.child(frame).into_any_element();
                }
            }
        }
        let _ = window;
        let its_card_opens_nothing = crate::contract::os().artifacts().is_none()
            && (share.is_some() || crate::runtime::artifact::is_a_blob(link));
        let shows_nowhere_else = open && its_card_opens_nothing;
        if shows_nowhere_else {
            return content.child(self.unopened(id, cx)).into_any_element();
        }
        let author = self.author_of(&native_id(id));
        let card = artifact_card(id, link, author, self.flows, key, cx);
        content.child(card).into_any_element()
    }

    /// Opens the page of a card nothing else opens, where the card stands.
    fn unfold(&mut self, key: Key, cx: &mut Context<Self>) {
        self.touch(&key.0, cx);
        self.webs.unfolded.insert(key);
    }

    /// The page the shell frames for an artifact that takes its room.
    fn framed(
        &mut self,
        link: &str,
        open: bool,
        key: &Key,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let frames = crate::contract::os().artifact_frames()?;
        let served = open && crate::runtime::artifact::serves(link);
        if !served {
            return None;
        }
        let page = match self.webs.framed.get(key) {
            Some(page) => page.clone(),
            None => {
                let page = framed_page::FramedPage::open(link, frames, cx);
                self.webs.framed.insert(key.clone(), page.clone());
                self.hide_framed(cx);
                page
            }
        };
        let room = div().size_full().bg(ground(cx)).child(page);
        Some(room.into_any_element())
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
            let supplies = &self.supplies;
            let piece = open(address, on_state, follows, supplies, path, window, cx)?;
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
        if self.webs.out_of_sight == in_sight {
            self.webs.out_of_sight = !in_sight;
            #[cfg(feature = "web")]
            self.hide_pages(cx);
            self.hide_framed(cx);
        }
    }

    /// A page the shell frames lies above all the app draws, so it is out of sight while a layer of the view lies
    /// over it.
    pub(super) fn hide_framed(&self, cx: &mut gpui_kit::App) {
        if self.webs.framed.is_empty() {
            return;
        }
        let on_top = self.index.on_top(&self.tree, index::Kind::Layer);
        for ((path, _), page) in &self.webs.framed {
            let is_under = self.tree.at(path).zip(on_top.as_ref());
            let is_under = is_under.is_some_and(|(at, on_top)| !at.starts_with(on_top));
            let is_hidden = self.webs.out_of_sight | is_under;
            page.update(cx, |page, _| page.set_hidden(is_hidden));
        }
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
    supplies: &supplies::Supplies,
    path: AuthoredPath,
    window: &mut Window,
    cx: &mut Context<ViewTree>,
) -> Option<Piece> {
    let profile = supplies.web_profile.clone()?;
    let asks = asks_the_person(supplies.asker.clone());
    serve_the_network();
    let held =
        std::cell::RefCell::new((address.to_owned(), crate::runtime::artifact::hold(address)));
    let page = cx.new(|cx| ducktape_web::Page::new(address, profile, asks, window, cx));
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
        cx.emit(Opened::holding(leave.0.clone(), Default::default()))
    });
    let follow = match follows {
        true => reloading(address, &page, cx),
        false => None,
    };
    Some(Piece {
        page,
        on_state: route,
        on_socket,
        serves: Vec::new(),
        height,
        _state: state,
        _sockets: sockets,
        _leave: leave,
        _follow: follow,
    })
}

#[cfg(feature = "web")]
fn asks_the_person(asker: Option<crate::runtime::devices::Asker>) -> ducktape_web::AsksThePerson {
    use futures::FutureExt as _;
    std::rc::Rc::new(move |wish| {
        let asker = asker.clone();
        async move {
            let (uses, shows_the_screen) = (&wish.uses, wish.shows_the_screen);
            let asker = asker?;
            match &wish.asking {
                ducktape_web::Asking::Site(site) => {
                    asker.ask_for_site(site, uses, shows_the_screen).await
                }
                ducktape_web::Asking::Document(address) => {
                    asker
                        .ask_for_document(address, uses, shows_the_screen)
                        .await
                }
            }
        }
        .boxed_local()
    })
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

mod card;
mod framed_page;
#[cfg(feature = "web")]
mod unconfined;
use card::artifact_card;
pub(super) use card::link_card;

/// What share of its room's height a piece takes, where its style says one.
fn share_of_its_room(style: &gpui_kit::StyleRefinement) -> Option<f32> {
    use gpui_kit::{DefiniteLength, Length};
    let share = |height: Option<Length>| match height? {
        Length::Definite(DefiniteLength::Fraction(share)) => Some(share),
        _ => None,
    };
    share(style.size.height).or_else(|| share(style.min_size.height))
}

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
            .on_press(cx.listener(move |_, press: &gpui_kit::ClickEvent, _, cx| {
                cx.emit(Opened::holding(opened.clone(), press.modifiers()))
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
            (web(DOCUMENT, Vec::new()), None),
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
                    heard.borrow_mut().push(opened.link.clone())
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

    const DOCUMENT: &str = "data:text/html;base64,PGh0bWw+";

    #[gpui_kit::test]
    fn what_stands_in_a_pages_place_is_read_out(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::px;
        cx.update(gpui_kit::init);
        let not_shown = match cfg!(feature = "web") {
            true => "This can't be shown on this device.",
            false => "This can't be shown in a browser. Open it in the ducktape app.",
        };
        for (piece, said) in [
            (web(DOCUMENT, Vec::new()), not_shown),
            (page_of(div().size_full()), "This page could not be opened."),
        ] {
            let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
                ViewTree::new(holder(vec![piece]))
            });
            let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
            native.update(|window, _| window.simulate_a11y());
            native.run_until_parked();
            let read = native.update(|window, cx| {
                crate::render::draw_frame(window, cx);
                let tree = window.sent_a11y_tree().expect("a tree");
                let labels = (tree.nodes.iter())
                    .filter(|(_, node)| node.role() == gpui_kit::Role::Label)
                    .filter_map(|(_, node)| node.value().map(str::to_owned));
                labels.collect::<Vec<_>>()
            });
            assert_eq!(read, [said]);
        }
    }

    #[gpui_kit::test]
    fn a_finger_dragged_on_a_web_page_is_the_pages_while_it_is_drawn(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::px;
        crate::contract::testing::touch_first_for_test(true);
        cx.update(gpui_kit::init);
        let mut page = web(DOCUMENT, Vec::new());
        if let wire::Node::Web { style, .. } = &mut page {
            *style = crate::render::test_style(div().w(px(200.)).h(px(100.)).style().clone());
        }
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(holder(vec![page]))
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let mut taken = |at: [f32; 2]| {
            native.update(|window, cx| {
                crate::render::draw_frame(window, cx);
                let drags = tree.read(cx).sideways(window, cx);
                let at = gpui_kit::point(px(at[0]), px(at[1]));
                [-20., 20.].map(|moving| drags.iter().any(|drag| drag.takes(at, px(moving))))
            })
        };
        assert_eq!(taken([100., 50.]), [true, true], "on the page");
        assert_eq!(taken([300., 50.]), [false, false], "beside it");
        native
            .update(|_, cx| tree.update(cx, |tree, cx| tree.replace(holder(Vec::new()), &[], cx)));
        let left = native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            tree.read(cx).sideways(window, cx)
        });
        assert!(left.is_empty(), "what is gone still takes the drag");
        crate::contract::testing::touch_first_for_test(false);
    }

    const PAGE: &str = "duck://testnet-0a1b2c3d/blobs/\
        000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

    fn page_of(style: gpui_kit::Div) -> wire::Node {
        artifact_of(style, true)
    }

    fn artifact_of(style: gpui_kit::Div, open: bool) -> wire::Node {
        let mut style = style;
        wire::Node::Artifact {
            id: wire::ElementIdWire::Name("page".into()),
            link: PAGE.into(),
            style: crate::render::test_style(gpui_kit::Styled::style(&mut style).clone()),
            open,
        }
    }

    fn over_the_rest(child: wire::Node) -> wire::Node {
        wire::Node::Deferred {
            priority: 1,
            content: Box::new(wire::Node::Anchored {
                anchor: wire::Anchor::TopLeft,
                fit: wire::AnchoredFitMode::SnapToWindow,
                position: Some([0., 0.]),
                position_mode: wire::AnchoredPositionMode::Window,
                offset: None,
                children: vec![child],
            }),
        }
    }

    #[gpui_kit::test]
    fn a_framed_page_lies_over_the_room_it_takes_and_out_of_sight_under_a_layer(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::px;
        let frames = crate::contract::testing::TestFrames::kept();
        cx.update(gpui_kit::init);
        let room = |children: Vec<wire::Node>| {
            let mut node = holder(children);
            if let wire::Node::Container(node) = &mut node {
                node.style = crate::render::test_style(div().size_full().style().clone());
            }
            node
        };
        let page = || page_of(div().w_full().min_h_full());
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(room(vec![page()]))
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let mut lies = |node: Option<wire::Node>| {
            native.update(|window, cx| {
                if let Some(node) = node {
                    tree.update(cx, |tree, cx| tree.replace(node, &[], cx));
                }
                crate::render::draw_frame(window, cx);
            });
            native.run_until_parked();
            let (address, at) = frames.last().expect("a frame of the shell's");
            assert_eq!(address, PAGE);
            at.map(|at| at.bounds)
        };
        let whole = Some([0., 0., 400., 300.]);
        assert_eq!(lies(None), whole);
        let menu = over_the_rest(holder(Vec::new()));
        assert_eq!(
            lies(Some(room(vec![page(), menu]))),
            None,
            "it hid the menu"
        );
        assert_eq!(lies(Some(room(vec![page()]))), whole);
        let closed = || artifact_of(div().w_full().min_h_full(), false);
        assert_eq!(
            lies(Some(room(vec![closed()]))),
            None,
            "it stayed over the card"
        );
        let menu = over_the_rest(holder(Vec::new()));
        assert_eq!(lies(Some(room(vec![closed(), menu]))), None);
        assert_eq!(
            lies(Some(room(vec![closed()]))),
            None,
            "it came back as the menu went"
        );
        assert_eq!(lies(Some(room(vec![page()]))), whole);
        assert_eq!(
            lies(Some(room(vec![page_of(div().w_full())]))),
            None,
            "it takes no room"
        );
        assert_eq!(lies(Some(room(vec![page()]))), whole);
        let sized = page_of(div().w(px(200.)).h_full());
        let mut dialog = holder(vec![sized]);
        if let wire::Node::Container(node) = &mut dialog {
            node.style = crate::render::test_style(div().h(px(120.)).style().clone());
        }
        let in_a_layer = lies(Some(room(vec![over_the_rest(dialog)])));
        assert_eq!(in_a_layer, Some([0., 0., 200., 120.]));
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.set_web_in_sight(false, cx)));
        assert_eq!(frames.last().unwrap().1, None);
    }

    #[gpui_kit::test]
    fn a_card_no_view_opens_opens_its_page_where_it_stands(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::px;
        let frames = crate::contract::testing::TestFrames::kept();
        cx.update(gpui_kit::init);
        let closed = artifact_of(div().w_full().min_h_full(), false);
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(closed)
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let _opened = native.update(|_, cx| {
            let heard = heard.clone();
            cx.subscribe(&tree, move |_, opened: &Opened, _| {
                heard.borrow_mut().push(opened.link.clone())
            })
        });
        native.update(crate::render::draw_frame);
        assert!(frames.last().is_none(), "a card until it is pressed");
        native.simulate_click(gpui_kit::point(px(20.), px(20.)), Default::default());
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        assert!(heard.borrow().is_empty(), "a link no view opens");
        let (address, at) = frames.last().expect("its page");
        assert_eq!(address, PAGE);
        assert!(at.is_some());
    }

    #[gpui_kit::test]
    fn a_page_that_takes_no_room_is_not_framed(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::px;
        let frames = crate::contract::testing::TestFrames::kept();
        cx.update(gpui_kit::init);
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(holder(vec![page_of(div().w_full())]))
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        assert!(
            frames.last().is_none(),
            "a frame nobody can scroll to its foot"
        );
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
