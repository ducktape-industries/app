//! The founding's screens, drawn from its stage: the names and where the node runs; where that is another
//! computer, the words that bring the founder back; and the network being made, with what it asks on the way.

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
                caption: t.says("A node of your own.", "나만의 노드."),
                now: None,
                footer: Footer {
                    actions: sheet.verbs,
                    ..Footer::default()
                },
                label: t.says("Removing", "제거"),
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
            _ if walk::asks_words(&state) => self.words(window, cx),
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
        body.extend(error.map(|error| alert("founding-error", error.of(t).clone(), &ink)));
        let at = walk::shown(&state).at;
        self.frame(
            LauncherScreen {
                id: at.id(),
                caption: t.says("A node of your own.", "나만의 노드."),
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
                    let back = t.says("Back", "뒤로");
                    footer.back = Some(("founding-back", back, Box::new(act)));
                }
                Course::Leave => {
                    let leave = t.says("Leave", "나가기");
                    let kind = Kind::Secondary;
                    let leave = ink::button("founding-leave", leave, kind, act, false, ink);
                    footer.links.push(leave);
                }
                Course::Remove => {
                    let remove = t.says("Remove this node", "이 노드 제거");
                    let remove = ink::link_running("founding-remove", remove, act, true, ink);
                    footer.links.push(remove);
                }
                Course::Forget => {
                    let forget = t.says("Give up this founding", "그만 만들기");
                    let forget = ink::link_running("founding-forget", forget, act, true, ink);
                    footer.links.push(forget);
                }
                Course::OpenDesk => {
                    let desk = t.says("Open the desk", "데스크 열기");
                    let kind = Kind::Secondary;
                    let desk = ink::button("founding-open-desk", desk, kind, act, press, ink);
                    footer.actions.insert(0, desk);
                }
                Course::WithoutWords => {
                    let without = t.says("Go in without them", "단어 없이 들어가기");
                    let kind = Kind::Secondary;
                    let without =
                        ink::button("founding-without-words", without, kind, act, press, ink);
                    footer.actions.insert(0, without);
                }
                Course::StartOver => {
                    let over = t.says("Start over", "처음부터 다시");
                    let kind = Kind::Primary;
                    let over = ink::button("founding-start-over", over, kind, act, press, ink);
                    footer.actions.push(over);
                }
                Course::TryAgain | Course::RetryStep => {
                    let press = match course {
                        Course::TryAgain => Press::Ready,
                        _ => press,
                    };
                    let again = t.says("Try again", "다시 시도");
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
                t.says(
                    "Only lowercase letters, digits and -.",
                    "영문 소문자, 숫자, -만 됩니다.",
                ),
            )
        });
        let network = Typed {
            key: "network-name",
            label: t.says("Network name", "네트워크 이름"),
            titled: true,
            mono: false,
            caption: Some(t.says(
                "Lowercase letters, digits and -.",
                "영문 소문자, 숫자, -를 씁니다.",
            )),
        };
        let founder = Typed {
            key: "founder-name",
            label: t.says("Your name", "내 이름"),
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
            t.says("Found", "만들기"),
            Kind::Primary,
            self.confirm(),
            press,
            &ink,
        );
        Shown {
            headline: t.says("Found a network", "네트워크를 만듭니다"),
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
                t.says("This computer", "이 컴퓨터"),
                t.says(
                    "Turned off, it stops the network; lost, it takes the network along.",
                    "꺼 두면 네트워크도 멈추고, 이 컴퓨터를 잃으면 함께 사라집니다.",
                ),
            ),
            place(
                NodeAt::Elsewhere,
                "place-elsewhere",
                t.says("Another computer", "다른 컴퓨터"),
                t.says(
                    "A node you started with ducktape run, like a server that is always on.",
                    "늘 켜 두는 서버처럼, ducktape run으로 켠 노드를 씁니다.",
                ),
            ),
        ];
        let asked = t.says("Where will it run?", "어디서 돌릴까요?");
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
            label: t.says("Node address", "노드 주소"),
            titled: true,
            mono: true,
            caption: None,
        };
        let code = Typed {
            key: "setup-code",
            label: t.says("Setup code", "설정 코드"),
            titled: true,
            mono: true,
            caption: Some(t.says(
                "Only someone holding this code can found the network.",
                "이 코드를 가진 사람만 네트워크를 만들 수 있습니다.",
            )),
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

    fn words(&self, window: &mut Window, cx: &App) -> Shown {
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let (headline, lead) = match self.account.read(cx).get().quiz {
            Some(_) => (
                t.says("Fill in the three blanks", "빈칸 세 개를 채우세요"),
                t.says(
                    "Look at your paper and fill in the three blanks. It goes on by itself once they are right.",
                    "적어 둔 종이를 보고 빈칸 세 개를 채우세요. 다 맞으면 저절로 넘어갑니다.",
                ),
            ),
            None => (
                t.says("Write these words down", "이 단어들을 적어 두세요"),
                t.says(
                    "The network is on another computer, so these words bring you back even if you lose this device. Whoever knows them can get in: write them on paper and keep it to yourself.",
                    "네트워크는 다른 컴퓨터에 있어, 이 기기를 잃어도 이 단어로 다시 들어옵니다. 단어를 아는 사람은 누구나 들어올 수 있으니, 종이에 적어 혼자만 보세요.",
                ),
            ),
        };
        let put_off = t.says(
            "Write them later, and a notice on your desk brings you back to it.",
            "나중에 적기를 누르면 데스크의 알림에서 다시 적을 수 있습니다.",
        );
        let put_off = note("founding-words-put-off", put_off, ink.muted).into_any_element();
        let later = ink::button(
            "founding-words-later",
            t.says("Write them later", "나중에 적기"),
            Kind::Secondary,
            self.on_founding(Founding::words_later),
            false,
            &ink,
        );
        let sheet = self.words_sheet(window, cx, &ink);
        Shown {
            headline,
            lead: Some(lead),
            body: sheet.into_iter().chain([put_off]).collect(),
            actions: vec![later, self.words_act(Kind::Primary, cx, &ink)],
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
                let found = t.says(format!("Found {network}"), format!("{network} 만들기"));
                let lead = t.says(
                    "This device makes the founder's key and signs the network's first steps.",
                    "이 기기가 창립자 키를 만들고 네트워크의 첫 단계에 서명합니다.",
                );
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
        let sign_in = t.says("Sign in", "로그인");
        match &input.kind {
            InputKind::Choose { .. } => Vec::new(),
            InputKind::Text { .. } => {
                let typed = untitled("founding-answer", false);
                let next = t.says("Next", "다음");
                vec![self.answer(&fields.answer, typed, next, window, cx)]
            }
            InputKind::Secret => {
                let typed = untitled("founding-secret", true);
                vec![self.answer(&fields.secret, typed, sign_in, window, cx)]
            }
            InputKind::Open { .. } if !pasted => {
                let waits = t.says(
                    "Waiting for you to sign in on the page",
                    "페이지에서 로그인하기를 기다리는 중",
                );
                vec![under_way("founding-page", waits, ink)]
            }
            InputKind::Open { back, .. } => {
                let typed = match back.is_empty() {
                    true => untitled("founding-pasted", true),
                    false => Typed {
                        titled: true,
                        label: t.says(
                            "The address of the page the sign-in ended on",
                            "로그인이 끝난 페이지의 주소",
                        ),
                        ..untitled("founding-pasted", true)
                    },
                };
                vec![self.answer(&fields.pasted, typed, sign_in, window, cx)]
            }
            InputKind::ModelAccount { .. } => {
                let older = t.says(
                    "This node asks for a model account the way older apps answered. Update the node, then start again.",
                    "이 노드는 예전 앱 방식으로 모델 계정을 묻습니다. 노드를 업데이트한 뒤 다시 시작하세요.",
                );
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
                    true => self.many(choices, &choosing.chosen, &ink),
                    false => self.one_of(choosing, window, cx, &ink),
                };
                let press = match self.founding.read(cx).get().busy {
                    true => Press::Busy,
                    false => Press::from(choosing.chosen.is_empty()),
                };
                let next = ink::button(
                    "founding-next",
                    t.says("Next", "다음"),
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
                        t.says("Open the sign-in page", "로그인 페이지 열기"),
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
                        t.says("Choose another way", "다른 방법 고르기"),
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
            let checking = Tongue::of(cx).says("Checking", "확인하는 중");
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
                t.says("Open the page again", "페이지 다시 열기"),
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
            .items_baseline()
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

    fn many(&self, choices: &[Choice], chosen: &[String], ink: &Ink) -> AnyElement {
        let rows = choices.iter().map(|offered| {
            let picked = chosen.contains(&offered.id);
            option(offered, picked, self.choose(&offered.id), ink)
        });
        div()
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
                label: Tongue::of(cx).says("Search", "검색"),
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
    let why = gone.map(|why| why.of(t).clone()).or(said);
    let refused = match &state.stage {
        Stage::Attached(attached) => attached.refused.as_ref(),
        _ => None,
    };
    let why = why.map(|why| alert("founding-stopped", why, ink));
    let refused = refused.map(|why| alert("founding-refused", why.of(t).clone(), ink));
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
    let copy = copy_button(
        "founding-copy-link",
        t.says("Copy link", "링크 복사"),
        url.clone(),
        ink,
    );
    let name = t.says("Copy link to the sign-in page", "로그인 페이지 링크 복사");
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
        let missed = Tongue::of(cx).says(
            format!("Nothing matches \u{201c}{query}\u{201d}"),
            format!("\u{201c}{query}\u{201d}에 맞는 항목이 없습니다"),
        );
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
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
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
    div()
        .id(SharedString::from(format!(
            "founding-option/{}",
            offered.id
        )))
        .w(px(200.))
        .px(px(12.))
        .py(px(8.))
        .flex()
        .items_baseline()
        .gap(px(10.))
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .on_click(move |_, _, cx| pick(cx))
        .child(sans(500, 14.).child(on_the_line(icon(mark, ink.ink))))
        .child(sans(500, 14.).min_w_0().child(offered.title.clone()))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Attached, Choice, Input, InputKind, NodeAt, Progress, Stage, Waiting};
    use crate::shell::entities::{Entities, Screen};
    use crate::shell::layers::tests::{Seed, WINDOW, drawn, named, open_console, press};
    use ducktape_host::session::{FoundingState, Heard, Part, Step, WordsStand};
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
        let shown = show(Stage::Attached(attached.clone()), &app, &mut native);
        assert!(named(&shown, "The network opens without agents"));
        assert!(!named(&shown, "Next"), "a press answers: {shown:?}");
        press("Claude", &mut native);
        assert_eq!(sent(&app, &native).as_deref(), Some("Claude"));
        let shown = drawn(&mut native);
        assert!(named(&shown, "Checking"), "{shown:?}");

        attached.choosing[0].sent = Some("Claude".into());
        attached.accept(heard(2, ways()));
        let shown = show(Stage::Attached(attached.clone()), &app, &mut native);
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
        let shown = show(Stage::Attached(attached.clone()), &app, &mut native);
        assert!(named(&shown, "Checking"), "{shown:?}");
        attached.accept(heard(
            4,
            input("Its key", "Paste it here", InputKind::Secret),
        ));
        let shown = show(Stage::Attached(attached), &app, &mut native);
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
        show(Stage::Attached(attached), &app, &mut native);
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
            show(Stage::Attached(attached), &app, native)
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
        let shown = show(Stage::Attached(led), &app, &mut native);
        assert!(named(&shown, "Open the page again"), "{shown:?}");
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
            show(Stage::Attached(attached), &app, &mut native);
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
            show(Stage::Attached(attached), &app, native)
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
        let shown = show(Stage::Attached(attached), &app, &mut native);
        assert!(named(&shown, "Making your network"), "{shown:?}");
        assert!(named(&shown, "Another computer"), "{shown:?}");
        press("Leave", &mut native);
        assert!(named(&drawn(&mut native), "Connect to a network"));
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
        let shown = show(Stage::Attached(attached), &app, &mut native);
        let missing = at(&shown, "chief hasn't greeted you yet");
        let why = at(&shown, "The account is at its limit");
        assert!(missing.1 <= why.0, "{missing:?} {why:?}");
        for wanted in ["pond", "Open the desk", "Try again"] {
            assert!(named(&shown, wanted), "{wanted} in {shown:?}");
        }
    }

    #[gpui_kit::test]
    fn the_words_stand_before_anything_the_founding_asks_and_are_checked_in_their_places(
        cx: &mut TestAppContext,
    ) {
        let words = "river lamp cotton ocean ladder window candle garden";
        let seed = Seed {
            phrase: Some(crate::shell::entities::Secret::from(words.to_owned())),
            ..founding()
        };
        let (app, _, _, mut native) = open_console(seed, cx);
        let mut attached = pond();
        attached.accept(heard(1, choices("Which AI?", &["Claude"], None)));
        let state = |words: WordsStand| FoundingState {
            stage: Stage::Attached(attached.clone()),
            words,
            ..FoundingState::default()
        };
        let founding = app.net.founding.clone();
        let seeded = |words: WordsStand, native: &mut VisualTestContext| {
            let state = state(words);
            founding.update(native, |founding, cx| founding.seed(state, cx));
            drawn(native);
            drawn(native)
        };
        let shown = seeded(WordsStand::ToWrite, &mut native);
        assert!(named(&shown, "Write these words down"), "{shown:?}");
        assert!(named(&shown, "Write them later"), "{shown:?}");
        assert!(!named(&shown, "Claude"), "{shown:?}");
        press("I wrote them down", &mut native);
        let account = app.net.account.clone();
        let quiz = account.read_with(&native, |account, _| account.get().quiz);
        let shown = drawn(&mut native);
        for asked in quiz.expect("the words are asked back") {
            let blank = format!("Word {}", asked + 1);
            assert!(named(&shown, &blank), "{blank} in {shown:?}");
        }
        press("See the words again", &mut native);
        let quiz = account.read_with(&native, |account, _| account.get().quiz);
        assert_eq!(quiz, None);
        let shown = seeded(WordsStand::Written, &mut native);
        assert!(named(&shown, "Claude"), "{shown:?}");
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
        let shown = show(Stage::Attached(attached.clone()), &app, &mut native);
        assert!(!named(&shown, asks), "{shown:?}");
        let last = || vec![network(Progress::Done), team(Progress::Running)];
        attached.accept(at_steps(2, last(), Waiting::Working));
        let shown = show(Stage::Attached(attached.clone()), &app, &mut native);
        assert!(named(&shown, "chief is writing"), "{shown:?}");
        assert!(named(&shown, asks), "{shown:?}");
        let card = shown.iter().find(|(_, name, _)| name == "Sidebar");
        let (_, _, [left, top, ..]) = card.expect("a card for each layout");
        let card = point(px(left + 20.), px(top + 20.));
        native.simulate_click(card, gpui_kit::Modifiers::none());
        assert_eq!(chosen(&native), Some(crate::backend::Layout::Sidebar));
        attached.accept(at_steps(3, last(), Waiting::Working));
        let shown = show(Stage::Attached(attached), &app, &mut native);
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
