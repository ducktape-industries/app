//! The founding's screens, drawn from its stage: the names and where the node runs, and the network being made,
//! with what it asks on the way.

use super::super::super::entities::{Founding, NodeAt, Phase};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::{NativeInput, TextField};
use super::super::teardown;
use super::{Footer, LauncherLayer, LauncherScreen, narrow, walk};
use crate::a11y::Control as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{
    Attached, Choice, Choosing, Course, FoundingState, Input, InputKind, Progress, Stage, Unnamed,
    Waiting, courses,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const CHOICE_H: f32 = 40.;

const PRODUCT_H: f32 = 52.;

const EDGES: f32 = 2.;

const OPENED: f32 = 130.;

const UNDER: f32 = 50.;

const PRODUCTS_LEAST: f32 = PRODUCT_H * 3. + OPENED + UNDER;

pub(super) struct Choices {
    stop: FocusHandle,
    scroll: ScrollHandle,
    room: Option<Pixels>,
    asked: Option<u64>,
    opened: Option<String>,
}

impl Choices {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            stop: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            room: None,
            asked: None,
            opened: None,
        }
    }

    fn searched(&self, choosing: &Choosing) -> bool {
        let (row, under) = match choosing.at_once() {
            true => (PRODUCT_H, UNDER),
            false => (CHOICE_H, 0.),
        };
        let whole = row * choosing.listed().len() as f32 + EDGES + under;
        self.room.is_some_and(|room| px(whole) > room)
    }

    pub(super) fn asked_afresh(&mut self, choosing: &Choosing) -> bool {
        let seen = Some(choosing.seen);
        let afresh = std::mem::replace(&mut self.asked, seen) != seen;
        if afresh {
            self.opened = None;
            self.scroll.set_offset(Point::default());
        }
        afresh
    }

    pub(super) fn follow(&mut self, choosing: &Choosing, query: &str, asks: bool) {
        let opened = choosing.opened().map(str::to_owned);
        let moved = std::mem::replace(&mut self.opened, opened) != self.opened;
        if !(moved | asks) {
            return;
        }
        let shown = shown(choosing, query);
        let at = shown
            .iter()
            .position(|offered| self.opened.as_ref() == Some(&offered.id));
        if let Some(at) = at {
            self.scroll.scroll_to_item(at);
        }
    }
}

struct Typed {
    key: &'static str,
    label: Words,
    titled: bool,
    mono: bool,
    caption: Option<Words>,
}

struct Shown {
    headline: Words,
    lead: Option<Words>,
    body: Vec<AnyElement>,
    actions: Vec<AnyElement>,
}

impl LauncherLayer {
    pub(super) fn on_founding(
        &self,
        call: impl Fn(&mut Founding, &mut Context<Founding>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let founding = self.founding.entity().clone();
        move |cx| founding.update(cx, |founding, cx| call(founding, cx))
    }

    fn with_typed<const N: usize>(
        &self,
        fields: [&NativeInput; N],
        call: impl Fn(&mut Founding, [String; N], &mut Context<Founding>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let founding = self.founding.entity().clone();
        let states = fields.map(|field| field.state.clone());
        move |cx| {
            let typed = std::array::from_fn(|nth| states[nth].read(cx).value().to_string());
            founding.update(cx, |founding, cx| call(founding, typed, cx))
        }
    }

    fn typed_field(
        &self,
        native: &NativeInput,
        typed: Typed,
        refused: Option<(&'static str, Words)>,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> AnyElement {
        let Typed {
            key,
            label,
            titled,
            mono,
            caption,
        } = typed;
        let input = native.input(
            key,
            TextField {
                label: label.clone(),
                hint: None,
                private: false,
                error: refused.as_ref().map(|(_, why)| why.clone()),
                size: 15.,
            },
            cx,
        );
        let focused = native.focused(window, cx);
        let boxed = field_box(input, focused, refused.is_some(), 44., ink)
            .when(mono, |boxed| boxed.font_family(theme::FAMILY_MONO));
        let standing = caption.map(|caption| {
            note(
                SharedString::from(format!("{key}-caption")),
                caption,
                ink.muted,
            )
            .into_any_element()
        });
        let below = match refused {
            Some((id, why)) => Some(alert(id, why, ink)),
            None => standing,
        };
        if !titled {
            return boxed.into_any_element();
        }
        field(
            SharedString::from(format!("{key}-label")),
            label,
            boxed.into_any_element(),
            below,
            ink,
        )
        .into_any_element()
    }

    fn ink(&self, cx: &App) -> Ink {
        Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        )
    }

    fn giving_up(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.teardown.read(cx).get();
        let sheet = teardown::sheet(state, self.teardown.entity(), &ink, t);
        self.frame(
            LauncherScreen {
                id: "giving-up",
                caption: say!(t, node_of_your_own),
                now: None,
                footer: Footer {
                    actions: sheet.verbs,
                    ..Footer::default()
                },
                label: say!(t, removing),
                headline: sheet.title,
                lead: Some(sheet.lead),
                body: sheet.body,
            },
            window,
            cx,
        )
    }

    pub(super) fn founding_screen(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let removing = self.teardown.read(cx).get().phase() != Phase::Closed;
        if removing {
            return self.giving_up(window, cx);
        }
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.founding.read(cx).get().clone();
        let shown = match (walk::unmade(&state, t), &state.stage) {
            _ if walk::asks_names(&state) => self.names(window, cx),
            (Some(unmade), _) => stopped(unmade, &state, &ink, t),
            (None, Stage::Attached(attached)) => self.attached(attached, window, cx),
            _ => self.waited(cx),
        };
        let Shown {
            headline,
            lead,
            mut body,
            actions,
        } = shown;
        let error = Some(&state.error).filter(|error| !error.is_empty());
        body.extend(error.map(|error| alert("founding-error", error.said(t), &ink)));
        let at = walk::shown(&state).at;
        self.frame(
            LauncherScreen {
                id: at.id(),
                caption: say!(t, node_of_your_own),
                now: None,
                footer: self.footer(actions, cx),
                label: at.name(t),
                headline,
                lead: lead.filter(|lead| !lead.is_empty()),
                body,
            },
            window,
            cx,
        )
    }

    fn footer(&self, actions: Vec<AnyElement>, cx: &App) -> Footer {
        let t = Tongue::of(cx);
        let ink = &self.ink(cx);
        let state = self.founding.read(cx).get();
        let mut footer = Footer {
            actions,
            ..Footer::default()
        };
        for course in courses(state) {
            let act = self.on_founding(move |founding, cx| founding.take(course, cx));
            let press = Press::busy(state.busy);
            match course {
                Course::Back => {
                    let back = say!(t, back);
                    footer.back = Some(("founding-back", back, Box::new(act)));
                }
                Course::Leave => {
                    let leave = say!(t, leave);
                    let kind = Kind::Secondary;
                    let leave = ink::button("founding-leave", leave, kind, act, false, ink);
                    footer.links.push(leave);
                }
                Course::Remove => {
                    let remove = say!(t, remove_this_node);
                    let remove = ink::link_running("founding-remove", remove, act, true, ink);
                    footer.links.push(remove);
                }
                Course::Forget => {
                    let forget = say!(t, give_up_this_founding);
                    let forget = ink::link_running("founding-forget", forget, act, true, ink);
                    footer.links.push(forget);
                }
                Course::OpenDesk => {
                    let desk = say!(t, open_desk);
                    let kind = Kind::Secondary;
                    let desk = ink::button("founding-open-desk", desk, kind, act, press, ink);
                    footer.actions.insert(0, desk);
                }
                Course::StartOver => {
                    let over = say!(t, start_over);
                    let kind = Kind::Primary;
                    let over = ink::button("founding-start-over", over, kind, act, press, ink);
                    footer.actions.push(over);
                }
                Course::TryAgain | Course::RetryStep => {
                    let press = match course {
                        Course::TryAgain => Press::Ready,
                        _ => press,
                    };
                    let again = say!(t, try_again);
                    let kind = Kind::Primary;
                    let again = ink::button("founding-try-again", again, kind, act, press, ink);
                    footer.actions.push(again);
                }
            }
        }
        footer
    }

    fn unnamed(&self, cx: &App) -> Option<Unnamed> {
        let fields = &self.fields;
        let network = fields.network_name.state.read(cx).value();
        let founder = fields.founder_name.state.read(cx).value();
        ducktape_host::session::named(&network, &founder).err()
    }

    fn confirm(&self) -> impl Fn(&mut App) + 'static {
        let fields = &self.fields;
        let typed = [
            &fields.network_name,
            &fields.founder_name,
            &fields.setup_endpoint,
            &fields.setup_code,
        ];
        self.with_typed(typed, Founding::confirm)
    }

    pub(super) fn enter_names(&self, cx: &mut App) {
        if self.unnamed(cx).is_none() {
            self.confirm()(cx);
        }
    }

    fn names(&self, window: &mut Window, cx: &App) -> Shown {
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.founding.read(cx).get();
        let fields = &self.fields;
        let unnamed = self.unnamed(cx);
        let refused = matches!(unnamed, Some(Unnamed::Label)).then(|| {
            (
                "network-name-refused",
                say!(t, only_lowercase_letters_digits_and),
            )
        });
        let network = Typed {
            key: "network-name",
            label: say!(t, network_name),
            titled: true,
            mono: false,
            caption: Some(say!(t, lowercase_letters_digits_and)),
        };
        let founder = Typed {
            key: "founder-name",
            label: say!(t, your_name),
            titled: true,
            mono: false,
            caption: None,
        };
        let named = [
            self.typed_field(&fields.network_name, network, refused, window, cx, &ink),
            self.typed_field(&fields.founder_name, founder, None, window, cx, &ink),
        ];
        let mut body = vec![abreast(named, narrow(window))];
        let asks_place = state.stage == Stage::Names;
        let offered = asks_place & state.here;
        if offered {
            body.push(self.places(state.place, window, cx, &ink));
        }
        let elsewhere = asks_place & (state.place == NodeAt::Elsewhere);
        if elsewhere {
            body.push(self.address(window, cx, &ink));
        }
        let press = match state.busy {
            true => Press::Busy,
            false => Press::from(unnamed.is_some()),
        };
        let found = ink::button(
            "founding-found",
            say!(t, found),
            Kind::Primary,
            self.confirm(),
            press,
            &ink,
        );
        Shown {
            headline: say!(t, founding_a_network),
            lead: None,
            body,
            actions: vec![found],
        }
    }

    fn places(&self, chosen: NodeAt, window: &Window, cx: &App, ink: &Ink) -> AnyElement {
        let t = Tongue::of(cx);
        let place = |place: NodeAt, id: &'static str, title: Words, says: Words| {
            let pick = self.on_founding(move |founding, cx| founding.pick_place(place, cx));
            ink::radio_button(id, title, says, chosen == place, pick, ink)
        };
        let places = [
            place(
                NodeAt::Here,
                "place-here",
                say!(t, this_computer),
                say!(t, turned_off_it_stops_network),
            ),
            place(
                NodeAt::Elsewhere,
                "place-elsewhere",
                say!(t, another_computer),
                say!(t, node_you_started_with_ducktape),
            ),
        ];
        let asked = say!(t, where_will_it_run);
        div()
            .id("place")
            .control(Role::RadioGroup, asked.clone())
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(label("place-label", asked, ink))
            .child(abreast(places, narrow(window)))
            .into_any_element()
    }

    fn address(&self, window: &mut Window, cx: &App, ink: &Ink) -> AnyElement {
        let t = Tongue::of(cx);
        let fields = &self.fields;
        let address = Typed {
            key: "setup-endpoint",
            label: say!(t, node_address),
            titled: true,
            mono: true,
            caption: None,
        };
        let code = Typed {
            key: "setup-code",
            label: say!(t, setup_code),
            titled: true,
            mono: true,
            caption: Some(say!(t, only_someone_holding_this_code)),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.typed_field(&fields.setup_endpoint, address, None, window, cx, ink))
            .child(self.typed_field(&fields.setup_code, code, None, window, cx, ink))
            .into_any_element()
    }

    fn waited(&self, cx: &App) -> Shown {
        let state = self.founding.read(cx).get();
        let ink = self.ink(cx);
        let wait = walk::wait(state, Tongue::of(cx));
        let mut body = vec![under_way("founding-now", wait.now, &ink)];
        if let Stage::Attached(attached) = &state.stage {
            body.extend(told(attached, &ink));
        }
        if self.arranging {
            body.push(self.arranging(cx, &ink));
        }
        Shown {
            headline: wait.said.headline,
            lead: wait.said.lead,
            body,
            actions: Vec::new(),
        }
    }

    fn attached(&self, attached: &Attached, window: &mut Window, cx: &Context<Self>) -> Shown {
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let busy = self.founding.read(cx).get().busy;
        let Some(heard) = &attached.heard else {
            return self.waited(cx);
        };
        let products = attached.choosing.first();
        let products = products.filter(|products| products.at_once());
        let mut shown = match (&heard.waiting, products) {
            (Waiting::Input(_) | Waiting::Working | Waiting::Sign { .. }, Some(products)) => {
                self.products(products, attached, window, cx)
            }
            (Waiting::Input(input), None) => self.question(input, attached, window, cx),
            (Waiting::Key { network, .. }, _) if !busy => {
                let found = say!(t, found_network, network);
                let lead = say!(t, this_device_makes_founders_key);
                let press = ink::button(
                    "founding-found",
                    found.clone(),
                    Kind::Primary,
                    self.on_founding(Founding::found),
                    false,
                    &ink,
                );
                Shown {
                    headline: found,
                    lead: Some(lead),
                    body: Vec::new(),
                    actions: vec![press],
                }
            }
            _ => return self.waited(cx),
        };
        shown.body.extend(told(attached, &ink));
        shown
    }

    fn answer(
        &self,
        field: &NativeInput,
        typed: Typed,
        next: Words,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        let ink = &self.ink(cx);
        let empty = field.state.read(cx).value().trim().is_empty();
        let press = match self.founding.read(cx).get().busy {
            true => Press::Busy,
            false => Press::from(empty),
        };
        let answer = self.with_typed([field], |founding, [text], cx| {
            founding.answer_text(text, cx)
        });
        let next = ink::button("founding-next", next, Kind::Primary, answer, press, ink);
        let input = self.typed_field(field, typed, None, window, cx, ink);
        div()
            .flex()
            .items_end()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().child(input))
            .child(next)
            .into_any_element()
    }

    fn controls(
        &self,
        input: &Input,
        pasted: bool,
        window: &mut Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let t = Tongue::of(cx);
        let ink = &self.ink(cx);
        let fields = &self.fields;
        let untitled = |key: &'static str, mono: bool| Typed {
            key,
            label: Words::as_is(input.title.clone()),
            titled: false,
            mono,
            caption: None,
        };
        let sign_in = say!(t, sign_in);
        match &input.kind {
            InputKind::Choose { .. } => Vec::new(),
            InputKind::Text { .. } => {
                let typed = untitled("founding-answer", false);
                let next = say!(t, next);
                vec![self.answer(&fields.answer, typed, next, window, cx)]
            }
            InputKind::Secret => {
                let typed = untitled("founding-secret", true);
                vec![self.answer(&fields.secret, typed, sign_in, window, cx)]
            }
            InputKind::Open { .. } if !pasted => {
                let waits = say!(t, waiting_for_you_to_sign);
                vec![under_way("founding-page", waits, ink)]
            }
            InputKind::Open { back, .. } => {
                let typed = match back.is_empty() {
                    true => untitled("founding-pasted", true),
                    false => Typed {
                        titled: true,
                        label: say!(t, address_of_page_sign_in),
                        ..untitled("founding-pasted", true)
                    },
                };
                vec![self.answer(&fields.pasted, typed, sign_in, window, cx)]
            }
            InputKind::ModelAccount { .. } => {
                let older = say!(t, this_node_asks_for_model);
                vec![alert("founding-older-node", older, ink)]
            }
        }
    }

    fn question(
        &self,
        input: &Input,
        attached: &Attached,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Shown {
        let ink = self.ink(cx);
        let t = Tongue::of(cx);
        let (body, actions) = match (&input.kind, attached.choosing.first()) {
            (InputKind::Choose { choices, many }, Some(choosing)) => {
                let options = match many {
                    true => self.many(&input.title, choices, &choosing.chosen, &ink),
                    false => self.one_of(choosing, window, cx, &ink),
                };
                let press = match self.founding.read(cx).get().busy {
                    true => Press::Busy,
                    false => Press::from(choosing.chosen.is_empty()),
                };
                let next = ink::button(
                    "founding-next",
                    say!(t, next),
                    Kind::Primary,
                    self.on_founding(Founding::answer_chosen),
                    press,
                    &ink,
                );
                (vec![options], vec![next])
            }
            _ => {
                let opens = matches!(input.kind, InputKind::Open { .. });
                let open = opens.then(|| {
                    let open = ink::button(
                        "founding-open-page",
                        say!(t, open_sign_in_page),
                        Kind::Secondary,
                        self.on_founding(Founding::open_page),
                        false,
                        &ink,
                    );
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(16.))
                        .child(open)
                        .children(copy_page_link(input, t, &ink))
                        .into_any_element()
                });
                let led_to = opens | matches!(input.kind, InputKind::Secret);
                let another = led_to.then(|| {
                    let another = ink::link_running(
                        "founding-another-way",
                        say!(t, choose_another_way),
                        self.on_founding(Founding::choose_again),
                        true,
                        &ink,
                    );
                    div().flex().child(another).into_any_element()
                });
                let controls = self.controls(input, attached.pasted, window, cx);
                let body = open.into_iter().chain(controls).chain(another);
                (body.collect(), Vec::new())
            }
        };
        Shown {
            headline: Words::as_is(input.title.clone()),
            lead: Some(Words::as_is(input.caption.clone())),
            body,
            actions,
        }
    }

    fn products(
        &self,
        products: &Choosing,
        attached: &Attached,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Shown {
        let ink = self.ink(cx);
        let mut under = Some(self.led_to(0, attached, window, cx));
        let query = self.query(products, cx);
        let shown = shown(products, &query);
        let rows: Vec<_> = shown
            .iter()
            .enumerate()
            .map(|(nth, offered)| {
                let open = products.opened() == Some(offered.id.as_str());
                let row = product_row(offered, self.choose(&offered.id), &ink)
                    .control(Role::Button, Words::as_is(offered.title.clone()))
                    .aria_expanded(open);
                let under = under.take_if(|_| open).map(|under| {
                    div()
                        .px(px(16.))
                        .pb(px(16.))
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .children(under)
                });
                div()
                    .id(SharedString::from(format!(
                        "founding-product/{}",
                        offered.id
                    )))
                    .flex_shrink_0()
                    .when(open, |way| way.bg(ink.surface))
                    .when(nth > 0, |way| way.border_t_1().border_color(ink.line))
                    .child(crate::a11y::keyboard(row, ink.ring(false)))
                    .children(under)
            })
            .collect();
        let list = div()
            .id("founding-choices")
            .children(rows)
            .children(missed(&shown, &query, cx, &ink));
        let later = attached.later();
        let without = later.filter(|later| !later.caption.is_empty());
        let without = without.map(|later| {
            let caption = Words::as_is(later.caption.clone());
            note("founding-without", caption, ink.muted).into_any_element()
        });
        let sent = attached.sent_at();
        let sent = sent.and_then(|at| attached.choosing[at].sent.as_ref());
        let later = later.map(|later| {
            let press = Press::busy(sent == Some(&later.id));
            let (title, kind) = (Words::as_is(later.title.clone()), Kind::Secondary);
            let choose = self.choose(&later.id);
            ink::button("founding-later", title, kind, choose, press, &ink)
        });
        let boxed = self.choices_box((Role::Group, list), products, without, window, cx, &ink);
        Shown {
            headline: Words::as_is(products.input.title.clone()),
            lead: Some(Words::as_is(products.input.caption.clone())),
            body: vec![boxed],
            actions: later.into_iter().collect(),
        }
    }

    fn led_to(
        &self,
        nth: usize,
        attached: &Attached,
        window: &mut Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let ink = &self.ink(cx);
        let pressed = &attached.choosing[nth];
        let checked = || {
            let checking = say!(Tongue::of(cx), checking);
            vec![under_way("founding-checking", checking, ink)]
        };
        if pressed.sent.is_some() {
            return checked();
        }
        if let Some(ways) = attached.choosing.get(nth + 1) {
            let buttons = self.ways(ways, ink);
            let under = match ways.opened() {
                Some(_) => self.led_to(nth + 1, attached, window, cx),
                None => terms(ways, ink),
            };
            return std::iter::once(buttons).chain(under).collect();
        }
        let heard = attached.heard.as_ref().map(|heard| &heard.waiting);
        let Some(Waiting::Input(input)) = heard else {
            return checked();
        };
        let told = self.way_told(input, cx, ink);
        let controls = self.controls(input, attached.pasted, window, cx);
        std::iter::once(told).chain(controls).collect()
    }

    fn ways(&self, ways: &Choosing, ink: &Ink) -> AnyElement {
        let buttons = ways.listed().into_iter().map(|way| {
            let kind = match ways.opened() == Some(way.id.as_str()) {
                true => Kind::Primary,
                false => Kind::Secondary,
            };
            let id = SharedString::from(format!("founding-way/{}", way.id));
            ink::button(
                id,
                Words::as_is(way.title.clone()),
                kind,
                self.choose(&way.id),
                false,
                ink,
            )
        });
        div()
            .id("founding-ways")
            .control(Role::Group, Words::as_is(ways.input.title.clone()))
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .children(buttons)
            .into_any_element()
    }

    fn way_told(&self, input: &Input, cx: &App, ink: &Ink) -> AnyElement {
        let t = Tongue::of(cx);
        let caption = Words::as_is(input.caption.clone());
        let told = note("founding-way-caption", caption, ink.muted);
        let opens = matches!(input.kind, InputKind::Open { .. });
        let again = opens.then(|| {
            ink::link_running(
                "founding-open-again",
                say!(t, open_page_again),
                self.on_founding(Founding::open_page),
                true,
                ink,
            )
        });
        let links = again.map(|again| {
            div()
                .flex()
                .flex_none()
                .gap(px(16.))
                .children(copy_page_link(input, t, ink))
                .child(again)
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(12.))
            .child(told)
            .children(links)
            .into_any_element()
    }

    fn choose(&self, id: &str) -> impl Fn(&mut App) + 'static {
        let id = id.to_owned();
        self.on_founding(move |founding, cx| founding.toggle(id.clone(), cx))
    }

    fn many(&self, asked: &str, choices: &[Choice], chosen: &[String], ink: &Ink) -> AnyElement {
        let rows = choices.iter().map(|offered| {
            let picked = chosen.contains(&offered.id);
            option(offered, picked, self.choose(&offered.id), ink)
        });
        div()
            .id("founding-options")
            .control(Role::Group, Words::as_is(asked.to_owned()))
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(rows)
            .into_any_element()
    }

    fn one_of(
        &self,
        choosing: &Choosing,
        window: &mut Window,
        cx: &Context<Self>,
        ink: &Ink,
    ) -> AnyElement {
        let query = self.query(choosing, cx);
        let shown = shown(choosing, &query);
        let at = shown
            .iter()
            .position(|offered| choosing.chosen.contains(&offered.id));
        let rows = shown.iter().enumerate().map(|(nth, offered)| {
            let stop = (nth == at.unwrap_or_default()).then_some(&self.choices.stop);
            let picked = at == Some(nth);
            let mark = Some(radio_mark(picked));
            let row = choice_row(offered, mark, picked, self.choose(&offered.id), ink)
                .control(Role::RadioButton, Words::as_is(offered.title.clone()))
                .aria_toggled(picked.into());
            crate::a11y::roving_item(row, stop, ink.ring(false))
        });
        let picks: Vec<_> = shown.iter().map(|shown| self.choose(&shown.id)).collect();
        let scroll = self.choices.scroll.clone();
        let list = crate::a11y::roving(
            div().id("founding-choices"),
            &self.choices.stop,
            accesskit::Orientation::Vertical,
            [at.unwrap_or_default(), shown.len()],
            move |to, _, cx| {
                scroll.scroll_to_item(to);
                picks[to](cx)
            },
        )
        .children(rows)
        .children(missed(&shown, &query, cx, ink));
        self.choices_box((Role::RadioGroup, list), choosing, None, window, cx, ink)
    }

    fn query(&self, choosing: &Choosing, cx: &App) -> String {
        match self.choices.searched(choosing) {
            true => self.fields.search.state.read(cx).value().trim().to_owned(),
            false => String::new(),
        }
    }

    fn choices_box(
        &self,
        (role, list): (Role, Stateful<Div>),
        choosing: &Choosing,
        under: Option<AnyElement>,
        window: &mut Window,
        cx: &Context<Self>,
        ink: &Ink,
    ) -> AnyElement {
        let list = list
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.choices.scroll);
        let title = Words::as_is(choosing.input.title.clone());
        let list = crate::a11y::scrolls(list, role, title, ink.ring(false));
        let searched = self.choices.searched(choosing);
        let search = searched.then(|| self.search(window, cx, ink));
        let framed = div()
            .min_h_0()
            .flex()
            .flex_col()
            .border_1()
            .border_color(ink.strong)
            .children(search)
            .child(list);
        let framed = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .max_h_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(framed)
            .children(under.map(|under| div().flex_shrink_0().child(under)));
        let least = match choosing.at_once() {
            true => PRODUCTS_LEAST,
            false => CHOICE_H * 2. + EDGES,
        };
        div()
            .relative()
            .flex_1()
            .min_h(px(least))
            .child(self.choices_room(cx))
            .child(framed)
            .into_any_element()
    }

    fn choices_room(&self, cx: &Context<Self>) -> impl IntoElement {
        let (this, known) = (cx.weak_entity(), self.choices.room);
        canvas(
            move |bounds, window, _| {
                let room = Some(bounds.size.height);
                if room == known {
                    return;
                }
                window.on_next_frame(move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.choices.room = room;
                        cx.notify();
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    fn search(&self, window: &Window, cx: &App, ink: &Ink) -> AnyElement {
        let field = &self.fields.search;
        let input = field.input(
            "founding-search",
            TextField {
                label: say!(Tongue::of(cx), search),
                hint: None,
                private: false,
                error: None,
                size: 15.,
            },
            cx,
        );
        let row = sans(400, 15.)
            .text_color(ink.ink)
            .h(px(CHOICE_H))
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(ink.line)
            .child(on_the_line(icon("icons/search.svg", ink.muted)))
            .child(div().flex_1().min_w_0().child(input));
        crate::a11y::around_field(row, field.focused(window, cx), ink.ring(false))
            .into_any_element()
    }
}

fn abreast(two: [AnyElement; 2], narrow: bool) -> AnyElement {
    let cells = two.map(|one| {
        div()
            .min_w_0()
            .when(!narrow, |cell| cell.flex_1())
            .child(one)
    });
    div()
        .flex()
        .gap(px(20.))
        .when(narrow, |row| row.flex_col())
        .children(cells)
        .into_any_element()
}

fn stopped(unmade: walk::Said, state: &FoundingState, ink: &Ink, t: Tongue) -> Shown {
    let gone = match &state.stage {
        Stage::Attached(attached) => attached.stopped.as_ref(),
        Stage::Opening(opening) => opening.stopped.as_ref(),
        _ => None,
    };
    let said = match state.stage.waiting() {
        Some(Waiting::Stopped { why, .. } | Waiting::Failed(why)) => {
            Some(Words::as_is(why.clone()))
        }
        _ => None,
    };
    let why = gone.map(|why| why.said(t)).or(said);
    let refused = match &state.stage {
        Stage::Attached(attached) => attached.refused.as_ref(),
        _ => None,
    };
    let why = why.map(|why| alert("founding-stopped", why, ink));
    let refused = refused.map(|why| alert("founding-refused", why.said(t), ink));
    Shown {
        headline: unmade.headline,
        lead: unmade.lead,
        body: why.into_iter().chain(refused).collect(),
        actions: Vec::new(),
    }
}

fn told(attached: &Attached, ink: &Ink) -> Vec<AnyElement> {
    let steps = attached.heard.iter().flat_map(|heard| &heard.progress);
    steps
        .filter(|step| step.progress == Progress::Done)
        .filter(|step| !step.caption.is_empty())
        .map(|step| {
            let result = Words::as_is(step.caption.clone());
            alert("founding-step-result", result, ink)
        })
        .collect()
}

/// For a person signed in to that service in another browser than the one the page opened in.
fn copy_page_link(input: &Input, t: Tongue, ink: &Ink) -> Option<CopyButton> {
    let InputKind::Open { url, .. } = &input.kind else {
        return None;
    };
    let copy = copy_button("founding-copy-link", say!(t, copy_link), url.clone(), ink);
    let name = say!(t, copy_link_to_sign_in);
    Some(copy.named(name).among_links())
}

fn terms(ways: &Choosing, ink: &Ink) -> Vec<AnyElement> {
    let bound = ways.listed().into_iter();
    let bound = bound.filter(|way| !way.caption.is_empty());
    let told = bound.map(|way| {
        let id = SharedString::from(format!("founding-terms/{}", way.id));
        let terms = Words::as_is(format!("{}: {}", way.title, way.caption));
        note(id, terms, ink.muted).into_any_element()
    });
    told.collect()
}

fn under_way(id: &'static str, said: Words, ink: &Ink) -> AnyElement {
    let status = div().id(id).flex().items_center().gap(px(10.));
    crate::a11y::live(status, Role::Status, accesskit::Live::Polite, said.clone())
        .child(spinner(id, ink.muted))
        .child(sans(400, 14.).min_w_0().text_color(ink.muted).child(said))
        .into_any_element()
}

fn shown<'a>(choosing: &'a Choosing, query: &str) -> Vec<&'a Choice> {
    let query = query.to_lowercase();
    let holds = |text: &str| text.to_lowercase().contains(&query);
    let found = choosing.listed().into_iter().filter(|offered| {
        let open = choosing.opened() == Some(offered.id.as_str());
        open | holds(&offered.title) | holds(&offered.caption)
    });
    found.collect()
}

fn missed(shown: &[&Choice], query: &str, cx: &App, ink: &Ink) -> Option<Div> {
    shown.is_empty().then(|| {
        let missed = say!(Tongue::of(cx), nothing_matches_query, query);
        div()
            .p(px(12.))
            .child(note("founding-choices-missed", missed, ink.muted))
    })
}

fn product_row(offered: &Choice, pick: impl Fn(&mut App) + 'static, ink: &Ink) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!(
            "founding-option/{}",
            offered.id
        )))
        .aria_description(offered.caption.clone())
        .h(px(PRODUCT_H))
        .flex_shrink_0()
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, _, cx| pick(cx))
        .child(
            sans(600, 15.)
                .min_w_0()
                .truncate()
                .child(offered.title.clone()),
        )
        .child(
            sans(400, 12.)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .text_color(ink.muted)
                .child(offered.caption.clone()),
        )
}

fn choice_row(
    offered: &Choice,
    mark: Option<&'static str>,
    picked: bool,
    pick: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> Stateful<Div> {
    let (lit, weight) = match picked {
        true => (ink.ink, 600),
        false => (ink.muted, 500),
    };
    div()
        .id(SharedString::from(format!(
            "founding-option/{}",
            offered.id
        )))
        .aria_description(offered.caption.clone())
        .h(px(CHOICE_H))
        .flex_shrink_0()
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(10.))
        .when(picked, |row| row.bg(ink.surface))
        .cursor_pointer()
        .on_click(move |_, _, cx| pick(cx))
        .children(mark.map(|mark| sans(500, 14.).child(on_the_line(icon(mark, lit)))))
        .child(
            sans(weight, 14.)
                .min_w_0()
                .truncate()
                .child(offered.title.clone()),
        )
        .child(
            sans(400, 12.)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .text_color(ink.muted)
                .child(offered.caption.clone()),
        )
}

fn option(
    offered: &Choice,
    picked: bool,
    pick: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> AnyElement {
    let (border, mark) = match picked {
        true => (ink.ink, "icons/square-check.svg"),
        false => (ink.line, "icons/square.svg"),
    };
    let id = SharedString::from(format!("founding-option/{}", offered.id));
    let tick = sans(500, 14.).child(on_the_line(icon(mark, ink.ink)));
    let ticked = id.clone();
    let option = div()
        .id(id)
        .control(Role::CheckBox, Words::as_is(offered.title.clone()))
        .aria_description(offered.caption.clone())
        .aria_toggled(picked.into())
        .w(px(200.))
        .px(px(12.))
        .py(px(8.))
        .flex()
        .items_start()
        .gap(px(10.))
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .on_click(move |_, _, cx| pick(cx))
        .child(tick.debug_selector(move || format!("{ticked}/tick")))
        .child(sans(500, 14.).min_w_0().child(offered.title.clone()));
    crate::a11y::keyboard(option, ink.ring(false)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Attached, Choice, Input, InputKind, NodeAt, Progress, Stage, Waiting};
    use crate::shell::entities::{Entities, Screen};
    use crate::shell::layers::tests::{Seed, WINDOW, drawn, named, open_console, press};
    use ducktape_host::session::{Founded, FoundingState, Heard, Part, Step};
    use gpui_kit::{TestAppContext, VisualTestContext, point, px};

    type Drawn = Vec<(String, String, [f32; 4])>;

    fn founding() -> Seed {
        Seed {
            screen: Screen::Founding,
            ..Seed::boot()
        }
    }

    fn heard(seen: u64, waiting: Waiting) -> Heard {
        at_steps(seen, Vec::new(), waiting)
    }

    fn at_steps(seen: u64, progress: Vec<Step>, waiting: Waiting) -> Heard {
        Heard {
            founding: 1,
            seen,
            progress,
            waiting,
        }
    }

    fn stage(title: &str, caption: &str, part: &str, progress: Progress) -> Step {
        Step {
            title: title.into(),
            caption: caption.into(),
            progress,
            about: String::new(),
            parts: vec![Part {
                title: part.into(),
                progress,
                kind: String::new(),
            }],
        }
    }

    fn input(title: &str, caption: &str, kind: InputKind) -> Waiting {
        Waiting::Input(Input {
            title: title.into(),
            caption: caption.into(),
            kind,
        })
    }

    fn choices(title: &str, ids: &[&str], chosen: Option<&str>) -> Waiting {
        let choice = |id: &&str| Choice {
            id: (*id).into(),
            title: (*id).into(),
            caption: "Whose it is".into(),
            chosen: chosen == Some(*id),
        };
        let later = Choice {
            id: "later".into(),
            title: "Choose later".into(),
            caption: "The network opens without agents".into(),
            chosen: false,
        };
        let kind = InputKind::Choose {
            choices: std::iter::once(later)
                .chain(ids.iter().map(choice))
                .collect(),
            many: false,
        };
        input(title, "Your agents answer with it", kind)
    }

    fn numbered(count: usize, chosen: Option<&str>) -> Waiting {
        let ids: Vec<String> = (1..count).map(|nth| format!("Way {nth}")).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        choices("Sign in to a model", &ids, chosen)
    }

    fn pond() -> Attached {
        Attached {
            endpoint: "http://127.0.0.1:8545".into(),
            network: Some("pond".into()),
            ..Attached::default()
        }
    }

    fn show(stage: Stage, app: &Entities, native: &mut VisualTestContext) -> Drawn {
        let state = FoundingState {
            stage,
            ..FoundingState::default()
        };
        app.net
            .founding
            .update(native, |founding, cx| founding.seed(state, cx));
        drawn(native);
        drawn(native)
    }

    fn sent(app: &Entities, native: &VisualTestContext) -> Option<String> {
        app.net.founding.read_with(native, |founding, _| {
            let Stage::Attached(attached) = &founding.get().stage else {
                return None;
            };
            attached.choosing[attached.sent_at()?].sent.clone()
        })
    }

    fn at(shown: &Drawn, name: &str) -> (f32, f32) {
        let node = shown.iter().find(|(_, shown, _)| shown == name);
        let Some((_, _, [_, top, _, bottom])) = node else {
            panic!("no {name} in {shown:?}");
        };
        (*top, *bottom)
    }

    #[gpui_kit::test]
    fn a_press_opens_what_it_leads_to_under_itself_with_everything_else_in_reach(
        cx: &mut TestAppContext,
    ) {
        let (app, _, root, mut native) = open_console(founding(), cx);
        let products = || choices("Which AI?", &["Claude", "ChatGPT"], None);
        let ways = || choices("Sign in to Claude", &["Subscription", "API key"], None);
        let mut attached = pond();
        attached.accept(heard(1, products()));
        let shown = show(
            Stage::Attached(Box::new(attached.clone())),
            &app,
            &mut native,
        );
        assert!(named(&shown, "The network opens without agents"));
        assert!(!named(&shown, "Next"), "a press answers: {shown:?}");
        press("Claude", &mut native);
        assert_eq!(sent(&app, &native).as_deref(), Some("Claude"));
        let shown = drawn(&mut native);
        assert!(named(&shown, "Checking"), "{shown:?}");

        attached.choosing[0].sent = Some("Claude".into());
        attached.accept(heard(2, ways()));
        let shown = show(
            Stage::Attached(Box::new(attached.clone())),
            &app,
            &mut native,
        );
        assert!(named(&shown, "Which AI?"), "{shown:?}");
        assert!(!named(&shown, "Checking"), "{shown:?}");
        assert!(named(&shown, "API key: Whose it is"), "{shown:?}");
        let later = shown.iter().filter(|(_, name, _)| name == "Choose later");
        assert_eq!(later.count(), 1, "{shown:?}");
        let (product, way) = (at(&shown, "Claude"), at(&shown, "API key"));
        assert!(product.1 <= way.0, "{product:?} {way:?}");
        assert!(way.1 <= at(&shown, "ChatGPT").0, "{way:?}");
        press("API key", &mut native);
        assert_eq!(sent(&app, &native).as_deref(), Some("API key"));

        attached.choosing[1].sent = Some("API key".into());
        attached.accept(heard(3, Waiting::Working));
        let shown = show(
            Stage::Attached(Box::new(attached.clone())),
            &app,
            &mut native,
        );
        assert!(named(&shown, "Checking"), "{shown:?}");
        attached.accept(heard(
            4,
            input("Its key", "Paste it here", InputKind::Secret),
        ));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        assert!(!named(&shown, "Checking"), "{shown:?}");
        let (way, field, other) = (
            at(&shown, "API key"),
            at(&shown, "Its key"),
            at(&shown, "ChatGPT"),
        );
        assert!(way.1 <= field.0, "{way:?} {field:?}");
        assert!(field.1 <= other.0, "{field:?} {other:?}");
        assert!(named(&shown, "Paste it here"), "{shown:?}");
        press("Sign in", &mut native);
        let founding = app.net.founding.clone();
        let error = founding.read_with(&native, |founding, _| founding.get().error.clone());
        assert!(error.is_empty(), "an empty answer cannot be sent");
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        native.update(|window, cx| {
            let secret = &launcher.read(cx).fields.secret;
            assert!(secret.focused(window, cx), "the key is typed at once");
        });
        press("ChatGPT", &mut native);
        assert_eq!(sent(&app, &native).as_deref(), Some("ChatGPT"));
    }

    #[gpui_kit::test]
    fn going_on_without_one_is_a_press_away_whatever_is_open(cx: &mut TestAppContext) {
        let (app, _, _, mut native) = open_console(founding(), cx);
        let mut attached = pond();
        attached.accept(heard(1, choices("Which AI?", &["Claude"], None)));
        attached.choosing[0].sent = Some("Claude".into());
        attached.accept(heard(2, input("Its key", "Paste it", InputKind::Secret)));
        show(Stage::Attached(Box::new(attached)), &app, &mut native);
        press("Choose later", &mut native);
        assert_eq!(sent(&app, &native).as_deref(), Some("later"));
    }

    #[gpui_kit::test]
    fn a_sign_in_page_asks_for_a_paste_only_where_it_cannot_come_back_by_itself(
        cx: &mut TestAppContext,
    ) {
        let (app, _, _, mut native) = open_console(founding(), cx);
        let page = |back: &str| {
            let page = InputKind::Open {
                url: "https://example.com/authorize".into(),
                back: back.into(),
            };
            input("Claude", "Sign in there", page)
        };
        let ask = |back: &str, pasted: bool, native: &mut VisualTestContext| {
            let mut attached = pond();
            attached.accept(heard(1, page(back)));
            attached.pasted = pasted;
            show(Stage::Attached(Box::new(attached)), &app, native)
        };
        let waits = "Waiting for you to sign in on the page";
        let address = "The address of the page the sign-in ended on";
        let caught = "http://localhost:1455/auth/callback";
        let shown = ask(caught, false, &mut native);
        assert!(named(&shown, "Open the sign-in page"), "{shown:?}");
        assert!(named(&shown, waits), "{shown:?}");
        assert!(!named(&shown, address), "{shown:?}");
        assert!(!named(&shown, "Sign in"), "{shown:?}");
        assert!(
            named(&shown, "Choose another way"),
            "a page taken up again keeps the way to the others: {shown:?}"
        );
        let shown = ask(caught, true, &mut native);
        assert!(named(&shown, address), "{shown:?}");
        assert!(named(&shown, "Sign in"), "{shown:?}");
        let shown = ask("", true, &mut native);
        assert!(!named(&shown, address), "{shown:?}");
        assert!(named(&shown, "Sign in"), "{shown:?}");

        let mut led = pond();
        led.accept(heard(1, choices("Which AI?", &["Claude"], None)));
        led.choosing[0].sent = Some("Claude".into());
        led.accept(heard(2, page(caught)));
        let shown = show(Stage::Attached(Box::new(led)), &app, &mut native);
        let middle = |name: &str| {
            let (top, bottom) = at(&shown, name);
            (top + bottom) / 2.
        };
        assert!(named(&shown, "Open the page again"), "{shown:?}");
        let (caption, again) = (middle("Sign in there"), middle("Open the page again"));
        assert!((caption - again).abs() < 1., "{shown:?}");
        assert!(!named(&shown, "Open the sign-in page"), "{shown:?}");
        assert!(!named(&shown, "Choose another way"), "{shown:?}");
    }

    #[gpui_kit::test]
    fn the_link_of_a_sign_in_page_is_copied_beside_opening_it(cx: &mut TestAppContext) {
        const URL: &str = "https://example.com/authorize?state=4f2a";
        let (app, _, _, mut native) = open_console(founding(), cx);
        let page = || {
            let page = InputKind::Open {
                url: URL.into(),
                back: "http://localhost:1455/auth/callback".into(),
            };
            input("Claude", "Sign in there", page)
        };
        let mut taken_up_again = pond();
        taken_up_again.accept(heard(1, page()));
        let mut led = pond();
        led.accept(heard(1, choices("Which AI?", &["Claude"], None)));
        led.choosing[0].sent = Some("Claude".into());
        led.accept(heard(2, page()));
        for attached in [taken_up_again, led] {
            show(Stage::Attached(Box::new(attached)), &app, &mut native);
            native.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
            press("Copy link to the sign-in page", &mut native);
            let copied = native.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(copied.as_deref(), Some(URL));
            let shown = native.update(|window, _| window.drawn_as("done-for-a-moment").count());
            assert_eq!(shown, 1, "nothing shows that it was copied");
        }
    }

    #[gpui_kit::test]
    fn ways_that_outgrow_their_room_are_searched_with_the_first_in_sight(cx: &mut TestAppContext) {
        let (app, _, root, mut native) = open_console(founding(), cx);
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        let ask = |waiting: Waiting, seen: u64, native: &mut VisualTestContext| {
            let mut attached = pond();
            attached.accept(heard(seen, waiting));
            show(Stage::Attached(Box::new(attached)), &app, native)
        };
        let shown = ask(numbered(4, None), 1, &mut native);
        assert!(named(&shown, "Way 2"), "{shown:?}");
        assert!(!named(&shown, "Search"), "{shown:?}");
        let shown = ask(numbered(60, None), 2, &mut native);
        assert!(at(&shown, "Search").1 <= at(&shown, "Way 1").0, "{shown:?}");
        let typed = |text: &str, native: &mut VisualTestContext| {
            native.update(|window, cx| {
                launcher.update(cx, |launcher, cx| {
                    launcher.fields.search.set(text.to_owned(), window, cx);
                    cx.notify();
                })
            });
            drawn(native)
        };
        let shown = typed("way 42", &mut native);
        assert!(named(&shown, "Way 42"), "{shown:?}");
        assert!(!named(&shown, "Way 1"), "{shown:?}");
        press("Way 42", &mut native);
        let shown = typed("nobody", &mut native);
        assert!(named(&shown, "Way 42"), "the opened way left: {shown:?}");
        let shown = ask(numbered(60, Some("Way 1")), 3, &mut native);
        assert!(
            named(&shown, "Choose later"),
            "the last search outlived its question: {shown:?}"
        );
        let next = at(&shown, "Next");
        assert!(at(&shown, "Choose later").1 <= next.0, "{shown:?}");
        assert!(next.1 <= WINDOW.1, "{next:?}");
        let shown = typed("nobody", &mut native);
        let missed = "Nothing matches \u{201c}nobody\u{201d}";
        assert!(named(&shown, missed), "{shown:?}");
        typed("", &mut native);
        native.update(|window, cx| {
            let stop = launcher.read(cx).choices.stop.clone();
            stop.focus(window, cx);
        });
        native.simulate_keystrokes("down");
        let chosen = app.net.founding.read_with(&native, |founding, _| {
            let Stage::Attached(attached) = &founding.get().stage else {
                panic!("not asked");
            };
            attached.choosing[0].chosen.clone()
        });
        assert_eq!(chosen, ["Way 2"], "an arrow moves a choice made for them");
    }

    #[gpui_kit::test]
    fn what_apps_may_do_is_answered_by_the_keys_alone(cx: &mut TestAppContext) {
        use crate::shell::layers::tests::{edges, native as control};
        const LONG: &str = "Workspace: keep files in a folder of its own, run any command as you";
        let (app, _, _, mut native) = open_console(founding(), cx);
        let choice = |id: &str, title: &str| Choice {
            id: id.into(),
            title: title.into(),
            caption: String::new(),
            chosen: false,
        };
        let kind = InputKind::Choose {
            choices: vec![choice("all", "All of these"), choice("workspace", LONG)],
            many: true,
        };
        let mut attached = pond();
        attached.accept(heard(1, input("Which apps do you allow?", "", kind)));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        let boxes = shown.iter().filter(|(role, ..)| role == "CheckBox");
        let boxes: Vec<&str> = boxes.map(|(_, name, _)| name.as_str()).collect();
        assert_eq!(boxes, ["All of these", LONG], "{shown:?}");
        let [_, one_line, ..] = edges(&mut native, "founding-option/all/tick");
        let [_, over_lines, ..] = edges(&mut native, "founding-option/workspace/tick");
        assert_eq!(one_line, over_lines, "a tick left its first line");

        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        let on_it = |native: &mut VisualTestContext| {
            native.update(|window, cx| {
                let option = control(None, "founding-option/workspace", window, cx);
                option.borrow().holds_keys(window, cx)
            })
        };
        let reached = (0..60).any(|_| {
            native.simulate_keystrokes("tab");
            on_it(&mut native)
        });
        assert!(reached, "Tab never reached the choice");
        for (key, left) in [("space", vec!["workspace"]), ("enter", vec![])] {
            let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
            native.simulate_keystrokes(key);
            native.simulate_event(gpui_kit::KeyUpEvent { keystroke });
            let chosen = app.net.founding.read_with(&native, |founding, _| {
                let Stage::Attached(attached) = &founding.get().stage else {
                    panic!("not asked");
                };
                attached.choosing[0].chosen.clone()
            });
            assert_eq!(chosen, left, "after {key}");
        }
    }

    #[gpui_kit::test]
    fn the_name_of_a_network_is_typed_at_once(cx: &mut TestAppContext) {
        let (app, _, root, mut native) = open_console(Seed::boot(), cx);
        show(Stage::Names, &app, &mut native);
        (app.net.screen).update(&mut native, |screen, cx| screen.set(Screen::Founding, cx));
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        let takes_the_keys = |native: &mut VisualTestContext| {
            drawn(native);
            native.update(|window, cx| {
                let network = &launcher.read(cx).fields.network_name;
                network.focused(window, cx)
            })
        };
        assert!(
            takes_the_keys(&mut native),
            "opened, and typing went nowhere"
        );
        show(Stage::Attached(Box::new(pond())), &app, &mut native);
        native.update(|window, cx| window.blur(cx));
        assert!(!takes_the_keys(&mut native), "taken where no name is asked");
        show(Stage::Names, &app, &mut native);
        assert!(
            takes_the_keys(&mut native),
            "asked again on the same screen"
        );
        native.update(|window, cx| {
            launcher.update(cx, |launcher, cx| {
                launcher.fields.founder_name.focus(window, cx)
            })
        });
        app.net.founding.update(&mut native, |_, cx| cx.notify());
        assert!(!takes_the_keys(&mut native), "taken from another field");
    }

    #[gpui_kit::test]
    fn a_name_the_node_would_refuse_is_refused_while_it_is_typed(cx: &mut TestAppContext) {
        let (app, _, root, mut native) = open_console(founding(), cx);
        show(Stage::Names, &app, &mut native);
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        let typed = |network: &str, native: &mut VisualTestContext| {
            native.update(|window, cx| {
                launcher.update(cx, |launcher, cx| {
                    let fields = &launcher.fields;
                    fields.network_name.set(network.to_owned(), window, cx);
                    fields.founder_name.set("Ada".to_owned(), window, cx);
                    cx.notify();
                })
            });
        };
        let refusal = "Only lowercase letters, digits and -.";
        typed("My Net", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, refusal), "{shown:?}");
        press("Found", &mut native);
        let founding = app.net.founding.clone();
        let stage = founding.read_with(&native, |founding, _| founding.get().stage.clone());
        assert_eq!(stage, Stage::Names, "the refused name was sent on");
        typed("my-net", &mut native);
        let shown = drawn(&mut native);
        assert!(!named(&shown, refusal), "{shown:?}");
        assert!(
            named(&shown, "Lowercase letters, digits and -."),
            "{shown:?}"
        );
    }

    #[gpui_kit::test]
    fn the_names_screen_asks_an_address_only_for_another_computer(cx: &mut TestAppContext) {
        let (app, _, _, mut native) = open_console(founding(), cx);
        let mut names = |place: NodeAt, here: bool| {
            let state = FoundingState {
                stage: Stage::Names,
                place,
                here,
                ..FoundingState::default()
            };
            app.net
                .founding
                .update(&mut native, |founding, cx| founding.seed(state, cx));
            let shown = drawn(&mut native);
            ["Another computer", "Setup code"].map(|name| named(&shown, name))
        };
        assert_eq!(names(NodeAt::Here, true), [true, false]);
        assert_eq!(names(NodeAt::Elsewhere, true), [true, true]);
        assert_eq!(names(NodeAt::Elsewhere, false), [false, true]);
    }

    #[gpui_kit::test]
    fn a_founding_under_way_is_left_without_removing_it(cx: &mut TestAppContext) {
        let (app, _, _, mut native) = open_console(founding(), cx);
        let mut attached = pond();
        attached.accept(heard(1, Waiting::Working));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        assert!(named(&shown, "Making your network"), "{shown:?}");
        assert!(named(&shown, "Another computer"), "{shown:?}");
        press("Leave", &mut native);
        assert!(named(&drawn(&mut native), "Connect to a network"));
    }

    #[gpui_kit::test]
    fn what_is_made_is_named_and_the_figure_becomes_it(cx: &mut TestAppContext) {
        use crate::shell::figure::Figure;
        let mut seed = founding();
        seed.prefs.motion = false;
        let (app, _, root, mut native) = open_console(seed, cx);
        let mut stands = |screen: Screen, stage: Stage| {
            (app.net.screen).update(&mut native, |shown, cx| shown.set(screen, cx));
            show(stage, &app, &mut native);
            let shown = drawn(&mut native);
            let figure = native.update(|_, cx| {
                let spin = root.read(cx).launcher().read(cx).spin.clone();
                spin.read(cx).drawn()
            });
            (shown, figure)
        };
        let made = |network: Progress| {
            let mut making = stage("Making it", "", "pond", network);
            making.parts[0].kind = "network".into();
            let opening = stage("Opening it", "", "#founders", Progress::Waiting);
            vec![making, opening]
        };
        let mut attached = pond();
        for (seen, network, figure) in [
            (1, Progress::Running, Figure::Computer),
            (2, Progress::Done, Figure::Pond),
        ] {
            attached.accept(at_steps(seen, made(network), Waiting::Working));
            let stage = Stage::Attached(Box::new(attached.clone()));
            let (shown, drawn) = stands(Screen::Founding, stage);
            assert!(named(&shown, "Another computer"), "{shown:?}");
            assert!(!named(&shown, "#founders"), "{shown:?}");
            assert_eq!(drawn, Some(figure));
        }
        let opening = Stage::Opening(Founded {
            network: "pond".into(),
            endpoint: attached.endpoint.clone(),
            steps: made(Progress::Done),
            stopped: None,
            missing: false,
        });
        let (shown, drawn) = stands(Screen::Founding, opening);
        assert!(named(&shown, "pond"), "{shown:?}");
        assert_eq!(drawn, Some(Figure::Duck), "it opens with the app's duck");
        let (_, drawn) = stands(Screen::Layout, Stage::Closed);
        assert_eq!(drawn, Some(Figure::Duck), "asked how it is laid out");
        let (_, drawn) = stands(Screen::Founding, Stage::Closed);
        assert_eq!(drawn, Some(Figure::Roll));
    }

    #[gpui_kit::test]
    fn a_stop_says_what_is_missing_then_why_and_offers_both_ways_on(cx: &mut TestAppContext) {
        let (app, _, _, mut native) = open_console(founding(), cx);
        let mut attached = pond();
        let steps = vec![
            stage("Making it", "", "pond", Progress::Done),
            stage(
                "Making your team",
                "chief hasn't greeted you yet",
                "greeting",
                Progress::Failed,
            ),
        ];
        let stopped = Waiting::Stopped {
            why: "The account is at its limit".into(),
            node: vec![3; 32],
        };
        attached.accept(at_steps(1, steps, stopped));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        let missing = at(&shown, "chief hasn't greeted you yet");
        let why = at(&shown, "The account is at its limit");
        assert!(missing.1 <= why.0, "{missing:?} {why:?}");
        for wanted in ["pond", "Open the desk", "Try again"] {
            assert!(named(&shown, wanted), "{wanted} in {shown:?}");
        }
    }

    #[gpui_kit::test]
    fn the_last_wait_takes_a_layout_at_once_and_keeps_showing_it(cx: &mut TestAppContext) {
        let (app, _, _, mut native) = open_console(founding(), cx);
        let chosen =
            |native: &VisualTestContext| app.prefs.read_with(native, |prefs, _| prefs.get().layout);
        assert_eq!(chosen(&native), None);
        let mut attached = pond();
        let team = |progress| stage("Making your team", "chief is writing", "chief", progress);
        let network = |progress| stage("Making it", "Creating it", "pond", progress);
        let first = vec![network(Progress::Running), team(Progress::Waiting)];
        attached.accept(at_steps(1, first, Waiting::Working));
        let asks = "Pick a screen layout while you wait";
        let shown = show(
            Stage::Attached(Box::new(attached.clone())),
            &app,
            &mut native,
        );
        assert!(!named(&shown, asks), "{shown:?}");
        let last = || vec![network(Progress::Done), team(Progress::Running)];
        attached.accept(at_steps(2, last(), Waiting::Working));
        let shown = show(
            Stage::Attached(Box::new(attached.clone())),
            &app,
            &mut native,
        );
        assert!(named(&shown, "chief is writing"), "{shown:?}");
        assert!(named(&shown, asks), "{shown:?}");
        let card = shown.iter().find(|(_, name, _)| name == "Sidebar");
        let (_, _, [left, top, ..]) = card.expect("a card for each layout");
        let card = point(px(left + 20.), px(top + 20.));
        native.simulate_click(card, gpui_kit::Modifiers::none());
        assert_eq!(chosen(&native), Some(crate::backend::Layout::Sidebar));
        attached.accept(at_steps(3, last(), Waiting::Working));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        assert!(named(&shown, asks), "the choice left as it was made");
        let shown = show(Stage::Names, &app, &mut native);
        assert!(!named(&shown, asks), "{shown:?}");
    }

    #[gpui_kit::test]
    fn a_founding_given_up_shows_what_goes_and_deletes_it_only_once_confirmed(
        cx: &mut TestAppContext,
    ) {
        use ducktape_host::contract::testing::computer_for_test;
        use ducktape_host::teardown::{
            AccountKeys, Chain, OnChain, Plan, Step, Untold, Walk, Workspace,
        };
        let computer = computer_for_test(None, Vec::new());
        let (app, _, _, mut native) = open_console(founding(), cx);
        let node = Workspace {
            path: "/nodes/a".into(),
            bytes: 1,
            stays: false,
        };
        let given_up = Chain {
            name: "pond".to_owned(),
            founded: 7,
            genesis: None,
        };
        let walk = Walk::new(Plan {
            network: given_up.clone(),
            chain: OnChain::Unstarted,
            account: AccountKeys::Unneeded,
            node: Some(node),
            places: Vec::new(),
            untold: Untold::default(),
        });
        (app.net.teardown).update(&mut native, |teardown, cx| {
            teardown.seed(given_up, walk, cx)
        });
        let shown = drawn(&mut native);
        assert!(named(&shown, "End pond"), "{shown:?}");
        assert!(
            named(&shown, "Stop the node and delete its files"),
            "{shown:?}"
        );
        assert!(computer.removed().is_empty(), "deleted before the confirm");
        press("End network", &mut native);
        assert_eq!(computer.removed(), vec![Step::Node("/nodes/a".into())]);
    }
}
