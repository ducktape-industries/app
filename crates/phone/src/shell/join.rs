//! Joining a network over the host's own steps: its link or a node's address, then with no account on this phone's key a new
//! account by name or by passkey (where passkeys work), or this phone added by a code or a passkey. On a
//! network the address screen is Add a network, a sheet over the Settings tab.

use super::about;
use super::field::{Field, Under};
use super::look::{self, Labelled as _, Palette, Spoken as _};
use super::network;
use super::row::{self, Row};
use ducktape_host::a11y::{self, Control as _, Patch};
use ducktape_host::backend::{READS_ACCESS, has_address};
use ducktape_host::contract::Keyboard;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::motion::loading_circle;
use ducktape_host::render::detent;
use ducktape_host::session::{
    AccountStep, KnownNetwork, Linking, OPENED_BY, Screen, SessionState, Shared, Typed, Uninvited,
};
use ducktape_host::soft_keyboard;
use ducktape_host::text_input::TextInput;
use gpui_kit::accesskit::Live;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Autocapitalize, Context, Div, Entity, EventEmitter,
    Focusable as _, FontWeight, HighlightStyle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledText, Subscription, TextInputConfiguration,
    Window, div, px, svg,
};

mod first;
mod recovery;

use first::Page;

/// What the join shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Join a network: its link or a node's address, and the nodes reached before.
    Node,
    /// The account step: a name for a new account, or the way to the code.
    Name,
    /// This phone's code, waiting for a device on the account.
    Code,
    /// A recovery key's words typed, to add this device.
    Recover,
    /// Backing the account up: why, then a new recovery key's words, once.
    Phrase,
}

/// The join step `screen` shows on a phone; `None` for the desk. The
/// desktop's own step (the layout question, which a phone's one layout
/// never asks) never comes up on a phone and draws as the address; the
/// passkey's as the name, which says it is waiting.
pub fn step(screen: Screen) -> Option<Step> {
    match screen {
        Screen::Desk => None,
        Screen::Account {
            step: AccountStep::Link,
        } => Some(Step::Code),
        Screen::Account { .. } => Some(Step::Name),
        Screen::Recover { .. } => Some(Step::Recover),
        Screen::Phrase => Some(Step::Phrase),
        Screen::Connect | Screen::Unlock { .. } | Screen::Founding | Screen::Layout => {
            Some(Step::Node)
        }
    }
}

const PASSKEY_WAITING: Phrase = crate::sentences::your_browser_asks_for_your;

pub(super) fn reaching(host: &str, t: Tongue) -> Words {
    say!(t, reaching_host, host)
}

const NAME_IT: Phrase = crate::sentences::name_new_account;
const ADD_A_DEVICE: Phrase = crate::sentences::add_device;
pub(super) const SCAN: Phrase = crate::sentences::scan_qr_code;

pub(super) fn host_of(origin: &str) -> &str {
    origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .unwrap_or(origin)
}

/// Add a network asked for the node in hand: there is no other to reach, and the screen goes back where the reader was.
pub struct Stayed;

pub(super) struct Scans;

/// The × beside a network in Recent: whether to forget it is asked first, by its `network::key`.
pub(super) struct Forgets(pub(super) &'static str);

/// The join's screens.
pub struct Join {
    shared: Shared,
    page: Page,
    pub(super) node: Entity<InputState>,
    pub(super) refused: Option<Phrase>,
    name: Entity<InputState>,
    node_keys: Entity<TextInput<InputMode>>,
    name_keys: Entity<TextInput<InputMode>>,
    pub(super) scroll: ScrollHandle,
    opened_from_the_app: bool,
    /// The address form was drawn since this step began: a node given there is reached with it on screen.
    form: bool,
    recovery: recovery::Fields,
    _subscriptions: Vec<Subscription>,
}

impl Join {
    /// The join over the host's entities, its address field in `window`.
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let last = shared
            .known
            .read(cx)
            .get()
            .recent()
            .into_iter()
            .next()
            .filter(|entry| has_address(&entry.url))
            .map(|entry| entry.url);
        let node = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(OPENED_BY.example.said(Tongue::of(cx)))
                .default_value(last.clone().unwrap_or_default())
        });
        let named = NAME_IT.said(Tongue::of(cx));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(named));
        let node_keys = TextInput::new(&node, TextInputConfiguration::default(), cx);
        let name_keys = TextInput::new(&name, name_keyboard(), cx);
        let subscriptions = vec![
            cx.subscribe_in(&cx.entity(), window, |this, _, page: &Page, window, cx| {
                this.change_page(*page, window, cx);
            }),
            cx.subscribe_in(
                &node,
                window,
                |this, node, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let typed = node.read(cx).value().to_string();
                        this.refused = None;
                        this.shared
                            .session
                            .update(cx, |session, cx| session.set_endpoint(typed, cx));
                    }
                    InputEvent::PressEnter { .. } => this.submit(cx),
                    InputEvent::Focus => {
                        soft_keyboard::raise(node.entity_id(), url_keyboard(), window)
                    }
                    InputEvent::Blur => soft_keyboard::let_go(node.entity_id(), window, cx),
                },
            ),
            cx.subscribe_in(
                &name,
                window,
                |this, name, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this
                        .shared
                        .account
                        .update(cx, |account, cx| account.clear_error(cx)),
                    InputEvent::PressEnter { .. } => this.create_entered(cx),
                    InputEvent::Focus => {
                        soft_keyboard::raise(name.entity_id(), Keyboard::default(), window)
                    }
                    InputEvent::Blur => soft_keyboard::let_go(name.entity_id(), window, cx),
                },
            ),
            cx.observe_in(&shared.screen, window, |this, _, window, cx| {
                this.screen_moved(window, cx)
            }),
            cx.observe_in(&shared.account, window, |this, _, window, cx| {
                this.account_moved(window, cx)
            }),
            cx.observe(&shared.session, |_, _, cx| cx.notify()),
        ];
        let mut join = Self {
            shared,
            page: Page::Welcome,
            node,
            refused: None,
            name,
            node_keys,
            name_keys,
            scroll: ScrollHandle::new(),
            opened_from_the_app: false,
            form: false,
            recovery: recovery::Fields::new(window, cx),
            _subscriptions: subscriptions,
        };
        join.screen_moved(window, cx);
        join.takes_the_keys(window, cx);
        join
    }

    /// Only a browser asks for the address first. On a phone the keyboard would cover the choices.
    pub(super) fn takes_the_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        if READS_ACCESS {
            return;
        }
        let nothing_typed = self.node.read(cx).value().is_empty();
        let asked_for = (self.shown(cx) == Some(Step::Node)) & self.reached(cx).is_none();
        if nothing_typed & asked_for {
            self.node.update(cx, |node, cx| node.focus(window, cx));
        }
    }

    fn connect_button(&self, busy: bool, cx: &App) -> Stands {
        if busy {
            return Stands::Busy;
        }
        let empty = self.node.read(cx).value().trim().is_empty();
        match self.page {
            Page::Computer => Stands::Off,
            Page::Invite if empty => Stands::Off,
            _ => Stands::Ready,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.connect_button(self.reached(cx).is_some(), cx) == Stands::Ready {
            self.go(cx);
        }
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        let typed = self.node.read(cx).value().trim().to_owned();
        let session = self.shared.session.clone();
        session.update(cx, |session, cx| session.set_endpoint(typed, cx));
        if !self.switching(cx) {
            return session.update(cx, |session, cx| session.submit(cx));
        }
        match session.update(cx, |session, cx| session.typed(cx)) {
            Some(typed) => self.switch_to(typed, cx),
            None => {
                self.refused = Some(session.read(cx).get().endpoint_error.clone());
                cx.notify();
            }
        }
    }

    fn switching(&self, cx: &App) -> bool {
        self.shown(cx).is_none()
    }

    /// The address screen as it first opens: nothing typed or refused, scrolled to its top (the
    /// handle outlives the sheet, and the join's own screen shares it).
    pub(super) fn start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_for(Page::Welcome, window, cx);
    }

    fn clear_for(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.refused = None;
        self.set_page(page, window, cx);
        self.node
            .update(cx, |node, cx| node.set_value("", window, cx));
        self.shared
            .session
            .update(cx, |session, cx| session.set_endpoint(String::new(), cx));
        cx.notify();
    }

    /// Add a network opened: the screen started over, the keys in its field.
    pub fn open_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_over(window, cx);
        self.node.update(cx, |node, cx| node.focus(window, cx));
    }

    pub(super) fn bring(&mut self, access: &str, window: &mut Window, cx: &mut Context<Self>) {
        let leave = match self.shown(cx) {
            None => false,
            Some(Step::Node) => self.reached(cx).is_some(),
            Some(_) => true,
        };
        if leave {
            self.leave(cx);
        }
        window.blur(cx);
        self.start_over(window, cx);
        self.node
            .update(cx, |node, cx| node.set_value(access.to_owned(), window, cx));
        self.go(cx);
    }

    /// The phone is at the node in hand already, whether that answers or not: its network says how far it has come,
    /// and the form is for another one alone.
    fn switch_to(&mut self, typed: Typed, cx: &mut Context<Self>) {
        self.refused = None;
        let session = self.shared.session.clone();
        let stays = session.update(cx, |session, cx| {
            let asks = session.switch_typed(typed, cx);
            !asks | session.get().asks_the_one_in_hand()
        });
        match stays {
            true => cx.emit(Stayed),
            false => session.update(cx, |session, cx| session.waits_for_its_way(true, cx)),
        }
        cx.notify();
    }

    /// The switch did not land: the host's words, under the field.
    pub fn switch_failed(&mut self, said: Phrase, cx: &mut Context<Self>) {
        self.refused = Some(said);
        cx.notify();
    }

    fn shown(&self, cx: &App) -> Option<Step> {
        step(*self.shared.screen.read(cx).get())
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.recovery_back(cx) {
            return;
        }
        if self.shown(cx) != Some(Step::Code) {
            return match self.opened_from_the_app {
                true => (self.shared.account).update(cx, |account, cx| account.create_later(cx)),
                false => self.leave(cx),
            };
        }
        self.shared
            .account
            .update(cx, |account, cx| account.link_cancel(cx));
        cx.notify();
    }

    /// The ways to an account, for a key that has none on the network in hand.
    pub fn open_from_the_app(&mut self, cx: &mut Context<Self>) {
        self.opened_from_the_app = true;
        (self.shared.account).update(cx, |account, cx| account.create_account(cx));
    }

    /// The network is left (the name step's Back, a reach's Cancel), and
    /// with it any wait; the address screen comes back, the node in Recent.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.shared
            .session
            .update(cx, |session, cx| session.disconnect(cx));
    }

    fn new_code(&mut self, cx: &mut Context<Self>) {
        self.shared
            .account
            .update(cx, |account, cx| account.link_again(cx));
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        self.shared
            .account
            .update(cx, |account, cx| account.create_submit(name, cx));
    }

    fn create_entered(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        self.shared
            .account
            .update(cx, |account, cx| account.create_entered(name, cx));
    }

    fn passkey_create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        self.shared
            .account
            .update(cx, |account, cx| account.passkey_create(name, cx));
    }

    fn passkey_sign_in(&mut self, cx: &mut Context<Self>) {
        self.shared
            .account
            .update(cx, |account, cx| account.passkey_sign_in(cx));
    }

    fn passkey_cancel(&mut self, cx: &mut Context<Self>) {
        self.shared
            .account
            .update(cx, |account, cx| account.passkey_cancel(cx));
    }

    fn add_phone(&mut self, cx: &mut Context<Self>) {
        self.shared.account.update(cx, |account, cx| {
            if !account.get().busy {
                account.link_start(cx);
            }
        });
    }

    fn screen_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name_is_kept = matches!(
            step(*self.shared.screen.read(cx).get()),
            Some(Step::Name | Step::Code)
        );
        let name_was_left = !name_is_kept && !self.name.read(cx).value().is_empty();
        if name_was_left {
            self.name
                .update(cx, |name, cx| name.set_value("", window, cx));
        }
        let shown = self.shown(cx);
        if matches!(shown, None | Some(Step::Node)) {
            self.opened_from_the_app = false;
        }
        if shown != Some(Step::Node) {
            self.form = false;
            if self.page != Page::Welcome {
                self.set_page(Page::Welcome, window, cx);
                self.node
                    .update(cx, |node, cx| node.set_value("", window, cx));
            }
        }
        for (field, on) in [(&self.node, Step::Node), (&self.name, Step::Name)] {
            if shown != Some(on) && field.read(cx).focus_handle(cx).is_focused(window) {
                window.blur(cx);
                soft_keyboard::lower(window);
            }
        }
        self.recovery_moved(window, cx);
        cx.notify();
    }

    fn account_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recovery_moved(window, cx);
        cx.notify();
    }

    fn unlocking(&self, cx: &App) -> bool {
        matches!(self.shared.screen.read(cx).get(), Screen::Unlock { .. })
    }

    fn link_has_ended(&self, cx: &App) -> bool {
        self.unlocking(cx) & self.shared.account.read(cx).get().reads_only
    }

    /// Why the address step got nowhere, as its field says it.
    fn problem(&self, cx: &App) -> Option<Phrase> {
        let session = self.shared.session.read(cx).get();
        let account = self.shared.account.read(cx).get();
        match self.switching(cx) {
            true => Some(session.unreached.clone())
                .filter(|said| !said.is_empty())
                .or_else(|| self.refused.clone()),
            false => [&session.endpoint_error, &session.unreached, &session.error]
                .into_iter()
                .chain(self.unlocking(cx).then_some(&account.error))
                .chain(account.unsaid().filter(|_| self.unlocking(cx)))
                .find(|said| !said.is_empty())
                .cloned(),
        }
    }

    /// The node being reached, as this phone names it.
    fn reached(&self, cx: &App) -> Option<String> {
        let session = self.shared.session.read(cx).get();
        let known = self.shared.known.read(cx).get();
        let node = match session.connecting {
            true => &session.reaching,
            false if self.unlocking(cx) & self.problem(cx).is_none() => &session.connected_rpc,
            false => return None,
        };
        Some(host_of(&known.named(node).said(Tongue::of(cx))).to_owned())
    }

    /// The node reached with no address asked for: the one this phone opens with, or a link's. Its
    /// wait stands alone, for a form drawn meanwhile would ask for what is known and go again.
    fn reached_unasked(&self, cx: &App) -> Option<String> {
        let nothing_to_say = self.problem(cx).is_none();
        self.reached(cx).filter(|_| nothing_to_say & !self.form)
    }

    fn reaching_step(&self, host: &str, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let said = reaching(host, Tongue::of(cx));
        let words = palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .text_center()
            .heads("join/reaching", 1, said)
            .debug_selector(|| "join/reaching".to_owned());
        div()
            .flex_grow(1.)
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(look::GUTTER))
            .child(div().flex_1())
            .child(loading_circle(px(look::ICON_HIT), palette.muted()))
            .child(
                div()
                    .flex_1()
                    .pt(px(look::gap::LG))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(look::gap::SM))
                    .child(words)
                    .child(self.stops_reaching(palette, cx)),
            )
    }

    fn ended_step(&self, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let network = &self.shared.session.read(cx).get().network;
        let [title, said] = ducktape_host::session::link_ended(network, Tongue::of(cx));
        let title = palette
            .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
            .text_center()
            .heads("join/link-ended", 1, title)
            .debug_selector(|| "join/link-ended".to_owned());
        let said = palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .text_center()
            .says("join/link-ended/next", said);
        let again = button(
            "join/link-ended/again",
            say!(Tongue::of(cx), try_again),
            Kind::Small,
            None,
            false,
            palette,
        )
        .on_press(|_, _, _| _ = ducktape_host::contract::os().starts_over());
        div()
            .flex_grow(1.)
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(look::gap::SM))
            .px(px(look::GUTTER))
            .child(title)
            .child(said)
            .child(again)
    }

    fn stops_reaching(&self, palette: Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = Tongue::of(cx);
        button(
            "join/cancel",
            say!(t, cancel),
            Kind::Quiet,
            None,
            false,
            palette,
        )
        .on_press(cx.listener(|this, _, _, cx| this.leave(cx)))
    }

    fn verification(
        &self,
        verified: bool,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let typed = self.node.read(cx).value();
        let at_a_node = !ducktape_host::backend::opens_as_written(&typed)
            && noded_client::endpoint::endpoint_origin(&typed).is_some();
        if !at_a_node {
            return None;
        }
        let t = Tongue::of(cx);
        let settable = !busy;
        let verify = say!(t, verify_everything);
        let trusts = say!(t, on_this_phone_checks_everything);
        let switch = div()
            .id("join/verification")
            .control(Role::Switch, verify.clone())
            .aria_description(SharedString::from(trusts.clone()))
            .aria_toggled(verified.into());
        let switch = match settable {
            true => a11y::keyboard(switch, palette.foreground()),
            false => Patch::default().disabled().on(switch),
        };
        let verification = switch
            .min_h(px(look::HIT))
            .flex()
            .items_center()
            .gap(px(look::gap::SM))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        palette
                            .text(look::SECONDARY, FontWeight::MEDIUM, palette.foreground())
                            .child(verify),
                    )
                    .child(
                        palette
                            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                            .child(trusts),
                    ),
            )
            .child(
                row::toggle(verified, palette)
                    .debug_selector(|| "join/verification/switch".to_owned()),
            )
            .when(!settable, |row| row.opacity(look::PREPARING))
            .when(settable, |row| {
                row.on_press(cx.listener(move |this, _, _, cx| {
                    this.shared.session.update(cx, |session, cx| {
                        session.set_join_verification(!verified, cx)
                    });
                }))
            });
        Some(detent(verification))
    }

    fn node_step(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let session = self.shared.session.read(cx).get().clone();
        let switching = self.switching(cx);
        let problem = self.problem(cx).map(|said| said.said(t));
        let known = self.shared.known.read(cx).get().clone();
        let reaching = self.reached(cx);
        let focused = self.node.read(cx).focus_handle(cx).is_focused(window);
        let networks = match switching || self.page == Page::Invite {
            true => Vec::new(),
            false => ducktape_host::session::networks_of(&known, &session),
        };
        let first = networks.is_empty();
        let welcome = READS_ACCESS && !switching && self.page == Page::Welcome;
        let invite = self.page == Page::Invite;
        let (title, said) = match self.page {
            Page::Invite => (
                Some(say!(t, join_with_invite)),
                Some(say!(t, scan_or_paste)),
            ),
            _ if switching => (
                None,
                Some(say!(
                    t,
                    this_phone_stays_on_network,
                    network = session.network
                )),
            ),
            _ if !READS_ACCESS => (
                Some(say!(t, join_network)),
                Some(say!(t, already_have_account_there_approve)),
            ),
            _ if first => (
                Some(say!(t, welcome_to_ducktape)),
                Some(say!(t, network_explained)),
            ),
            _ => (Some(say!(t, connect_to_network)), None),
        };
        let mut body = look::scrolls(
            "join",
            title.clone().unwrap_or_else(|| say!(t, join_network)),
            palette,
        )
        .flex_grow(1.)
        .track_scroll(&self.scroll)
        .child(first::head(title, said, !switching && !invite, palette));
        let recent = |mut body: Stateful<Div>, cx: &mut Context<Self>| {
            if !first {
                body = body.child(
                    palette
                        .text(look::SECONDARY, FontWeight::MEDIUM, palette.muted())
                        .px(px(look::GUTTER))
                        .pb(px(look::gap::XXS))
                        .heads("join/recents", 2, say!(t, recent)),
                );
            }
            for (at, network) in networks.iter().enumerate() {
                body = body.child(self.recent(at, network, palette, cx));
            }
            body
        };
        if welcome {
            body = recent(body, cx);
        }
        let mut form = div()
            .px(px(look::GUTTER))
            .pb(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG));
        let busy = reaching.is_some();
        if welcome {
            form = form.child(first::choices(first, busy, palette, cx));
        } else if READS_ACCESS {
            let kind = if invite {
                Kind::Primary
            } else {
                Kind::Secondary
            };
            form = form.child(
                first::scan(kind, palette, cx).when(invite, |button| button.mb(px(look::gap::LG))),
            );
        }
        let field = Field {
            input: &self.node,
            keys: url_keyboard(),
            id: "join/node",
            label: if invite {
                say!(t, invite_link)
            } else {
                OPENED_BY.asked.said(t)
            },
            placeholder: Some(self.page.placeholder(t)),
            mono: true,
            focused,
            required: true,
            private: false,
            under: match problem.clone() {
                Some(problem) if welcome => Under::RefusedOnThePage(problem),
                Some(problem) => Under::Refused(problem),
                None if invite => Under::Hint(say!(t, ask_for_invite)),
                None if welcome => Under::Nothing,
                None => Under::Hint(OPENED_BY.hint.said(t)),
            },
        };
        let label = match &reaching {
            Some(host) => self::reaching(host, t),
            None if welcome => say!(t, connect),
            None => say!(t, continue_),
        };
        let stands = self.connect_button(busy, cx);
        let kind = if welcome || invite {
            Kind::Secondary
        } else {
            Kind::Primary
        };
        let connect = button("join/connect", label, kind, None, stands, palette)
            .when(stands == Stands::Off, |button| {
                button.opacity(look::PREPARING)
            })
            .when(stands == Stands::Ready, |button| {
                button.on_press(cx.listener(|this, _, _, cx| this.submit(cx)))
            });
        let verification = self.verification(session.join_verify, busy, palette, cx);
        if welcome {
            let boxed = div().child(field.boxed(palette));
            let node = field
                .spoken(boxed, cx)
                .child(TextInput::element(&self.node_keys));
            let beside = !busy && !palette.stacked();
            let row = div()
                .flex()
                .gap(px(look::gap::SM))
                .when(!beside, |row| row.flex_col())
                .child(
                    div()
                        .min_w_0()
                        .when(beside, |cell| cell.flex_1())
                        .child(node),
                )
                .child(connect);
            form = form
                .child(
                    div()
                        .mt(px(look::gap::LG))
                        .border_t_1()
                        .border_color(palette.border())
                        .pt(px(look::gap::BLOCK))
                        .flex()
                        .flex_col()
                        .gap(px(look::gap::XS))
                        .child(
                            palette
                                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                                .says("join/or", say!(t, or_enter_address)),
                        )
                        .child(row)
                        .children(problem.map(|why| notice("join/node/problem", why, palette))),
                )
                .children(verification);
        } else {
            form = form
                .child(
                    field
                        .drawn(palette, cx)
                        .child(TextInput::element(&self.node_keys)),
                )
                .children(verification)
                .child(connect.w_full());
        }
        let may_cancel = busy && !switching;
        if may_cancel {
            form = form.child(
                div()
                    .flex()
                    .justify_center()
                    .child(self.stops_reaching(palette, cx)),
            );
        }
        body = body.child(form);
        if !welcome {
            body = recent(body, cx);
        }
        first::frame(invite, palette, cx).child(body)
    }

    fn recent(
        &self,
        at: usize,
        network: &KnownNetwork,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let node = network.node_in_use();
        let url = node.url.clone();
        let title = if node.network.is_empty() {
            node.host().to_owned()
        } else {
            node.network.clone()
        };
        let title = Words::as_is(title);
        let caption = match network.ended.is_some() {
            true => Some(network.beside(t)),
            false => has_address(&node.url).then(|| Words::as_is(node.url.clone())),
        };
        let current = (network.current()).then(|| say!(t, current));
        let named = network::key(network);
        let forget = div()
            .id(SharedString::from(format!("join/forget/{at}")))
            .control(
                Role::Button,
                say!(t, forget_network, network = network.label()),
            )
            .debug_selector(move || format!("join/forget/{at}"))
            .size(px(look::HIT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .path("icons/x.svg")
                    .size(px(look::ICON_HIT))
                    .text_color(palette.muted()),
            )
            .on_press(cx.listener(move |_, _, _, cx| cx.emit(Forgets(named))));
        let forget = a11y::keyboard(forget, palette.foreground());
        let beside = Words::joined(caption.iter().chain(&current).cloned(), ". ");
        let pick = div()
            .id(SharedString::from(format!("join/recent/{at}")))
            .control(Role::Button, title.clone())
            .aria_description(SharedString::from(beside))
            .debug_selector(move || format!("join/recent/{at}"))
            .flex_1()
            .min_w_0()
            .self_stretch()
            .flex()
            .items_center()
            .gap(px(look::gap::LG))
            .py(px(look::gap::XS))
            .pl(px(look::GUTTER))
            .child(row::lead("icons/server.svg", row::LEAD, palette.muted()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        palette
                            .line(look::BODY, FontWeight::NORMAL, palette.foreground())
                            .child(title),
                    )
                    .children(caption.map(|caption| {
                        palette
                            .line(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                            .font_family(ducktape_host::fonts::FAMILY_MONO)
                            .child(caption)
                    })),
            )
            .children(current.clone().map(|current| {
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .child(current)
            }))
            .on_press(cx.listener(move |this, _, _, cx| {
                let url = url.clone();
                this.shared
                    .session
                    .update(cx, |session, cx| session.connect(url, cx));
            }));
        let pick = a11y::keyboard(pick, palette.foreground());
        let row = div()
            .id(SharedString::from(format!("join/recent-row/{at}")))
            .min_h(px(look::ROW_TALL))
            .flex()
            .items_center()
            .gap(px(look::gap::LG))
            .pr(px(look::GUTTER))
            .border_b_1()
            .border_color(palette.border())
            .child(pick)
            .children(current.is_none().then_some(forget));
        detent(row).into_any_element()
    }

    fn name_step(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let session = self.shared.session.read(cx).get();
        let account = self.shared.account.read(cx);
        let passkeys = account.offers_passkeys();
        let before_codes = account.told_before_codes(t);
        let uninvited = account.uninvited(t);
        let header = header(session, palette, cx);
        let joining = say!(
            t,
            already_have_account_on_network,
            network = session.network
        );
        let (title, form) = match uninvited {
            Some(uninvited) => (uninvited.title.clone(), self.uninvited(uninvited, cx)),
            None => {
                let title = say!(t, create_an_account);
                (title.clone(), self.new_account(title, window, cx))
            }
        };
        let use_a_passkey = passkeys.then(|| {
            let title = say!(t, use_passkey);
            Row::new("join/passkey", "icons/key-round.svg", title, palette)
                .opens()
                .on_press(cx.listener(|this, _, _, cx| this.passkey_sign_in(cx)))
        });
        let from_another = say!(t, add_this_phone_from_another);
        let add = Row::new(
            "join/add-phone",
            "icons/smartphone.svg",
            from_another,
            palette,
        )
        .opens()
        .on_press(cx.listener(|this, _, _, cx| this.add_phone(cx)));
        let add = match before_codes {
            Some(why) => a11y::live(
                div().id("join/before-codes"),
                Role::Status,
                Live::Polite,
                why.clone(),
            )
            .debug_selector(|| "join/before-codes".into())
            .px(px(look::GUTTER))
            .py(px(look::gap::SM))
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .child(why),
            )
            .into_any_element(),
            None => add.into_any_element(),
        };
        let body = look::scrolls("join/account", title, palette)
            .flex_1()
            .child(form)
            .child(about::section("join/joining", joining, None, palette))
            .child(add)
            .children(use_a_passkey)
            .child(self.use_a_recovery_key(palette, cx));
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
    }

    fn uninvited(&self, uninvited: Uninvited, cx: &Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let problem = self.told_at_the_account_step(cx);
        let open = uninvited.opens_here.then(|| {
            button(
                "join/open-invite",
                say!(t, open_invite),
                Kind::Primary,
                None,
                false,
                palette,
            )
            .on_press(cx.listener(|this, _, _, cx| this.leave(cx)))
            .w_full()
        });
        div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                palette
                    .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, uninvited.title),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says("join/uninvited", uninvited.about),
            )
            .children(problem.map(|problem| notice("join/problem", problem, palette)))
            .children(open)
            .children(self.waits_for_a_passkey(cx))
    }

    fn told_at_the_account_step(&self, cx: &App) -> Option<Words> {
        let account = self.shared.account.read(cx).get();
        let told = (self.shared.session.read(cx).get()).told_at_the_account_step(account);
        (!told.is_empty()).then(|| told.said(Tongue::of(cx)))
    }

    fn new_account(&self, title: Words, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let passkey_first = self.shared.account.read(cx).passkey_first();
        let account = self.shared.account.read(cx).get();
        let busy = account.busy;
        let passkey_waiting = account.passkey_waiting;
        let creating = busy && !passkey_waiting;
        let passkeys = self.shared.account.read(cx).offers_passkeys();
        let told = self.shared.account.read(cx).told_before_a_new_account(t);
        let problem = self.told_at_the_account_step(cx);
        let focused = self.name.read(cx).focus_handle(cx).is_focused(window);
        let (plain, with_passkey) = match passkey_first {
            true => (Kind::Small, Kind::Primary),
            false => (Kind::Primary, Kind::Small),
        };
        let mut create = button(
            "join/create",
            match (creating, passkey_first) {
                (true, _) => say!(t, creating),
                (false, true) => say!(t, create_without_passkey),
                (false, false) => say!(t, create_account),
            },
            plain,
            None,
            Stands::while_busy(creating, busy),
            palette,
        );
        if !busy {
            create = create.on_press(cx.listener(|this, _, _, cx| this.create(cx)));
        }
        let mut passkey_create = button(
            "join/passkey-create",
            say!(t, create_with_passkey),
            with_passkey,
            Some("icons/key-round.svg"),
            Stands::while_busy(passkey_waiting, busy),
            palette,
        );
        if !busy {
            passkey_create =
                passkey_create.on_press(cx.listener(|this, _, _, cx| this.passkey_create(cx)));
        }
        let create = create.w_full();
        let passkey_create = passkeys.then(|| passkey_create.w_full());
        let ways = match passkey_first {
            true => [passkey_create, Some(create)],
            false => [Some(create), passkey_create],
        };
        let ways = ways.into_iter().flatten();
        div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                palette
                    .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, title),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says("join/about", say!(t, your_key_isnt_linked_to)),
            )
            .child(
                Field {
                    input: &self.name,
                    keys: Keyboard::default(),
                    id: "join/name",
                    label: say!(t, account_name),
                    placeholder: Some(NAME_IT.said(t)),
                    mono: false,
                    focused,
                    required: true,
                    private: false,
                    under: Under::Nothing,
                }
                .drawn(palette, cx)
                .child(TextInput::element(&self.name_keys)),
            )
            .children(problem.map(|problem| notice("join/problem", problem, palette)))
            .children(told.map(|told| {
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .id("join/told")
                    .debug_selector(|| "join/told".into())
                    .control(Role::Note, told.clone())
                    .child(told)
            }))
            .children(ways)
            .children(self.waits_for_a_passkey(cx))
    }

    fn waits_for_a_passkey(&self, cx: &Context<Self>) -> Option<Div> {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let waiting = self.shared.account.read(cx).get().passkey_waiting;
        waiting.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(look::gap::SM))
                .child(
                    a11y::live(
                        palette
                            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                            .id("join/passkey-waiting"),
                        Role::Status,
                        Live::Polite,
                        PASSKEY_WAITING.said(t),
                    )
                    .child(PASSKEY_WAITING.said(t)),
                )
                .child(
                    button(
                        "join/passkey-cancel",
                        say!(t, cancel),
                        Kind::Quiet,
                        None,
                        false,
                        palette,
                    )
                    .on_press(cx.listener(|this, _, _, cx| this.passkey_cancel(cx))),
                )
        })
    }

    fn code_step(&self, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let session = self.shared.session.read(cx).get();
        let account = self.shared.account.read(cx).get();
        let told = account
            .link
            .why()
            .map(|why| noded_client::join::said(why).said(t));
        let ended = matches!(account.link, Linking::Ended(..));
        let waiting = match account.link {
            Linking::Asking => say!(t, getting_code),
            _ => say!(t, waiting_for_approval),
        };
        let code = match account.link.code() {
            "" => None,
            code => Some(code.to_owned()),
        };
        let fingerprint = noded_client::hex::hex_decode(account.signer_key())
            .map(|key| noded_client::join::fingerprint(&key))
            .unwrap_or_default();
        let header = header(session, palette, cx);
        let said = say!(t, on_signed_in_computer_open);
        let bold = HighlightStyle {
            font_weight: Some(FontWeight::MEDIUM),
            ..HighlightStyle::default()
        };
        let choice = ADD_A_DEVICE.said(t);
        let named: Vec<_> = said
            .match_indices(&*choice)
            .map(|(at, named)| (at..at + named.len(), bold))
            .collect();
        let words = StyledText::new(said.clone()).with_highlights(named);
        let copy = code.clone().filter(|_| !ended).map(|code| {
            button(
                "join/copy",
                say!(t, copy),
                Kind::Small,
                Some("icons/copy.svg"),
                false,
                palette,
            )
            .on_press({
                let toast = self.shared.toast.clone();
                move |_, _, cx| super::notice::copy(code.clone(), &toast, cx)
            })
        });
        let code = match code {
            Some(code) => palette
                .text(look::LARGE, FontWeight::MEDIUM, palette.foreground())
                .id("join/code")
                .label(Words::as_is(code.clone()))
                .aria_description(look::spelled(&code))
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .child(code),
            None => palette
                .text(look::LARGE, FontWeight::MEDIUM, palette.foreground())
                .id("join/no-code")
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .child("…"),
        };
        let fingerprint_named = say!(t, key_fingerprint);
        let fingerprint = div()
            .id("join/fingerprint")
            .label(Words::joined(
                [fingerprint_named.clone(), Words::as_is(fingerprint.clone())],
                ". ",
            ))
            .aria_description(look::spelled(&fingerprint))
            .map(|row| look::apart(row, palette))
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .child(fingerprint_named),
            )
            .child(
                palette
                    .text(look::BODY, FontWeight::NORMAL, palette.foreground())
                    .font_family(ducktape_host::fonts::FAMILY_MONO)
                    .child(fingerprint),
            );
        let mut boxed = div()
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .p(px(look::gap::BLOCK))
            .border_1()
            .border_color(palette.border_strong())
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::MEDIUM, palette.muted())
                    .font_family(ducktape_host::fonts::FAMILY_MONO)
                    .says("join/code/title", say!(t, this_phones_code)),
            )
            .child(
                look::apart(div(), palette)
                    .child(code)
                    .children(copy.map(|copy| div().flex().child(copy))),
            )
            .child(div().h(px(1.)).bg(palette.border()))
            .child(fingerprint);
        if ended {
            boxed = boxed.opacity(0.5);
        }
        let title = say!(t, approve_this_phone_from_another);
        let mut body = div()
            .flex_grow(1.)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .p(px(look::GUTTER))
            .child(
                palette
                    .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, title.clone()),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .id("join/how")
                    .label(said)
                    .child(words),
            )
            .child(boxed)
            .children(told.map(|told| notice("join/failure", told, palette)));
        let again = cx.listener(|this, _, _, cx| this.new_code(cx));
        body = match ended {
            true => body.child(
                button(
                    "join/new-code",
                    say!(t, new_code),
                    Kind::Primary,
                    None,
                    false,
                    palette,
                )
                .w_full()
                .on_press(again),
            ),
            false => body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(look::gap::SM))
                        .child(loading_circle(px(16.), palette.muted()))
                        .child(
                            a11y::live(
                                palette
                                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                                    .id("join/waiting"),
                                Role::Status,
                                Live::Polite,
                                waiting.clone(),
                            )
                            .child(waiting),
                        ),
                )
                .child(div().flex_1())
                .child(
                    div().flex().justify_center().child(
                        button(
                            "join/new-code",
                            say!(t, new_code),
                            Kind::Quiet,
                            None,
                            false,
                            palette,
                        )
                        .on_press(again),
                    ),
                ),
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                look::scrolls("join/coming", title, palette)
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(body),
            )
    }
}

impl EventEmitter<Stayed> for Join {}
impl EventEmitter<Scans> for Join {}
impl EventEmitter<Forgets> for Join {}

impl Render for Join {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.shown(cx) {
            Some(Step::Code) => self.code_step(cx),
            Some(Step::Name) => self.name_step(window, cx),
            Some(Step::Recover) => self.recover_step(window, cx),
            Some(Step::Phrase) => self.phrase_step(cx),
            Some(Step::Node) if self.link_has_ended(cx) => self.ended_step(cx),
            Some(Step::Node) => match self.reached_unasked(cx) {
                Some(host) => self.reaching_step(&host, cx),
                None => {
                    self.form = true;
                    match self.page {
                        Page::Computer => self.computer(cx),
                        _ => self.node_step(window, cx),
                    }
                }
            },
            None => self.node_step(window, cx),
        }
    }
}

fn header(session: &SessionState, palette: Palette, cx: &Context<Join>) -> Div {
    let palette = palette.in_a_bar();
    let back = cx.listener(|this, _, _, cx| this.back(cx));
    look::header("back", back, palette, Tongue::of(cx)).child(
        div()
            .flex_1()
            .min_w_0()
            .px(px(look::gap::SM))
            .flex()
            .flex_col()
            .child(
                palette
                    .line(look::TITLE, FontWeight::MEDIUM, palette.foreground())
                    .says("join/network", Words::as_is(session.network.clone())),
            )
            .children(has_address(&session.connected_rpc).then(|| {
                palette
                    .line(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says(
                        "join/network/host",
                        Words::as_is(host_of(&session.connected_rpc).to_owned()),
                    )
            })),
    )
}

pub(super) fn notice(id: &'static str, said: Words, palette: Palette) -> Stateful<Div> {
    a11y::live(div().id(id), Role::Alert, Live::Assertive, said.clone())
        .debug_selector(move || id.to_owned())
        .py(px(look::gap::MD))
        .px(px(look::GUTTER))
        .bg(palette.danger_soft())
        .child(
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.danger())
                .child(said),
        )
}

pub(super) enum Kind {
    Primary,
    Secondary,
    Danger,
    Small,
    Quiet,
}

/// Whether a button takes a press.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stands {
    Ready,
    /// What it started goes on; its label says so, and is announced.
    Busy,
    /// Something else goes on, which it waits for.
    Off,
}

impl Stands {
    /// How a button stands while its page is `busy`, `itself` what the page is busy with.
    fn while_busy(itself: bool, busy: bool) -> Self {
        match (itself, busy) {
            (true, _) => Self::Busy,
            (false, true) => Self::Off,
            (false, false) => Self::Ready,
        }
    }
}

impl From<bool> for Stands {
    fn from(busy: bool) -> Self {
        match busy {
            true => Self::Busy,
            false => Self::Ready,
        }
    }
}

pub(super) fn button(
    id: &'static str,
    label: Words,
    kind: Kind,
    icon: Option<&'static str>,
    stands: impl Into<Stands>,
    palette: Palette,
) -> gpui_kit::Stateful<Div> {
    let stands = stands.into();
    let (height, role, weight, tone, ground, edge) = match kind {
        Kind::Primary => (
            look::CONTROL,
            look::BODY,
            FontWeight::MEDIUM,
            palette.primary_foreground(),
            Some(palette.primary()),
            Some(palette.primary()),
        ),
        Kind::Secondary => (
            look::CONTROL,
            look::BODY,
            FontWeight::MEDIUM,
            palette.foreground(),
            None,
            Some(palette.border_strong()),
        ),
        Kind::Danger => (
            look::CONTROL,
            look::BODY,
            FontWeight::MEDIUM,
            palette.background(),
            Some(palette.danger()),
            Some(palette.danger()),
        ),
        Kind::Small => (
            look::SMALL_BUTTON,
            look::SECONDARY,
            FontWeight::MEDIUM,
            palette.foreground(),
            None,
            Some(palette.border_strong()),
        ),
        Kind::Quiet => (
            look::CONTROL,
            look::BODY,
            FontWeight::NORMAL,
            palette.muted(),
            None,
            None,
        ),
    };
    let low = height < look::CONTROL;
    let glyph = if low { 16. } else { 18. };
    let lead = match (stands, icon) {
        (Stands::Busy, _) => Some(loading_circle(px(glyph), tone).into_any_element()),
        (Stands::Ready | Stands::Off, icon) => icon.map(|icon| {
            let icon = svg().path(icon).size(px(glyph)).text_color(tone);
            icon.into_any_element()
        }),
    };
    let faced = |face: Div| {
        face.min_h(px(height))
            .py(px(look::gap::XXS))
            .px(px(if low { look::gap::LG } else { look::gap::BLOCK }))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(look::gap::SM))
            .children(lead)
            .child(
                palette
                    .text(role, weight, tone)
                    .min_w_0()
                    .text_center()
                    .child(label.clone()),
            )
            .when_some(ground, |face, ground| face.bg(ground))
            .when_some(edge, |face, edge| face.border_1().border_color(edge))
    };
    let button = match low {
        true => div()
            .min_h(px(look::HIT))
            .flex()
            .items_center()
            .justify_center()
            .child(faced(div())),
        false => faced(div()),
    };
    let button = button
        .id(id)
        .control(Role::Button, label)
        .debug_selector(move || id.to_owned());
    match stands {
        Stands::Ready => a11y::keyboard(button, palette.foreground()),
        Stands::Busy => Patch::default()
            .busy()
            .disabled()
            .live(Live::Polite)
            .on(a11y::keyboard(button, palette.foreground())),
        Stands::Off => Patch::default().disabled().on(button),
    }
}

fn url_keyboard() -> Keyboard {
    Keyboard {
        kind: view_wire::VirtualKeyboard::Url,
        ..Keyboard::default()
    }
}

fn name_keyboard() -> TextInputConfiguration {
    TextInputConfiguration {
        autocorrect: true,
        autocapitalize: Autocapitalize::Sentences,
        suggestions: true,
        ..TextInputConfiguration::default()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::shell::tests::phone_window;
    use ducktape_host::contract::SoftKeyboard;
    use ducktape_host::contract::testing::keyboards_asked_for_test;
    use ducktape_host::session::tests::joining;
    use gpui_kit::{ClipboardItem, Modifiers, TestAppContext, VisualTestContext};
    use noded_client::join::Unjoined;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    #[test]
    fn each_screen_draws_as_the_desk_the_name_the_code_or_the_address() {
        assert_eq!(step(Screen::Desk), None);
        assert_eq!(step(Screen::Layout), Some(Step::Node));
        assert_eq!(step(Screen::Connect), Some(Step::Node));
        assert_eq!(step(Screen::Unlock { awaiting: true }), Some(Step::Node));
        for (account, drawn) in [
            (AccountStep::Name, Step::Name),
            (AccountStep::Passkey, Step::Name),
            (AccountStep::Link, Step::Code),
        ] {
            assert_eq!(step(Screen::Account { step: account }), Some(drawn));
        }
        assert_eq!(
            host_of("https://garage.ducktape.industries"),
            "garage.ducktape.industries"
        );
    }

    const ORIGIN: &str = "http://127.0.0.1:1";

    pub(in crate::shell) fn until(
        cx: &mut VisualTestContext,
        done: impl Fn(&mut VisualTestContext) -> bool,
    ) {
        for _ in 0..500 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the join never got there");
    }

    pub(super) fn on_the_account_step(
        cx: &mut TestAppContext,
    ) -> (Entity<Join>, Shared, &mut VisualTestContext) {
        use ducktape_host::session::tests::{source, status};
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let (join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        let (answers, _) = source(|_| Ok(status(1)));
        shared.session.update(cx, |session, cx| {
            session.connect_through(ORIGIN.into(), answers, cx)
        });
        until(cx, |cx| {
            shared.screen.read_with(cx, |s, _| *s.get()) == Screen::Unlock { awaiting: true }
        });
        let key = shared
            .account
            .read_with(cx, |account, _| account.get().signer_key().to_owned());
        shared
            .account
            .update(cx, |account, cx| account.resolved(ORIGIN, &key, None, cx));
        cx.run_until_parked();
        (join, shared, cx)
    }

    #[gpui_kit::test]
    fn a_node_that_does_not_say_whose_key_this_is_is_told_under_the_address(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::session::{AccountState, Unanswered};
        use noded_client::identity::Missed;
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let (join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        shared.screen.update(cx, |screen, cx| {
            screen.set(Screen::Unlock { awaiting: true }, cx)
        });
        let why = Phrase::as_is("account 7 is suspended");
        let refused = AccountState {
            key: ducktape_host::backend::KeySeat::Open("00".into()),
            unanswered: Some(Unanswered::Failed(Missed::Otherwise(why.clone()))),
            ..AccountState::default()
        };
        shared
            .account
            .update(cx, |account, cx| account.seed(refused, None, None, cx));
        cx.run_until_parked();
        let problem = join.read_with(cx, |join, cx| join.problem(cx));
        assert_eq!(problem, Some(why));
        let reaching = join.read_with(cx, |join, cx| join.reached_unasked(cx));
        assert_eq!(reaching, None);
    }

    #[gpui_kit::test]
    fn a_tap_on_the_focused_address_brings_its_keyboard_back(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let (join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let focused = cx.update(|window, cx| {
            let node = join.read(cx).node.read(cx);
            node.focus_handle(cx).is_focused(window)
        });
        assert!(!focused, "the keyboard covers the choices");
        press(cx, "join/node");
        assert!(cx.update(|window, cx| {
            join.read(cx)
                .node
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        }));
        keyboards_asked_for_test();
        press(cx, "join/node");
        let up = [SoftKeyboard::Show(url_keyboard())];
        assert_eq!(keyboards_asked_for_test(), up);

        cx.update(|window, cx| {
            window.blur(cx);
            let views_field = cx.new(|_| ()).entity_id();
            soft_keyboard::raise(views_field, Keyboard::default(), window);
        });
        cx.run_until_parked();
        keyboards_asked_for_test();
        cx.update(|window, cx| {
            let from_the_views_field = join.read(cx).node.clone();
            from_the_views_field.update(cx, |node, cx| node.focus(window, cx));
        });
        cx.run_until_parked();
        assert_eq!(keyboards_asked_for_test(), up);
    }

    pub(in crate::shell) fn paste_over(
        field: &Entity<InputState>,
        text: &str,
        cx: &mut VisualTestContext,
    ) -> String {
        use ducktape_host::contract::EditAction;
        use ducktape_host::contract::testing::edit_picked_for_test;
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        cx.dispatch_action(gpui_kit::base::input::SelectAll);
        cx.cx
            .update(|cx| edit_picked_for_test(EditAction::Paste, cx));
        cx.run_until_parked();
        field.read_with(cx, |field, _| field.value().to_string())
    }

    #[gpui_kit::test]
    fn the_oss_paste_lands_in_the_address_and_in_the_name_of_the_first_join(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::contract::testing::{
            os_edits_touched_text_for_test, touch_first_for_test,
        };
        touch_first_for_test(true);
        os_edits_touched_text_for_test(true);
        let (join, _, cx) = on_the_account_step(cx);
        let (node, name) = join.read_with(cx, |join, _| (join.node.clone(), join.name.clone()));
        press(cx, "join/name");
        assert_eq!(paste_over(&name, "Ada", cx), "Ada");
        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        press(cx, "join/node");
        assert_eq!(paste_over(&node, "🦆abc", cx), "🦆abc");
        os_edits_touched_text_for_test(false);
        touch_first_for_test(false);
    }

    #[gpui_kit::test]
    fn both_ways_into_a_network_have_a_scan_and_a_way_back(cx: &mut TestAppContext) {
        use ducktape_host::contract::testing::{
            os_edits_touched_text_for_test, touch_first_for_test,
        };
        touch_first_for_test(true);
        os_edits_touched_text_for_test(true);
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let (join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        cx.simulate_resize(gpui_kit::size(px(390.), px(844.)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let invite = cx.debug_bounds("join/invite").unwrap();
        let start = cx.debug_bounds("join/start").unwrap();
        assert_eq!(invite.top(), start.top());
        assert!(invite.right() < start.left());
        let scans = Rc::new(RefCell::new(0));
        let heard = scans.clone();
        let _listening =
            cx.update(|_, cx| cx.subscribe(&join, move |_, _: &Scans, _| *heard.borrow_mut() += 1));
        press(cx, "join/start");
        assert!(cx.debug_bounds("join/node").is_none());
        press(cx, "start/copy");
        let copied = cx.read_from_clipboard().and_then(|held| held.text());
        assert_eq!(copied.as_deref(), Some(publisher::DOWNLOAD_PAGE));
        press(cx, "join/scan");
        press(cx, "join/back");
        press(cx, "join/invite");
        press(cx, "join/scan");
        assert_eq!(*scans.borrow(), 2);
        press(cx, "join/connect");
        assert!(cx.debug_bounds("join/node/problem").is_none());
        let field = join.read_with(cx, |join, _| join.node.clone());
        press(cx, "join/node");
        let cut = "duck://#DNVQBG36DJEMZESZFY";
        assert_eq!(paste_over(&field, cut, cx), cut);
        press(cx, "join/connect");
        assert!(cx.debug_bounds("join/node/problem").is_some());
        press(cx, "join/back");
        assert!(cx.debug_bounds("join/node/problem").is_none());
        assert!(field.read_with(cx, |field, _| field.value().is_empty()));
        os_edits_touched_text_for_test(false);
        touch_first_for_test(false);
    }

    #[gpui_kit::test]
    fn the_verify_switch_stays_inside_a_phone_width_beside_its_wrapping_words(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let (join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        cx.simulate_resize(gpui_kit::size(px(402.), px(874.)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert!(cx.debug_bounds("join/verification/switch").is_none());
        press(cx, "join/node");
        let field = join.read_with(cx, |join, _| join.node.clone());
        cx.simulate_input("https://harbor.test");
        cx.run_until_parked();
        assert_eq!(
            field.read_with(cx, |field, _| field.value().to_string()),
            "https://harbor.test"
        );
        let switch = cx
            .debug_bounds("join/verification/switch")
            .expect("the switch drawn");
        let continue_button = cx.debug_bounds("join/connect").expect("Continue drawn");
        assert!(
            switch.right() <= continue_button.right(),
            "the switch ends at {:?}, past the content edge at {:?}",
            switch.right(),
            continue_button.right()
        );
    }

    #[gpui_kit::test]
    fn the_recent_networks_click_as_they_pass_under_a_finger(cx: &mut TestAppContext) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::contract::testing::{haptics_played_for_test, touch_first_for_test};
        use gpui_kit::{TouchEvent, TouchId, TouchPhase, point};
        use view_wire::methods::Haptic;
        touch_first_for_test(true);
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let recent = (1..=40_u8).map(|at| RecentEndpoint {
            url: format!("http://127.0.0.1:{at}"),
            network: format!("Network {at}"),
            genesis: Some([at; 32]),
            ..RecentEndpoint::default()
        });
        let known = ducktape_host::session::KnownState::reached(recent.collect());
        cx.update(|cx| shared.known.update(cx, |it, cx| it.seed(known, cx)));
        let (_join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        cx.simulate_resize(gpui_kit::size(px(402.), px(300.)));
        cx.run_until_parked();
        let finger = |phase: TouchPhase, y: f32, cx: &mut VisualTestContext| {
            cx.simulate_event(TouchEvent {
                id: TouchId(1),
                phase,
                position: point(px(200.), px(y)),
                ..TouchEvent::default()
            });
        };
        let drag_up = |cx: &mut VisualTestContext| {
            finger(TouchPhase::Started, 290., cx);
            for step in 1..=28 {
                finger(TouchPhase::Moved, 290. - 10. * step as f32, cx);
            }
            finger(TouchPhase::Cancelled, 10., cx);
        };
        for _ in 0..3 {
            drag_up(cx);
        }
        haptics_played_for_test();
        drag_up(cx);
        let played = haptics_played_for_test();
        assert!(played.len() > 2, "{played:?}");
        assert!(played.iter().all(|haptic| *haptic == Haptic::Tick));
        let every_row_in_sight = gpui_kit::size(px(402.), px(4000.));
        cx.simulate_resize(every_row_in_sight);
        cx.run_until_parked();
        touch_first_for_test(false);
    }

    pub(in crate::shell) fn press(cx: &mut VisualTestContext, id: &'static str) {
        let at = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} not drawn"));
        cx.simulate_click(at.center(), Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn the_name_step_comes_first_the_code_on_a_tap_and_back_walks_to_the_address(
        cx: &mut TestAppContext,
    ) {
        let (join, shared, cx) = on_the_account_step(cx);
        let screen = |cx: &mut VisualTestContext| shared.screen.read_with(cx, |s, _| *s.get());
        let account = |cx: &mut VisualTestContext| {
            shared
                .account
                .read_with(cx, |account, _| account.get().clone())
        };
        let shown = |cx: &mut VisualTestContext| join.read_with(cx, |join, cx| join.shown(cx));
        assert_eq!(shown(cx), Some(Step::Name));
        assert_eq!(account(cx).link, Linking::Off, "a code came with no tap");

        press(cx, "join/create");
        assert_eq!(
            account(cx).error.english(),
            "Type the name others will see first."
        );
        assert_eq!(shown(cx), Some(Step::Name));

        press(cx, "join/add-phone");
        assert_eq!(shown(cx), Some(Step::Code));
        let first = shared.account.update(cx, |account, cx| {
            let joining = joining();
            let code = joining.code().to_string();
            account.link_found(Ok(joining), cx);
            assert_eq!(account.get().link, Linking::Waiting(code.clone(), None));
            account.link_heard(Err(Unjoined::Full), cx);
            code
        });
        cx.run_until_parked();
        assert_eq!(account(cx).link, Linking::Ended(first, Unjoined::Full));
        press(cx, "join/new-code");
        assert_eq!(account(cx).link.code(), "", "New code kept the ended one");
        assert_eq!(shown(cx), Some(Step::Code));

        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert_eq!(
            screen(cx),
            Screen::Account {
                step: AccountStep::Name
            }
        );
        assert_eq!(shown(cx), Some(Step::Name));
        assert_eq!(account(cx).link, Linking::Off, "Back left the wait out");

        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert_eq!(screen(cx), Screen::Connect);
        let recent = shared.known.read_with(cx, |known, _| known.get().recent());
        assert_eq!(recent.first().map(|node| node.url.as_str()), Some(ORIGIN));

        let asked = Rc::new(RefCell::new(Vec::new()));
        let heard = asked.clone();
        let _hears = cx.update(|_, cx| {
            cx.subscribe(&join, move |_, asks: &Forgets, _| {
                heard.borrow_mut().push(asks.0)
            })
        });
        press(cx, "join/forget/0");
        let known = shared.known.read_with(cx, |known, _| known.get().clone());
        assert_eq!(known.networks.len(), 1, "× forgot it unasked");
        let named = ducktape_host::session::known_networks(&known.networks);
        assert_eq!(*asked.borrow(), [network::key(&named[0])]);
        let after = shared
            .session
            .read_with(cx, |session, _| session.get().clone());
        assert!(
            !after.connecting && !after.connected,
            "× reached the node it is beside"
        );
        assert_eq!(screen(cx), Screen::Connect);
    }

    #[gpui_kit::test]
    fn a_node_nobody_gave_is_waited_for_with_no_form_and_one_given_keeps_the_form(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        (shared.session).update(cx, |session, cx| session.connect(ORIGIN.into(), cx));
        let (join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        cx.run_until_parked();
        let drawn = |cx: &mut VisualTestContext| {
            ["join/reaching", "join/node"].map(|id| cx.debug_bounds(id).is_some())
        };
        assert_eq!(drawn(cx), [true, false], "asked for an address it has");
        press(cx, "join/cancel");
        assert_eq!(drawn(cx), [false, true]);

        cx.update(|window, cx| {
            let field = join.read(cx).node.clone();
            field.update(cx, |field, cx| field.set_value(ORIGIN, window, cx));
        });
        press(cx, "join/connect");
        let connecting = (shared.session).read_with(cx, |session, _| session.get().connecting);
        assert!(connecting, "Continue reached nothing");
        assert_eq!(drawn(cx), [false, true], "the form went at Continue");
    }

    #[gpui_kit::test]
    fn whether_passkeys_work_here_is_known_before_a_network_and_after_it_is_left(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::contract::testing::passkeys_for_test;
        passkeys_for_test(Some(Err(Phrase::as_is("Not at this address."))));
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let (_join, cx) = phone_window(cx, |window, cx| Join::new(shared.clone(), window, cx));
        let offers = |cx: &mut VisualTestContext| {
            (shared.account).read_with(cx, |account, _| account.offers_passkeys())
        };
        until(cx, |cx| !offers(cx));
        (shared.account).update(cx, |account, cx| account.leave_network(cx));
        assert!(!offers(cx), "left with the network");
        passkeys_for_test(None);
    }

    #[gpui_kit::test]
    fn a_passkey_is_offered_where_it_works_and_said_not_to_work_elsewhere(cx: &mut TestAppContext) {
        use ducktape_host::contract::testing::{keeps_keys_for_test, passkeys_for_test};
        let elsewhere = Phrase::as_is("Not at this address.");
        keeps_keys_for_test(Some(false));
        passkeys_for_test(Some(Err(elsewhere)));
        let (join, shared, cx) = on_the_account_step(cx);
        let drawn = |cx: &mut VisualTestContext| {
            ["join/passkey-create", "join/passkey", "join/told"]
                .map(|id| cx.debug_bounds(id).is_some())
        };
        let told = |cx: &mut VisualTestContext| {
            (shared.account).read_with(cx, |account, _| {
                account.told_before_a_new_account(Tongue::ENGLISH)
            })
        };
        until(cx, |cx| drawn(cx) == [false, false, true]);
        let said = told(cx).expect("told why there is no passkey");
        assert!(said.starts_with("Not at this address. "), "{said:?}");

        passkeys_for_test(Some(Ok(())));
        shared
            .account
            .update(cx, |account, cx| account.create_account(cx));
        until(cx, |cx| drawn(cx) == [true, true, true]);
        assert_ne!(told(cx), Some(said));
        drop(join);
        passkeys_for_test(None);
        keeps_keys_for_test(Some(true));
    }

    #[gpui_kit::test]
    fn a_network_from_before_codes_says_so_in_place_of_the_row_that_leads_to_one(
        cx: &mut TestAppContext,
    ) {
        let (join, shared, cx) = on_the_account_step(cx);
        let shown = |cx: &mut VisualTestContext| join.read_with(cx, |join, cx| join.shown(cx));
        let drawn = |cx: &mut VisualTestContext| {
            ["join/add-phone", "join/before-codes"].map(|id| cx.debug_bounds(id).is_some())
        };
        assert_eq!(drawn(cx), [true, false]);
        press(cx, "join/add-phone");
        assert_eq!(shown(cx), Some(Step::Code));
        (shared.account).update(cx, |account, cx| {
            account.link_asked(Err(Unjoined::BeforeCodes), cx)
        });
        cx.run_until_parked();
        assert_eq!(shown(cx), Some(Step::Name), "a code that cannot come");
        assert_eq!(drawn(cx), [false, true]);

        (shared.account).update(cx, |account, cx| account.codes_taken(Ok(()), cx));
        cx.run_until_parked();
        assert_eq!(drawn(cx), [true, false], "the network updated since");
        (shared.account).update(cx, |account, cx| {
            account.codes_taken(Err(Unjoined::BeforeCodes), cx)
        });
        cx.run_until_parked();
        assert_eq!(drawn(cx), [false, true]);
    }

    #[gpui_kit::test]
    fn where_an_invite_is_needed_the_ways_onto_an_account_stay_and_a_new_name_goes(
        cx: &mut TestAppContext,
    ) {
        let (_join, shared, cx) = on_the_account_step(cx);
        let drawn = |cx: &mut VisualTestContext| {
            [
                "join/name",
                "join/create",
                "join/open-invite",
                "join/add-phone",
            ]
            .map(|id| cx.debug_bounds(id).is_some())
        };
        assert_eq!(drawn(cx), [true, true, false, true]);
        (shared.account).update(cx, |account, cx| account.invite_wanted(Ok(true), cx));
        cx.run_until_parked();
        assert_eq!(drawn(cx), [false, false, true, true]);
        press(cx, "join/open-invite");
        let screen = shared.screen.read_with(cx, |screen, _| *screen.get());
        assert_eq!(screen, Screen::Connect);
    }

    #[gpui_kit::test]
    fn an_ended_code_and_a_wrong_one_are_said_until_back_lands_on_a_clear_name_step(
        cx: &mut TestAppContext,
    ) {
        let (join, shared, cx) = on_the_account_step(cx);
        let link = |cx: &mut VisualTestContext| {
            shared
                .account
                .read_with(cx, |account, _| account.get().link.clone())
        };
        let shown = |cx: &mut VisualTestContext| join.read_with(cx, |join, cx| join.shown(cx));
        let drawn = |cx: &mut VisualTestContext| {
            ["join/failure", "join/copy", "join/new-code"].map(|id| cx.debug_bounds(id).is_some())
        };
        press(cx, "join/add-phone");

        shared.account.update(cx, |account, cx| {
            account.link_found(Ok(joining()), cx);
            account.link_heard(Err(Unjoined::Gone), cx);
        });
        cx.run_until_parked();
        assert_eq!(shown(cx), Some(Step::Code), "the failure left the code");
        assert_eq!(link(cx).why(), Some(&Unjoined::Gone));
        assert_eq!(drawn(cx), [true, false, true], "an ended code is copied");

        shared.account.update(cx, |account, cx| {
            let mut state = account.get().clone();
            let code = state.link.code().to_owned();
            state.link = Linking::Waiting(code, Some(Unjoined::Unopened));
            account.seed(state, None, None, cx);
        });
        cx.run_until_parked();
        assert_eq!(drawn(cx), [true, true, true], "the wait went on unsaid");
        press(cx, "join/copy");
        let copied = shared
            .toast
            .read_with(cx, |toast, _| toast.passing().clone());
        assert_eq!(copied.english(), "Copied", "a copy says nothing");

        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert_eq!(shown(cx), Some(Step::Name));
        assert_eq!(link(cx), Linking::Off);
        assert!(
            cx.debug_bounds("join/failure").is_none(),
            "the join's failure showed on the name step"
        );
    }
}
