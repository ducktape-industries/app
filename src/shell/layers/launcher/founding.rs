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
    Attached, Choice, Choosing, Course, FoundingError, FoundingState, Input, InputKind, Progress,
    SETUP_CODE, SetupField, Stage, Unnamed, Waiting, courses,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

const CHOICE_H: f32 = 40.;

const PRODUCT_H: f32 = 52.;

const PRODUCT_W: f32 = 270.;

const EDGES: f32 = 2.;

const OPENED: f32 = 130.;

const UNDER: f32 = 50.;

const UNDER_GAP: f32 = 12.;

const PRODUCTS_LEAST: f32 = CHOICE_H * 2. + OPENED + UNDER;

pub(super) struct Choices {
    stop: FocusHandle,
    scroll: ScrollHandle,
    room: Option<Size<Pixels>>,
    asked: Option<u64>,
    followed: (Option<String>, usize),
    took_the_keys: bool,
}

/// How the choices stand in the room they have: how tall a line is, how many stand beside each other in it, and,
/// where even so they don't all fit, how much of the list shows. It ends in the middle of a line then, so that it
/// is seen to go on, and a search stands over it.
#[derive(Clone, Copy)]
struct Laid {
    line: f32,
    across: usize,
    cut: Option<f32>,
}

impl Choices {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            stop: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            room: None,
            asked: None,
            followed: (None, 1),
            took_the_keys: false,
        }
    }

    fn laid(&self, choosing: &Choosing) -> Laid {
        let line = match choosing.at_once() {
            true => PRODUCT_H,
            false => CHOICE_H,
        };
        let plain = Laid {
            line,
            across: 1,
            cut: None,
        };
        let Some(room) = self.room else {
            return plain;
        };
        let (width, height) = (f32::from(room.width), f32::from(room.height));
        let count = choosing.listed().len();
        let fits = |laid: &Laid| {
            let lines = count.div_ceil(laid.across) as f32;
            laid.line * lines + EDGES <= height
        };
        if fits(&plain) {
            return plain;
        }
        let dense = Laid {
            line: CHOICE_H,
            across: match choosing.at_once() {
                true => ((width / PRODUCT_W) as usize).max(1),
                false => 1,
            },
            cut: None,
        };
        if fits(&dense) {
            return dense;
        }
        let under_the_search = (height - EDGES - CHOICE_H) / CHOICE_H;
        let whole = (under_the_search - 0.5).floor().max(0.);
        Laid {
            cut: Some((whole + 0.5) * CHOICE_H),
            ..dense
        }
    }

    pub(super) fn asked_afresh(&mut self, choosing: &Choosing) -> bool {
        let seen = Some(choosing.seen);
        let afresh = std::mem::replace(&mut self.asked, seen) != seen;
        if afresh {
            self.followed.0 = None;
            self.took_the_keys = false;
            self.scroll.set_offset(Point::default());
        }
        afresh
    }

    fn follow(&mut self, choosing: &Choosing, query: &str, asks: bool) {
        let across = self.laid(choosing).across;
        let follows = (choosing.opened().map(str::to_owned), across);
        let moved = std::mem::replace(&mut self.followed, follows) != self.followed;
        if !(moved | asks) {
            return;
        }
        let shown = shown(choosing, query);
        let at = shown
            .iter()
            .position(|offered| self.followed.0.as_ref() == Some(&offered.id));
        if let Some(at) = at {
            self.scroll.scroll_to_item(at / across);
        }
    }
}

struct Caption {
    words: Words,
    refused: Option<&'static str>,
    mark: bool,
}

impl Caption {
    fn draw(self, key: &'static str, ink: &Ink) -> AnyElement {
        let (message, mark, color) = match self.refused {
            Some(id) => (alert(id, self.words, ink), "icons/circle-x.svg", ink.danger),
            None => {
                let id = SharedString::from(format!("{key}-caption"));
                (
                    note(id, self.words, ink.muted).into_any_element(),
                    "icons/info.svg",
                    ink.muted,
                )
            }
        };
        if !self.mark {
            return message;
        }
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .child(sans(400, SECONDARY).child(on_the_line(icon(mark, color))))
            .child(div().min_w_0().flex_1().child(message))
            .into_any_element()
    }
}

struct Typed {
    key: &'static str,
    label: Words,
    titled: bool,
    mono: bool,
    caption: Option<Caption>,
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
        let refused = caption.as_ref().is_some_and(|text| text.refused.is_some());
        let instruction = caption.as_ref().map(|text| text.words.clone());
        let input = native.input(
            key,
            TextField {
                label: label.clone(),
                hint: instruction.clone(),
                private: false,
                error: instruction.filter(|_| refused),
                step: BODY,
            },
            cx,
        );
        let focused = native.focused(window, cx);
        let boxed = field_box(input, focused, refused, 44., ink)
            .when(mono, |boxed| boxed.font_family(theme::FAMILY_MONO));
        if !titled {
            return boxed.into_any_element();
        }
        field(
            SharedString::from(format!("{key}-label")),
            label,
            boxed.into_any_element(),
            caption.map(|text| text.draw(key, ink)),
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
            _ if state.asks_names() => match state.profile {
                true => self.profile(window, cx),
                false => self.workspace(window, cx),
            },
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
        let at = walk::shown(&state).at;
        if let Some(FoundingError::Other(error)) = &state.error {
            let reason = alert("founding-error", error.said(t), &ink);
            match at {
                walk::Phase::Workspace => body.insert(0, reason),
                _ => body.push(reason),
            }
        }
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
        let profile = state.profile && state.asks_names();
        if profile {
            let back = self.on_founding(Founding::back_to_workspace);
            footer.back = Some(("profile-back", say!(t, back), Box::new(back)));
        }
        footer
    }

    fn unnamed(&self, cx: &App) -> Option<Unnamed> {
        let fields = &self.fields;
        let network = fields.network_name.state.read(cx).value();
        let founder = fields.founder_name.state.read(cx).value();
        ducktape_host::session::named(&network, &founder).err()
    }

    fn next_to_profile(&self) -> impl Fn(&mut App) + 'static {
        let fields = &self.fields;
        self.with_typed(
            [
                &fields.network_name,
                &fields.setup_endpoint,
                &fields.setup_code,
            ],
            Founding::ask_profile,
        )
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

    pub(super) fn enter_workspace(&self, cx: &mut App) {
        if matches!(self.unnamed(cx), None | Some(Unnamed::Founder)) {
            self.next_to_profile()(cx);
        }
    }

    pub(super) fn enter_profile(&self, cx: &mut App) {
        if self.unnamed(cx).is_none() {
            self.confirm()(cx);
        }
    }

    fn workspace(&self, window: &mut Window, cx: &App) -> Shown {
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.founding.read(cx).get();
        let fields = &self.fields;
        let unnamed = self.unnamed(cx);
        let refused = matches!(unnamed, Some(Unnamed::Label));
        let rules = match refused {
            true => say!(t, only_lowercase_letters_digits_and),
            false => say!(t, lowercase_letters_digits_and),
        };
        let network = Typed {
            key: "network-name",
            label: say!(t, network_name),
            titled: true,
            mono: false,
            caption: Some(Caption {
                words: rules,
                refused: refused.then_some("network-name-refused"),
                mark: false,
            }),
        };
        let mut body = vec![self.typed_field(&fields.network_name, network, window, cx, &ink)];
        let asks_place = state.stage == Stage::Names;
        let offered = asks_place & state.here;
        if offered {
            body.push(self.places(state.place, window, cx, &ink));
        }
        let invalid = matches!(unnamed, Some(Unnamed::Network | Unnamed::Label));
        let press = match state.busy {
            true => Press::Busy,
            false => Press::from(invalid),
        };
        let next = ink::button(
            "founding-next-profile",
            say!(t, next),
            Kind::Primary,
            self.next_to_profile(),
            press,
            &ink,
        );
        Shown {
            headline: say!(t, start_network),
            lead: None,
            body,
            actions: vec![next],
        }
    }

    fn profile(&self, window: &mut Window, cx: &App) -> Shown {
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let fields = &self.fields;
        let entered = fields.network_name.state.read(cx).value();
        let network = entered.trim();
        let founder = Typed {
            key: "founder-name",
            label: say!(t, your_name),
            titled: true,
            mono: false,
            caption: Some(Caption {
                words: say!(t, people_will_see_your_name, network),
                refused: None,
                mark: false,
            }),
        };
        let field = self.typed_field(&fields.founder_name, founder, window, cx, &ink);
        let found = ink::button(
            "founding-found",
            say!(t, start),
            Kind::Primary,
            self.confirm(),
            self.unnamed(cx).is_some(),
            &ink,
        );
        Shown {
            headline: say!(t, what_should_people_call_you),
            lead: None,
            body: vec![field],
            actions: vec![found],
        }
    }

    fn places(&self, chosen: NodeAt, window: &Window, cx: &App, ink: &Ink) -> AnyElement {
        let t = Tongue::of(cx);
        let pick = |place: NodeAt| {
            let scroll = self.workspace_scroll.clone();
            self.on_founding(move |founding, cx| {
                founding.pick_place(place, cx);
                if place == NodeAt::Elsewhere {
                    scroll.scroll_to_item(2);
                }
            })
        };
        let place = |place: NodeAt, id: &'static str, title: Words, says: Words| {
            let stop = (chosen == place).then_some(&self.places_stop);
            ink::radio_button(id, title, says, chosen == place, stop, pick(place), ink)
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
        let stacked = narrow(window);
        let orientation = match stacked {
            true => accesskit::Orientation::Vertical,
            false => accesskit::Orientation::Horizontal,
        };
        let picks = [pick(NodeAt::Here), pick(NodeAt::Elsewhere)];
        let at = usize::from(chosen == NodeAt::Elsewhere);
        crate::a11y::roving(
            div().id("place").control(Role::RadioGroup, asked.clone()),
            &self.places_stop,
            orientation,
            [at, picks.len()],
            move |to, _, cx| picks[to](cx),
        )
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(label("place-label", asked, ink))
        .child(abreast(places, stacked))
        .into_any_element()
    }

    pub(super) fn show_refused_field(
        &self,
        field: SetupField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.founding.read(cx).get();
        let here = self.name_step == Some(walk::Phase::Workspace);
        let current = state.error == Some(FoundingError::Field(field));
        if !(here & current) {
            return;
        }
        let (index, input) = self
            .setup_fields()
            .into_iter()
            .enumerate()
            .find_map(|(index, (kind, input))| (kind == field).then_some((index, input)))
            .expect("each setup field is drawn");
        input.focus(window, cx);
        self.workspace_scroll.scroll_to_item(1 + index);
        cx.notify();
    }

    fn setup_fields(&self) -> [(SetupField, &NativeInput); 2] {
        [
            (SetupField::Address, &self.fields.setup_endpoint),
            (SetupField::Code, &self.fields.setup_code),
        ]
    }

    pub(super) fn workspace_form(
        &self,
        form: Stateful<Div>,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> Stateful<Div> {
        let state = self.founding.read(cx).get();
        let form = form.track_scroll(&self.workspace_scroll);
        if !state.elsewhere() {
            return form;
        }
        let t = Tongue::of(cx);
        let inset = px(super::sides(window));
        form.children(self.setup_fields().map(|(kind, native)| {
            let (key, label, words, alert) = match kind {
                SetupField::Address => (
                    "setup-endpoint",
                    say!(t, node_address),
                    say!(t, address_node_printed),
                    "setup-endpoint-refused",
                ),
                SetupField::Code => (
                    "setup-code",
                    say!(t, setup_code),
                    SETUP_CODE.said(t),
                    "setup-code-refused",
                ),
            };
            let refused = state.error == Some(FoundingError::Field(kind));
            let typed = Typed {
                key,
                label,
                titled: true,
                mono: true,
                caption: Some(Caption {
                    words,
                    refused: refused.then_some(alert),
                    mark: true,
                }),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .flex_shrink_0()
                .px(inset)
                .pb(px(16.))
                .child(self.typed_field(native, typed, window, cx, ink))
                .when(kind == SetupField::Code, |section| {
                    section.child(note(
                        "setup-private",
                        say!(t, only_someone_holding_this_code),
                        ink.muted,
                    ))
                })
        }))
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
        let input = self.typed_field(field, typed, window, cx, ink);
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
        let laid = self.choices.laid(products);
        let mut under = Some(self.led_to(0, attached, window, cx));
        let query = self.query(products, cx);
        let shown = shown(products, &query);
        let opened = |offered: &Choice| products.opened() == Some(offered.id.as_str());
        let lines: Vec<_> = shown
            .chunks(laid.across)
            .enumerate()
            .map(|(nth, line)| {
                let opens = line.iter().any(|offered| opened(offered));
                let cells = line.iter().enumerate().map(|(at, offered)| {
                    let open = opened(offered);
                    let cell = product_row(offered, self.choose(&offered.id), &ink)
                        .control(Role::Button, Words::as_is(offered.title.clone()))
                        .aria_expanded(open)
                        .when(open, |cell| cell.bg(ink.surface));
                    let cell = beside(cell, [at, laid.across], opens & !open, &ink);
                    crate::a11y::keyboard(cell, ink.ink).into_any_element()
                });
                let empty = (line.len()..laid.across)
                    .map(|at| beside(div(), [at, laid.across], opens, &ink).into_any_element());
                let under = under.take_if(|_| opens).map(|under| {
                    div()
                        .px(px(16.))
                        .pb(px(16.))
                        .when(laid.across > 1, |under| under.pt(px(12.)))
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .bg(ink.surface)
                        .children(under)
                });
                let cells = div()
                    .h(px(laid.line))
                    .flex()
                    .when(nth > 0, |line| line.border_t_1().border_color(ink.line))
                    .children(cells.chain(empty));
                div().flex_shrink_0().child(cells).children(under)
            })
            .collect();
        let list = div()
            .id("founding-choices")
            .children(lines)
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
            crate::a11y::roving_item(row, stop, ink.ink)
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
        match self.choices.laid(choosing).cut.is_some() {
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
        let cut = self.choices.laid(choosing).cut;
        let list = list
            .min_h_0()
            .when_some(cut, |list, cut| list.max_h(px(cut)))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.choices.scroll);
        let title = Words::as_is(choosing.input.title.clone());
        let list = crate::a11y::scrolls(list, role, title, ink.ink);
        let list = div()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(list)
            .child(ducktape_host::render::scrollbar(&self.choices.scroll));
        let search = cut.map(|_| self.search(choosing, window, cx, ink));
        let framed = div()
            .min_h_0()
            .flex()
            .flex_col()
            .border_1()
            .border_color(ink.strong)
            .children(search)
            .child(list);
        let noted = Rc::new(Cell::new(px(0.)));
        let under = under.map(|under| {
            let noted = noted.clone();
            let measured = canvas(
                move |bounds, _, _| noted.set(bounds.size.height + px(UNDER_GAP)),
                |_, _, _, _| {},
            );
            div()
                .relative()
                .flex_shrink_0()
                .child(under)
                .child(measured.absolute().size_full())
        });
        let framed = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .max_h_full()
            .when(self.choices.room.is_none(), |framed| framed.invisible())
            .flex()
            .flex_col()
            .gap(px(UNDER_GAP))
            .child(framed)
            .children(under);
        let least = match choosing.at_once() {
            true => PRODUCTS_LEAST,
            false => CHOICE_H * 2. + EDGES,
        };
        div()
            .relative()
            .flex_1()
            .min_h(px(least))
            .child(framed)
            .child(self.choices_room(noted, cx))
            .into_any_element()
    }

    /// The room the choices have, less what stands under them, which is drawn and measured before it.
    fn choices_room(&self, noted: Rc<Cell<Pixels>>, cx: &Context<Self>) -> impl IntoElement {
        let (this, known) = (cx.weak_entity(), self.choices.room);
        canvas(
            move |bounds, window, _| {
                let room = size(bounds.size.width, bounds.size.height - noted.get());
                if Some(room) == known {
                    return;
                }
                window.on_next_frame(move |window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.choices.room = Some(room);
                        this.choices_moved(false, window, cx);
                        cx.notify();
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// Keeps what is open in sight, and gives the search the keys once as it comes up, unless something is open
    /// already. Not in a narrow window, where a phone's keyboard would come up over the choices.
    pub(super) fn choices_moved(
        &mut self,
        asks: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choosing = match &self.founding.read(cx).get().stage {
            Stage::Attached(attached) => attached.choosing.first().cloned(),
            _ => None,
        };
        let Some(choosing) = choosing else {
            return;
        };
        let query = self.query(&choosing, cx);
        self.choices.follow(&choosing, &query, asks);
        let searched = self.choices.laid(&choosing).cut.is_some();
        let takes_the_keys = searched && choosing.opened().is_none() && !narrow(window);
        if takes_the_keys && !std::mem::replace(&mut self.choices.took_the_keys, true) {
            self.fields.search.focus(window, cx);
        }
    }

    pub(super) fn enter_search(&self, cx: &mut App) {
        let found = match &self.founding.read(cx).get().stage {
            Stage::Attached(attached) => attached.choosing.first().and_then(|choosing| {
                let query = self.query(choosing, cx);
                let mut listed = choosing.listed().into_iter();
                let found = listed.find(|offered| holds(offered, &query));
                found.filter(|_| !query.is_empty())
            }),
            _ => None,
        };
        if let Some(found) = found.map(|found| found.id.clone()) {
            self.choose(&found)(cx);
        }
    }

    /// The keys a search has no use for move the choices under it, by whole lines.
    fn moved_from_the_search(
        &mut self,
        pressed: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scroll = &self.choices.scroll;
        let page = (scroll.bounds().size.height / px(CHOICE_H)).floor().max(1.);
        let lines = match pressed.keystroke.key.as_str() {
            _ if pressed.keystroke.modifiers.modified() => return,
            "up" => -1.,
            "down" => 1.,
            "pageup" => -page,
            "pagedown" => page,
            _ => return,
        };
        let to = scroll.offset().y - px(lines * CHOICE_H);
        let to = to.clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(point(px(0.), to));
        cx.stop_propagation();
        cx.notify();
    }

    fn search(
        &self,
        choosing: &Choosing,
        window: &Window,
        cx: &Context<Self>,
        ink: &Ink,
    ) -> AnyElement {
        let field = &self.fields.search;
        let input = field.input(
            "founding-search",
            TextField {
                label: searches(choosing, Tongue::of(cx)),
                hint: None,
                private: false,
                error: None,
                step: BODY,
            },
            cx,
        );
        let row = sans(400, BODY)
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
            .child(div().flex_1().min_w_0().child(input))
            .on_key_down(cx.listener(Self::moved_from_the_search));
        crate::a11y::around_field(row, field.focused(window, cx), ink.ink).into_any_element()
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
        .child(sans(400, BODY).min_w_0().text_color(ink.muted).child(said))
        .into_any_element()
}

pub(super) fn searches(choosing: &Choosing, t: Tongue) -> Words {
    say!(t, search_all_count, count = choosing.listed().len())
}

fn holds(offered: &Choice, query: &str) -> bool {
    let query = query.to_lowercase();
    let holds = |text: &str| text.to_lowercase().contains(&query);
    holds(&offered.title) | holds(&offered.caption)
}

fn shown<'a>(choosing: &'a Choosing, query: &str) -> Vec<&'a Choice> {
    let found = choosing.listed().into_iter().filter(|offered| {
        let open = choosing.opened() == Some(offered.id.as_str());
        open | holds(offered, query)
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

/// A cell of a line of choices, the `at`th from its left of so many as wide as it. What the choice beside it opened
/// stands right under the line, so the cell is closed off from it.
fn beside<E: Styled + FluentBuilder>(
    cell: E,
    [at, across]: [usize; 2],
    closed_off: bool,
    ink: &Ink,
) -> E {
    cell.w(relative(1. / across as f32))
        .flex_none()
        .border_color(ink.line)
        .when(at > 0, |cell| cell.border_l_1())
        .when(closed_off, |cell| cell.border_b_1())
}

fn product_row(offered: &Choice, pick: impl Fn(&mut App) + 'static, ink: &Ink) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!(
            "founding-option/{}",
            offered.id
        )))
        .aria_description(offered.caption.clone())
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, _, cx| pick(cx))
        .child(
            sans(600, BODY)
                .min_w_0()
                .truncate()
                .child(offered.title.clone()),
        )
        .child(
            sans(400, SECONDARY)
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
        .children(mark.map(|mark| sans(500, BODY).child(on_the_line(icon(mark, lit)))))
        .child(
            sans(weight, BODY)
                .min_w_0()
                .truncate()
                .child(offered.title.clone()),
        )
        .child(
            sans(400, SECONDARY)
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
    let tick = sans(500, BODY).child(on_the_line(icon(mark, ink.ink)));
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
        .child(sans(500, BODY).min_w_0().child(offered.title.clone()));
    crate::a11y::keyboard(option, ink.ink).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Attached, CHOICE_H, Choice, Input, InputKind, NodeAt, Progress, Stage, Waiting};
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
            caption: "Your workspace will open without agents".into(),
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
        assert!(named(&shown, "Your workspace will open without agents"));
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
        assert!(error.is_none(), "an empty answer cannot be sent");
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
        assert!(!shown.iter().any(|(role, ..)| role == "TextInput"));
        let shown = ask(numbered(60, None), 2, &mut native);
        let (search, first) = (at(&shown, "Search all 59"), at(&shown, "Way 1"));
        assert!(search.1 <= first.0, "{shown:?}");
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
    fn choices_stand_side_by_side_before_any_of_them_is_out_of_sight(cx: &mut TestAppContext) {
        use gpui_kit::size;
        let (app, _, _, mut native) = open_console(founding(), cx);
        let mut attached = pond();
        attached.accept(heard(1, numbered(30, None)));
        let asked = Stage::Attached(Box::new(attached.clone()));
        let columns = |shown: &Drawn| {
            let ways = shown.iter().filter(|(_, name, _)| name.starts_with("Way "));
            let ways: Vec<[f32; 4]> = ways.map(|(.., bounds)| *bounds).collect();
            let abreast = ways.iter().filter(|way| way[1] == ways[0][1]).count();
            let lowest = ways.iter().map(|way| way[3]).fold(0., f32::max);
            (ways.len(), abreast, lowest)
        };
        let shown = show(asked.clone(), &app, &mut native);
        let (ways, abreast, lowest) = columns(&shown);
        assert_eq!((ways, abreast), (29, 3), "{shown:?}");
        assert!(lowest <= at(&shown, "Choose later").0, "{shown:?}");
        assert!(!named(&shown, "Search all 29"), "{shown:?}");

        press("Way 5", &mut native);
        attached.choosing[0].sent = Some("Way 5".into());
        attached.accept(heard(2, input("Its key", "Paste it", InputKind::Secret)));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        let key = at(&shown, "Its key");
        for (above, below) in [("Way 4", "Way 7"), ("Way 6", "Way 9")] {
            assert!(at(&shown, above).1 <= key.0, "{above} in {shown:?}");
            assert!(key.1 <= at(&shown, below).0, "{below} in {shown:?}");
        }

        native.simulate_resize(size(px(390.), px(844.)));
        let shown = show(asked, &app, &mut native);
        let (_, abreast, _) = columns(&shown);
        assert_eq!(abreast, 1, "{shown:?}");
        assert!(named(&shown, "Search all 29"), "{shown:?}");
    }

    #[gpui_kit::test]
    fn a_list_that_goes_on_shows_it_at_every_size_and_the_keys_move_it(cx: &mut TestAppContext) {
        use gpui_kit::{Bounds, size};
        let (app, _, root, mut native) = open_console(founding(), cx);
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        let scroll = launcher.read_with(&native, |launcher, _| launcher.choices.scroll.clone());
        let asked = |seen: u64, ways: usize| {
            let mut attached = pond();
            attached.accept(heard(seen, numbered(ways, None)));
            Stage::Attached(Box::new(attached))
        };
        let shows_a_bar = |native: &mut VisualTestContext| {
            let list = scroll.bounds();
            let strip = point(list.right() - px(16.), list.top());
            let strip = Bounds::from_corners(strip, list.bottom_right());
            native.update(|window, _| {
                let strip = strip.scale(window.scale_factor());
                let quads = window.painted_quads();
                quads.iter().any(|quad| {
                    strip.contains(&quad.bounds.origin) && strip.contains(&quad.bounds.center())
                })
            })
        };
        let ends_in_a_line = || {
            let foot = scroll.bounds().bottom() - scroll.offset().y;
            let mut lines = (0..200).map_while(|nth| scroll.bounds_for_item(nth));
            lines.any(|line| (line.top() + px(8.)..line.bottom() - px(8.)).contains(&foot))
        };
        show(asked(1, 4), &app, &mut native);
        assert!(!shows_a_bar(&mut native), "all of them are in sight");
        for (wide, high) in [(390., 844.), (640., 480.), (1440., 900.), (960., 604.)] {
            native.simulate_resize(size(px(wide), px(high)));
            for ways in [100, 75, 60] {
                let seen = (wide + high) as u64 + ways as u64;
                show(asked(seen, ways), &app, &mut native);
                let at = format!("{ways} at {wide}x{high}");
                assert!(scroll.max_offset().y > px(0.), "{at} all fit");
                assert!(ends_in_a_line(), "{at}: the box ends where a line does");
                assert!(shows_a_bar(&mut native), "{at}: no bar");
            }
        }
        for (key, to) in [
            ("down", 1.),
            ("down", 2.),
            ("up", 1.),
            ("up", 0.),
            ("up", 0.),
        ] {
            native.simulate_keystrokes(key);
            drawn(&mut native);
            assert_eq!(scroll.offset().y, px(-to * CHOICE_H), "after {key}");
        }
        native.simulate_keystrokes("pagedown");
        drawn(&mut native);
        assert!(scroll.offset().y < px(-CHOICE_H) && ends_in_a_line());
    }

    #[gpui_kit::test]
    fn what_is_typed_as_the_choices_come_up_finds_one_and_enter_opens_it(cx: &mut TestAppContext) {
        let (app, _, root, mut native) = open_console(founding(), cx);
        let mut attached = pond();
        attached.accept(heard(1, numbered(60, None)));
        show(Stage::Attached(Box::new(attached)), &app, &mut native);
        native.simulate_keystrokes("enter");
        assert_eq!(sent(&app, &native), None, "nothing was looked for");
        native.simulate_input("way 42");
        native.simulate_keystrokes("enter");
        assert_eq!(sent(&app, &native).as_deref(), Some("Way 42"));
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        native.simulate_keystrokes("tab");
        app.net.founding.update(&mut native, |_, cx| cx.notify());
        drawn(&mut native);
        native.update(|window, cx| {
            let search = &launcher.read(cx).fields.search;
            assert!(!search.focused(window, cx), "the keys were taken back");
        });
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
        press("Start a workspace", &mut native);
        assert!(named(&drawn(&mut native), "Next"));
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
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        native.simulate_keystrokes("tab");
        assert!(!takes_the_keys(&mut native), "Tab did not leave the field");
        app.net.founding.update(&mut native, |_, cx| cx.notify());
        assert!(
            !takes_the_keys(&mut native),
            "taken after the person left the field"
        );
    }

    fn signed_in(name: &str) -> ducktape_host::backend::NetworkRecord {
        use ducktape_host::backend::{Holder, NetworkRecord};
        NetworkRecord {
            signed_in: true,
            account: Some(2),
            holder: Some(Holder {
                key: "local".into(),
                name: name.into(),
            }),
            ..NetworkRecord::default()
        }
    }

    #[test]
    fn a_name_for_a_new_workspace_is_never_a_guess_between_two_accounts() {
        let mut known = ducktape_host::session::KnownState::default();
        assert_eq!(known.name_in_common(), None);
        let mut left = signed_in("Bea");
        left.signed_in = false;
        known.networks = vec![left, signed_in("Ada"), signed_in("Ada")];
        assert_eq!(known.name_in_common(), Some("Ada"));
        known.networks.push(signed_in("Bee"));
        assert_eq!(known.name_in_common(), None);
    }

    #[gpui_kit::test]
    fn a_workspace_is_named_before_its_first_person_and_back_keeps_both(cx: &mut TestAppContext) {
        let mut seed = founding();
        seed.known.networks = vec![signed_in("Ada")];
        let (app, _, root, mut native) = open_console(seed, cx);
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        let shown = show(Stage::Names, &app, &mut native);
        assert!(named(&shown, "Workspace name"));
        assert!(!named(&shown, "Your name"));
        assert!(!named(&shown, "Start"));
        native.simulate_input("cedar");
        native.simulate_keystrokes("enter");
        let shown = drawn(&mut native);
        assert!(named(&shown, "What should people call you?"), "{shown:?}");
        assert!(named(
            &shown,
            "People in cedar will see this name. You can change it later."
        ));
        assert!(!named(&shown, "Workspace name"));
        assert!(named(&shown, "Start"));
        app.net.founding.update(&mut native, |_, cx| cx.notify());
        let profile = |native: &mut VisualTestContext| {
            native.update(|window, cx| {
                let field = &launcher.read(cx).fields.founder_name;
                assert!(field.focused(window, cx));
                field.state.read(cx).value().to_string()
            })
        };
        assert_eq!(profile(&mut native), "Ada");
        for edited in ["Luna", ""] {
            native.update(|window, cx| {
                launcher.update(cx, |launcher, cx| {
                    launcher
                        .fields
                        .founder_name
                        .set(edited.to_owned(), window, cx);
                })
            });
            press("Back", &mut native);
            native.update(|window, cx| {
                let field = &launcher.read(cx).fields.network_name;
                assert!(field.focused(window, cx));
                assert_eq!(&*field.state.read(cx).value(), "cedar");
            });
            press("Next", &mut native);
            assert_eq!(profile(&mut native), edited);
        }
        press("Start", &mut native);
        assert!(named(&drawn(&mut native), "Your name"));
        app.net.founding.read_with(&native, |founding, _| {
            assert_eq!(founding.get().stage, Stage::Names);
            assert!(founding.get().network.is_empty());
        });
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
        let refusal = "Only lowercase letters, digits and hyphens.";
        typed("My Net", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, refusal), "{shown:?}");
        press("Next", &mut native);
        assert!(!named(&drawn(&mut native), "Your name"));
        let founding = app.net.founding.clone();
        let stage = founding.read_with(&native, |founding, _| founding.get().stage.clone());
        assert_eq!(stage, Stage::Names, "the refused name was sent on");
        typed("my-net", &mut native);
        let shown = drawn(&mut native);
        assert!(!named(&shown, refusal), "{shown:?}");
        assert!(
            named(&shown, "Lowercase letters, digits and hyphens."),
            "{shown:?}"
        );
    }

    #[gpui_kit::test]
    fn a_failure_entering_setup_is_visible_above_the_questions(cx: &mut TestAppContext) {
        use crate::shell::layers::tests::is_in_sight;
        use ducktape_host::locale::Phrase;
        use ducktape_host::session::FoundingError;
        let mut seed = founding();
        seed.known.networks = vec![signed_in("Ada")];
        let (app, _, _, mut native) = open_console(seed, cx);
        native.simulate_resize(gpui_kit::size(px(720.), px(480.)));
        let state = FoundingState {
            stage: Stage::Names,
            place: NodeAt::Elsewhere,
            here: true,
            error: Some(FoundingError::Other(Phrase::as_is("The disk is full."))),
            ..FoundingState::default()
        };
        app.net
            .founding
            .update(&mut native, |founding, cx| founding.seed(state, cx));
        drawn(&mut native);
        let shown = drawn(&mut native);
        assert!(is_in_sight("founding-error", &mut native), "{shown:?}");
        assert!(
            shown
                .iter()
                .any(|(role, name, _)| role == "Alert" && name == "The disk is full."),
            "{shown:?}"
        );
        assert!(at(&shown, "The disk is full.").1 <= at(&shown, "Workspace name").0);
    }

    #[gpui_kit::test]
    fn each_refusal_shows_the_field_and_its_instruction_and_typing_keeps_them_in_place(
        cx: &mut TestAppContext,
    ) {
        use crate::shell::layers::tests::is_in_sight;
        let (app, _, root, mut native) = open_console(founding(), cx);
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        native.simulate_resize(gpui_kit::size(px(720.), px(480.)));
        let state = FoundingState {
            stage: Stage::Names,
            place: NodeAt::Elsewhere,
            here: true,
            ..FoundingState::default()
        };
        app.net
            .founding
            .update(&mut native, |founding, cx| founding.seed(state, cx));
        drawn(&mut native);
        drawn(&mut native);
        native.simulate_input("cedar");
        let check = |field: &str, reason: &str, words: &str, native: &mut VisualTestContext| {
            let shown = drawn(native);
            assert!(is_in_sight(field, native), "{shown:?}");
            assert!(is_in_sight(reason, native), "{shown:?}");
            let (_, _, [_, top, _, bottom]) = shown
                .iter()
                .find(|(role, name, _)| role == "Alert" && name == words)
                .unwrap_or_else(|| panic!("{shown:?}"));
            assert!(
                *top < *bottom && *bottom <= at(&shown, "Next").0,
                "{shown:?}"
            );
        };
        let address = |native: &mut VisualTestContext| {
            check(
                "setup-endpoint/field",
                "setup-endpoint-refused",
                "On the other computer, copy the address that ducktape run shows next to Address.",
                native,
            );
            native.update(|window, cx| {
                assert!(launcher.read(cx).fields.setup_endpoint.focused(window, cx))
            });
        };
        press("Next", &mut native);
        address(&mut native);
        launcher.update(&mut native, |launcher, cx| {
            launcher.workspace_scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        });
        drawn(&mut native);
        assert!(!is_in_sight("setup-endpoint-refused", &mut native));
        press("Next", &mut native);
        address(&mut native);
        let type_one = |field: &str, letter: &str, native: &mut VisualTestContext| {
            let input = |shown: &Drawn| {
                shown
                    .iter()
                    .find(|(role, name, _)| role == "TextInput" && name == field)
                    .unwrap_or_else(|| panic!("no {field} input in {shown:?}"))
                    .2
            };
            let before = input(&drawn(native));
            native.simulate_input(letter);
            let after = drawn(native);
            assert!(after.iter().all(|(role, ..)| role != "Alert"), "{after:?}");
            assert_eq!(input(&after), before);
        };
        type_one("Computer address", "h", &mut native);
        native.simulate_input("ttps://cedar.invalid");
        native.simulate_keystrokes("enter");
        check(
            "setup-code/field",
            "setup-code-refused",
            "Enter the 32 letters and digits in the setup code shown by ducktape run.",
            &mut native,
        );
        native
            .update(|window, cx| assert!(launcher.read(cx).fields.setup_code.focused(window, cx)));
        type_one("Setup code", "A", &mut native);
        press("Next", &mut native);
        app.net.founding.update(&mut native, |founding, cx| {
            founding.pick_place(NodeAt::Here, cx)
        });
        let shown = drawn(&mut native);
        assert!(!named(&shown, "Setup code"));
        assert!(shown.iter().all(|(role, ..)| role != "Alert"));
        app.net.founding.update(&mut native, |founding, cx| {
            founding.pick_place(NodeAt::Elsewhere, cx)
        });
        assert!(drawn(&mut native).iter().all(|(role, ..)| role != "Alert"));
    }

    #[gpui_kit::test]
    fn a_long_name_opens_at_its_beginning_without_losing_the_end(cx: &mut TestAppContext) {
        let (app, _, root, mut native) = open_console(founding(), cx);
        native.simulate_resize(gpui_kit::size(px(390.), px(844.)));
        show(Stage::Names, &app, &mut native);
        native.simulate_input("cedar");
        press("Next", &mut native);
        let name = "alexandria".repeat(10);
        native.simulate_input(&name);
        drawn(&mut native);
        let launcher = root.read_with(&native, |root, _| root.launcher().clone());
        let profile = launcher.read_with(&native, |launcher, _| {
            launcher.fields.founder_name.state.clone()
        });
        assert!(profile.read_with(&native, |input, _| input.scroll_offset().x < px(0.)));
        press("Back", &mut native);
        press("Next", &mut native);
        profile.read_with(&native, |input, _| {
            assert_eq!(&*input.value(), name.as_str());
            assert_eq!(input.scroll_offset().x, px(0.));
            assert_eq!(input.selected_range(), 0..0);
        });
    }

    #[gpui_kit::test]
    fn choosing_another_computer_brings_both_of_its_fields_into_view(cx: &mut TestAppContext) {
        use crate::shell::layers::tests::is_in_sight;
        let (app, _, _, mut native) = open_console(founding(), cx);
        native.simulate_resize(gpui_kit::size(px(720.), px(480.)));
        let state = FoundingState {
            stage: Stage::Names,
            here: true,
            ..FoundingState::default()
        };
        app.net
            .founding
            .update(&mut native, |founding, cx| founding.seed(state, cx));
        drawn(&mut native);
        drawn(&mut native);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        native.simulate_keystrokes("tab");
        drawn(&mut native);
        native.simulate_keystrokes("down");
        let shown = drawn(&mut native);
        assert!(
            is_in_sight("setup-endpoint/field", &mut native),
            "{shown:?}"
        );
        assert!(is_in_sight("setup-code/field", &mut native), "{shown:?}");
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
        assert_eq!(names(NodeAt::Elsewhere, false), [false, true]);
        assert_eq!(names(NodeAt::Elsewhere, true), [true, true]);
    }

    #[gpui_kit::test]
    fn a_founding_under_way_is_left_without_removing_it(cx: &mut TestAppContext) {
        let (app, _, _, mut native) = open_console(founding(), cx);
        let mut attached = pond();
        attached.accept(heard(1, Waiting::Working));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        assert!(named(&shown, "Creating your workspace"), "{shown:?}");
        assert!(named(&shown, "Another computer"), "{shown:?}");
        press("Leave", &mut native);
        assert!(named(&drawn(&mut native), "Welcome to Ducktape"));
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
                "Your first pages aren't there yet",
                "First things to do",
                Progress::Failed,
            ),
        ];
        let stopped = Waiting::Stopped {
            why: "The account is at its limit".into(),
            node: vec![3; 32],
        };
        attached.accept(at_steps(1, steps, stopped));
        let shown = show(Stage::Attached(Box::new(attached)), &app, &mut native);
        let missing = at(&shown, "Your first pages aren't there yet");
        let why = at(&shown, "The account is at its limit");
        assert!(missing.1 <= why.0, "{missing:?} {why:?}");
        for wanted in ["pond", "Open workspace", "Try again"] {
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
            named(&shown, "Stop running it here and delete its files"),
            "{shown:?}"
        );
        assert!(computer.removed().is_empty(), "deleted before the confirm");
        press("End and remove", &mut native);
        assert_eq!(computer.removed(), vec![Step::Node("/nodes/a".into())]);
    }
}
