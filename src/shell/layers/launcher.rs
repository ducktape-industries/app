//! The launcher: everything before the desk, in a smaller window of its
//! own size — reaching a node, this device's key, its recovery phrase, the
//! account on the network, and once, where the programs sit. A drawing on
//! the left, one column to read on the right, the way a game client signs
//! in before its main window.
//!
//! Two different things happen here, one after the other. The KEY is this
//! device's: kept by the system and opened on its own; it never leaves the
//! device. The ACCOUNT is the network's: created for that key, or one this
//! key joins (another device, a passkey or a recovery key consents).
//!
//! Every screen is ported from its board on the design canvas, element by
//! element, out of `ink`'s pieces.
//!
//! `LauncherLayer` is the console's view of it, over the entities it reads
//! (`Screen`, `Session`, `Account`, `Prefs`). Its fields own what is typed;
//! its figure, which the root draws over the well laid out here, is written
//! from its observers and, a frame after a screen change, from a next-frame
//! callback; never from a draw. What a
//! screen asks of the app is one call on `Session` or `Account`
//! (`on_session`, `on_account`), a typed secret going in the call; opening
//! a network is one call on `Windows` (`on_windows`), its one owner.

use super::super::entities::{
    Account, Entities, Founding, Known, Net, NetworkShown, Observed, Overlay, Overlays, Prefs,
    Progress, Screen, Session, Slice, Teardown, WayBack, Windows,
};
use super::super::figure::Figure;
use super::super::ink::{self, *};
use super::super::spin::Spin;
use super::super::{WindowKey, theme};
use super::fields::NativeInput;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{InputKind, LocalNodes, Stage, Step, Waiting};
use ducktape_host::word_places::WordPlaces;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

mod account;
mod away;
mod connect;
mod founding;
mod key;
mod layout;
mod made;
mod recovery;
mod walk;

pub(in crate::shell) const LAUNCHER_SIZE: (f32, f32) = (960., 640.);

const COLUMN_MIN: f32 = 440.;

const FIGURE_W: f32 = 300.;

const _: () = assert!(LAUNCHER_SIZE.0 >= FIGURE_W + COLUMN_MIN);

fn narrow(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < FIGURE_W + COLUMN_MIN
}

fn sides(window: &Window) -> f32 {
    (f32::from(window.viewport_size().width) / 12.).clamp(16., 40.)
}

type Back = (&'static str, Words, Box<dyn Fn(&mut App)>);

fn rail(walked: &walk::Walk, now: Option<Words>, ink: &Ink, t: Tongue) -> Stateful<Div> {
    let at = walked.path.iter().position(|phase| *phase == walked.at);
    let at = at.unwrap_or_default();
    let phases = walked.path.iter().enumerate().map(|(nth, phase)| {
        let (here, phase) = (nth == at, phase.name(t));
        let place = nth.cmp(&at);
        let stands = match place {
            std::cmp::Ordering::Less => t.says("done", "끝남"),
            std::cmp::Ordering::Equal => t.says("now", "지금"),
            std::cmp::Ordering::Greater => t.says("to come", "남음"),
        };
        let (mark, color, weight) = match place {
            std::cmp::Ordering::Less => (icon("icons/circle-check.svg", ink.ok), ink.ink, 400),
            std::cmp::Ordering::Equal => (icon("icons/circle-dot.svg", ink.ink), ink.ink, 600),
            std::cmp::Ordering::Greater => (icon("icons/circle.svg", ink.muted), ink.muted, 400),
        };
        let name = match walked.network.filter(|_| here) {
            Some(network) => Words::as_is(format!("{phase} · {network}")),
            None => phase,
        };
        let now = now.clone().filter(|_| here);
        let said = [Some(name.clone()), Some(stands), now.clone()];
        let said = Words::joined(said.into_iter().flatten(), ", ");
        crate::a11y::read_as(div().id(SharedString::from(format!("flow/{nth}"))), said)
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(12.))
                    .child(sans(weight, 15.).child(on_the_line(mark)))
                    .child(sans(weight, 15.).text_color(color).child(name)),
            )
            .children(now.map(|now| sans(400, 13.).pl(px(28.)).text_color(ink.muted).child(now)))
    });
    div()
        .id("flow")
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(tag(
            "flow-path",
            t.says("Founding a network", "네트워크 만들기"),
            ink,
        ))
        .children(phases)
}

fn row(title: Words, caption: Words, progress: Progress) -> Step {
    Step {
        title: title.into(),
        caption: caption.into(),
        progress,
        about: String::new(),
        parts: Vec::new(),
    }
}

fn progress(label: Words, steps: &[Step], ink: &Ink, t: Tongue) -> AnyElement {
    let done = steps
        .iter()
        .filter(|step| matches!(step.progress, Progress::Done))
        .count();
    let filled = match steps.len() {
        0 => 0.,
        all => done as f32 / all as f32,
    };
    let said = t.says(
        format!("{label} · {done} of {} done", steps.len()),
        format!("{label} · {}개 중 {done}개 완료", steps.len()),
    );
    div()
        .id("progress")
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(sans(500, 13.).child(status("progress/said", said)))
        .child(
            div()
                .h(px(4.))
                .w_full()
                .bg(ink.line)
                .child(div().h_full().w(relative(filled)).bg(ink.ink)),
        )
        .into_any_element()
}

fn named(progress: Progress, ink: &Ink) -> (Hsla, u16) {
    match progress {
        Progress::Waiting => (ink.muted, 400),
        Progress::Done => (ink.ink, 400),
        Progress::Running | Progress::Failed => (ink.ink, 500),
    }
}

fn progress_mark(progress: Progress, size: f32, ink: &Ink) -> Div {
    let lit = match progress {
        Progress::Done => ink.ok,
        Progress::Running => ink.ink,
        Progress::Waiting => ink.muted,
        Progress::Failed => ink.danger,
    };
    let mark = match progress {
        Progress::Done => icon("icons/circle-check.svg", lit).into_any_element(),
        Progress::Running => spinner("mark", lit),
        Progress::Waiting => icon("icons/circle.svg", lit).into_any_element(),
        Progress::Failed => icon("icons/circle-x.svg", lit).into_any_element(),
    };
    sans(400, size).child(on_the_line(mark))
}

/// Where a step stands, which its mark alone draws.
fn stands(progress: Progress, t: Tongue) -> Words {
    match progress {
        Progress::Waiting => t.says("to come", "남음"),
        Progress::Running => t.says("under way", "하는 중"),
        Progress::Done => t.says("done", "끝남"),
        Progress::Failed => t.says("failed", "실패"),
    }
}

fn step_rows<'a>(
    steps: &'a [Step],
    ink: &'a Ink,
    t: Tongue,
) -> impl Iterator<Item = AnyElement> + 'a {
    steps.iter().enumerate().map(move |(nth, step)| {
        let (color, weight) = named(step.progress, ink);
        let caption = (!step.caption.is_empty()).then(|| Words::as_is(step.caption.clone()));
        let said = [
            Some(Words::as_is(step.title.clone())),
            Some(stands(step.progress, t)),
            caption,
        ];
        let said = Words::joined(said.into_iter().flatten(), ", ");
        crate::a11y::read_as(div().id(SharedString::from(format!("step/{nth}"))), said)
            .flex()
            .items_baseline()
            .gap(px(12.))
            .py(px(12.))
            .border_b_1()
            .border_color(ink.line)
            .child(
                progress_mark(step.progress, 15., ink)
                    .debug_selector(move || format!("step/{nth}/mark")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        sans(weight, 15.)
                            .debug_selector(move || format!("step/{nth}/label"))
                            .text_color(color)
                            .child(step.title.clone()),
                    )
                    .children((!step.caption.is_empty()).then(|| {
                        sans(400, 13.)
                            .text_color(ink.muted)
                            .child(step.caption.clone())
                    })),
            )
            .into_any_element()
    })
}

#[derive(Default)]
struct Footer {
    back: Option<Back>,
    links: Vec<AnyElement>,
    nudge: Option<Words>,
    actions: Vec<AnyElement>,
}

impl Footer {
    fn draw(self, ink: &Ink, window: &Window) -> Option<Div> {
        let Footer {
            back,
            links,
            nudge,
            actions,
        } = self;
        let empty = back.is_none() && links.is_empty() && nudge.is_none() && actions.is_empty();
        if empty {
            return None;
        }
        let back = back.map(|(key, text, run)| {
            let shown = crate::a11y::said_otherwise(div()).child(format!("← {text}"));
            button_named(key, shown, text, Kind::Secondary, run, ink)
        });
        let nudge = nudge.map(|nudge| {
            sans(400, 13.)
                .text_color(ink.muted)
                .child(words("nudge", nudge))
        });
        let (above, beside) = match narrow(window) {
            true => (nudge, None),
            false => (None, nudge),
        };
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .children(back)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .min_w_0()
                    .items_center()
                    .gap(px(20.))
                    .children(links),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_end()
                    .children(beside),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .min_w_0()
                    .justify_end()
                    .items_center()
                    .gap(px(12.))
                    .children(actions),
            );
        Some(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(12.))
                .px(px(sides(window)))
                .py(px(16.))
                .border_t_1()
                .border_color(ink.line)
                .children(above)
                .child(row),
        )
    }
}

struct LauncherScreen {
    id: &'static str,
    caption: Words,
    now: Option<Words>,
    footer: Footer,
    label: Words,
    headline: Words,
    lead: Option<Words>,
    body: Vec<AnyElement>,
}

fn figure(screen: Screen) -> Figure {
    match screen {
        Screen::Connect | Screen::Founding | Screen::Layout | Screen::Desk => Figure::Roll,
        Screen::Unlock { .. } => Figure::Ring,
        Screen::Phrase | Screen::Recover { .. } => Figure::Card,
        Screen::Account { .. } => Figure::Pair,
    }
}

pub(in crate::shell) struct Fields {
    pub(in crate::shell) endpoint: NativeInput,
    pub(in crate::shell) password: NativeInput,
    places: Entity<WordPlaces>,
    pub(in crate::shell) words: [NativeInput; 3],
    pub(in crate::shell) name: NativeInput,
    pub(in crate::shell) setup_endpoint: NativeInput,
    pub(in crate::shell) setup_code: NativeInput,
    network_name: NativeInput,
    founder_name: NativeInput,
    search: NativeInput,
    pub(in crate::shell) answer: NativeInput,
    pub(in crate::shell) secret: NativeInput,
    pub(in crate::shell) pasted: NativeInput,
}

pub(in crate::shell) struct LauncherLayer {
    key: WindowKey,
    net: Net,
    screen: Observed<Slice<Screen>>,
    session: Observed<Session>,
    account: Observed<Account>,
    founding: Observed<Founding>,
    teardown: Observed<Teardown>,
    windows: Entity<Windows>,
    prefs: Observed<Slice<Prefs>>,
    known: Observed<Known>,
    nodes: Observed<LocalNodes>,
    overlays: Entity<Overlays>,
    pub(in crate::shell) spin: Entity<Spin>,
    pub(in crate::shell) fields: Fields,
    endpoint: String,
    shown: Screen,
    layout: crate::backend::Layout,
    layout_stop: FocusHandle,
    asked: Option<u64>,
    quiz: Option<[usize; 3]>,
    choices: founding::Choices,
    arranging: bool,
    forgets: Option<NetworkShown>,
    _subscriptions: [Subscription; 8],
}

impl LauncherLayer {
    pub(in crate::shell) fn new(
        entities: &Entities,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = Tongue::of(cx);
        let (screen, session, account, prefs) = (
            entities.screen.clone(),
            entities.session.clone(),
            entities.account.clone(),
            entities.prefs.clone(),
        );
        let founding = entities.net.founding.clone();
        let shown = *screen.read(cx).get();
        let own = entities.windows.read(cx).own(key).expect("its window");
        let overlays = own.overlays.clone();
        let covered = overlays.read(cx).get().is_some_and(Overlay::covers);
        let spin = {
            let prefs = prefs.read(cx).get();
            let (motion, ink) = (
                prefs.motion,
                Ink::of(ducktape_host::theme::chosen(cx), prefs.dark()).figure,
            );
            cx.new(|cx| Spin::new(figure(shown), motion, ink, cx).in_window(key, covered))
        };
        let typed = |this: &mut Self, _: String, cx: &mut Context<Self>| {
            this.account
                .entity()
                .update(cx, |account, cx| account.clear_error(cx));
        };
        let enter = |field: fn(&Fields) -> &NativeInput,
                     submit: fn(&mut Account, String, &mut Context<Account>)| {
            move |this: &mut Self, cx: &mut Context<Self>| {
                let text = field(&this.fields).state.read(cx).value().to_string();
                this.account
                    .entity()
                    .update(cx, |account, cx| submit(account, text, cx));
            }
        };
        let word = |window: &mut Window, cx: &mut Context<Self>| {
            NativeInput::new(
                Words::default(),
                false,
                |this: &mut Self, _: String, cx: &mut Context<Self>| {
                    let answers = this.answers(cx);
                    this.account
                        .entity()
                        .update(cx, |account, cx| account.recovery_words_typed(answers, cx));
                },
                |this: &mut Self, cx| {
                    let answers = this.answers(cx);
                    this.account
                        .entity()
                        .update(cx, |account, cx| account.recovery_key_confirm(answers, cx));
                },
                window,
                cx,
            )
        };
        let founding_typed = |this: &mut Self, _: String, cx: &mut Context<Self>| {
            this.founding
                .entity()
                .update(cx, |founding, cx| founding.clear_error(cx));
            cx.notify();
        };
        let unentered = |_: &mut Self, _: &mut Context<Self>| {};
        let confirm = |this: &mut Self, cx: &mut Context<Self>| this.enter_names(cx);
        let answered = |field: fn(&Fields) -> &NativeInput| {
            move |this: &mut Self, cx: &mut Context<Self>| {
                let text = field(&this.fields).state.read(cx).value().to_string();
                this.founding
                    .entity()
                    .update(cx, |founding, cx| founding.answer_text(text, cx));
            }
        };
        let fields = Fields {
            endpoint: NativeInput::new(
                Words::as_is("127.0.0.1:8844"),
                false,
                |this: &mut Self, text: String, cx| {
                    this.endpoint = text.clone();
                    this.session
                        .entity()
                        .update(cx, |session, cx| session.set_endpoint(text, cx));
                },
                |this: &mut Self, cx| {
                    this.session
                        .entity()
                        .update(cx, |session, cx| session.submit(cx));
                },
                window,
                cx,
            ),
            password: NativeInput::new(
                Words::default(),
                true,
                typed,
                enter(|fields| &fields.password, crate::shell::sign_in::unlock),
                window,
                cx,
            ),
            places: cx.new(|cx| WordPlaces::new(window, cx)),
            words: [word(window, cx), word(window, cx), word(window, cx)],
            name: NativeInput::new(
                Words::default(),
                false,
                typed,
                enter(|fields| &fields.name, Account::create_entered),
                window,
                cx,
            ),
            setup_endpoint: NativeInput::new(
                t.says("The address the node printed", "노드가 출력한 주소"),
                false,
                founding_typed,
                confirm,
                window,
                cx,
            ),
            setup_code: NativeInput::new(
                Words::as_is("XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"),
                false,
                founding_typed,
                unentered,
                window,
                cx,
            ),
            network_name: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                confirm,
                window,
                cx,
            ),
            founder_name: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                confirm,
                window,
                cx,
            ),
            search: NativeInput::new(
                t.says("Search", "검색"),
                false,
                founding_typed,
                unentered,
                window,
                cx,
            ),
            answer: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                answered(|fields| &fields.answer),
                window,
                cx,
            ),
            secret: NativeInput::new(
                Words::default(),
                true,
                founding_typed,
                answered(|fields| &fields.secret),
                window,
                cx,
            ),
            pasted: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                answered(|fields| &fields.pasted),
                window,
                cx,
            ),
        };
        let endpoint = session.read(cx).get().endpoint.clone();
        fields.endpoint.set(endpoint.clone(), window, cx);
        let subscriptions = [
            cx.observe_in(&screen, window, |this, _, window, cx| {
                this.screen_moved(window, cx)
            }),
            cx.observe(&prefs, |this, _, cx| this.draw_figure(cx)),
            cx.observe(&overlays, |this, _, cx| this.draw_figure(cx)),
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.session_moved(window, cx)
            }),
            cx.observe_in(&founding, window, |this, founding, window, cx| {
                this.founding_moved(&founding, window, cx)
            }),
            cx.observe_in(&account, window, |this, account, window, cx| {
                this.account_moved(&account, window, cx)
            }),
            cx.subscribe_in(&fields.places, window, |this, _, event, window, cx| {
                this.places_moved(*event, window, cx)
            }),
            cx.observe(&fields.places, |_, _, cx| cx.notify()),
        ];
        if shown == Screen::Connect {
            founding.update(cx, |founding, cx| founding.recall(cx));
        }
        Self {
            net: entities.net.clone(),
            screen: Observed::new(&screen, cx),
            session: Observed::new(&session, cx),
            account: Observed::new(&account, cx),
            founding: Observed::new(&founding, cx),
            teardown: Observed::new(&entities.net.teardown, cx),
            windows: entities.windows.clone(),
            prefs: Observed::new(&prefs, cx),
            known: Observed::new(&entities.known, cx),
            nodes: Observed::new(&entities.common.local_nodes, cx),
            key,
            overlays,
            spin,
            fields,
            endpoint,
            shown,
            layout: Default::default(),
            layout_stop: cx.focus_handle().tab_stop(true),
            asked: None,
            quiz: None,
            choices: founding::Choices::new(cx),
            arranging: false,
            forgets: None,
            _subscriptions: subscriptions,
        }
    }

    fn leaves(&self, by: WayBack) -> impl Fn(&mut App) + 'static {
        let net = self.net.clone();
        move |cx| by.take(&net, cx)
    }

    fn on_session(
        &self,
        call: impl Fn(&mut Session, &mut Context<Session>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let session = self.session.entity().clone();
        move |cx| session.update(cx, |session, cx| call(session, cx))
    }

    fn on_windows(
        &self,
        call: impl Fn(&mut Windows, &mut Context<Windows>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let windows = self.windows.clone();
        move |cx| windows.update(cx, |windows, cx| call(windows, cx))
    }

    fn on_account(
        &self,
        call: impl Fn(&mut Account, &mut Context<Account>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let account = self.account.entity().clone();
        move |cx| account.update(cx, |account, cx| call(account, cx))
    }

    fn with_field(
        &self,
        field: &NativeInput,
        call: impl Fn(&mut Account, String, &mut Context<Account>) + 'static,
    ) -> impl Fn(&mut App) + 'static {
        let (account, field) = (self.account.entity().clone(), field.state.clone());
        move |cx| {
            let text = field.read(cx).value().to_string();
            account.update(cx, |account, cx| call(account, text, cx))
        }
    }

    fn answers(&self, cx: &App) -> [String; 3] {
        std::array::from_fn(|nth| self.fields.words[nth].state.read(cx).value().to_string())
    }

    fn check_phrase(&self) -> impl Fn(&mut App) + 'static {
        let account = self.account.entity().clone();
        let words: [_; 3] = std::array::from_fn(|nth| self.fields.words[nth].state.clone());
        move |cx| {
            let answers = std::array::from_fn(|nth| words[nth].read(cx).value().to_string());
            account.update(cx, |account, cx| account.recovery_key_confirm(answers, cx))
        }
    }

    fn draw_figure(&mut self, cx: &mut Context<Self>) {
        let prefs = self.prefs.read(cx).get();
        let (motion, ink) = (
            prefs.motion,
            Ink::of(ducktape_host::theme::chosen(cx), prefs.dark()).figure,
        );
        let figure = figure(*self.screen.read(cx).get());
        let covered = (self.overlays.read(cx).get()).is_some_and(Overlay::covers);
        self.spin
            .update(cx, |spin, cx| spin.set(figure, motion, covered, ink, cx));
    }

    fn screen_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = *self.screen.read(cx).get();
        let was = std::mem::replace(&mut self.shown, now);
        if was == now {
            return;
        }
        self.forgets = None;
        if was == Screen::Desk {
            self.draw_figure(cx);
        }
        if now == Screen::Connect {
            let founding = self.founding.entity().clone();
            founding.update(cx, |founding, cx| founding.recall(cx));
        }
        let fields = &self.fields;
        for field in [
            &fields.password,
            &fields.setup_code,
            &fields.secret,
            &fields.pasted,
        ]
        .into_iter()
        .chain(&fields.words)
        {
            field.wipe(window, cx);
        }
        if !matches!(now, Screen::Account { .. } | Screen::Recover { .. }) {
            fields.name.wipe(window, cx);
        }
        let recovers = matches!(now, Screen::Recover { .. });
        fields.places.update(cx, |places, cx| {
            places.wipe(window, cx);
            if recovers {
                places.focus(0, window, cx);
            }
        });
    }

    fn session_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let endpoint = &self.session.read(cx).get().endpoint;
        if *endpoint != self.endpoint {
            self.endpoint = endpoint.clone();
            self.fields.endpoint.set(endpoint.clone(), window, cx);
        }
    }

    fn founding_moved(
        &mut self,
        founding: &Entity<Founding>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = founding.read(cx).get();
        let waits = walk::in_the_last_stage(state);
        let stage = state.stage.clone();
        let asks_layout = self.prefs.read(cx).get().asks_layout();
        self.arranging = waits & (self.arranging | asks_layout);
        if stage == Stage::Closed {
            let fields = &self.fields;
            for field in [
                &fields.network_name,
                &fields.founder_name,
                &fields.setup_endpoint,
                &fields.setup_code,
            ] {
                field.wipe(window, cx);
            }
        }
        let Stage::Attached(attached) = stage else {
            return;
        };
        let Some(heard) = attached.heard else {
            return;
        };
        let asks = self.asked != Some(heard.seen);
        if asks {
            self.asked = Some(heard.seen);
            self.fields.secret.wipe(window, cx);
            self.fields.pasted.wipe(window, cx);
        }
        if let Some(choosing) = attached.choosing.first() {
            if self.choices.asked_afresh(choosing) {
                self.fields.search.wipe(window, cx);
            }
            let query = self.fields.search.state.read(cx).value().trim().to_owned();
            self.choices.follow(choosing, &query, asks);
        }
        if !asks {
            return;
        }
        let Waiting::Input(input) = heard.waiting else {
            return;
        };
        let typed = match input.kind {
            InputKind::Text { default } => {
                self.fields.answer.set(default, window, cx);
                &self.fields.answer
            }
            InputKind::Secret => &self.fields.secret,
            _ => return,
        };
        typed.focus(window, cx);
    }

    fn account_moved(
        &mut self,
        account: &Entity<Account>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quiz = account.read(cx).get().quiz;
        if std::mem::replace(&mut self.quiz, quiz) == quiz {
            return;
        }
        for word in &self.fields.words {
            word.wipe(window, cx);
        }
        if quiz.is_some() {
            self.fields.words[0].focus(window, cx);
        }
    }

    fn frame(&self, screen: LauncherScreen, window: &mut Window, cx: &App) -> AnyElement {
        let LauncherScreen {
            id,
            caption,
            now,
            footer,
            label,
            headline,
            lead,
            body,
        } = screen;
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let founding = self.founding.read(cx).get();
        let t = Tongue::of(cx);
        let (walked, made) = match *self.screen.read(cx).get() {
            Screen::Founding => (Some(walk::shown(founding)), walk::made(founding, t)),
            _ => (None, Vec::new()),
        };
        let walked = walked.map(|walked| rail(&walked, now, &ink, t));
        let titlebar = theme::traffic_lights(window).map(|lights| {
            div()
                .id("launcher-titlebar")
                .h(px(super::BAR))
                .flex_shrink_0()
                .flex()
                .items_center()
                .pl(px(lights))
                .border_b_1()
                .border_color(ink.line)
                .on_mouse_down(MouseButton::Left, |event, window, _| {
                    match event.click_count {
                        2 => crate::shell::windows::double_click_fixed(window),
                        _ => window.start_window_move(),
                    }
                })
                .child((sans(500, 13.).text_color(ink.ink)).child(ink::words(
                    "launcher-titlebar/name",
                    Words::as_is("Ducktape"),
                )))
        });
        let picture = div()
            .id("launcher-figure")
            .w(px(FIGURE_W))
            .flex_shrink_0()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .border_r_1()
            .border_color(ink.line);
        let picture = picture
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(ink.surface)
                    .child(Spin::shown(&self.spin))
                    .children(made::taped(&made, &ink, Tongue::of(cx))),
            )
            .children(walked)
            .child(match caption.as_str().is_empty() {
                true => ink::mono(400, 12.).child(caption),
                false => tag("caption", caption, &ink),
            });
        let column = div()
            .flex_grow_1()
            .flex_shrink_0()
            .pt(px(28.))
            .px(px(sides(window)))
            .pb(px(24.))
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(tag("step", label, &ink))
                    .child(
                        crate::a11y::Patch::default()
                            .live(accesskit::Live::Polite)
                            .on(h1("headline", headline.clone(), &ink)),
                    )
                    .children(lead.map(|text| ink::lead("lead", text, &ink))),
            )
            .children(body);
        let reading = div()
            .id(id)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(gpui_kit::base::PopupRoom::new(
                crate::a11y::scrolls(
                    div()
                        .id("launcher-body")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll(),
                    Role::Group,
                    headline,
                    ink.ink,
                )
                .child(column),
            ))
            .children(footer.draw(&ink, window));
        div()
            .id("launcher")
            .size_full()
            .flex()
            .flex_col()
            .bg(ink.bg)
            .text_color(ink.ink)
            .children(titlebar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(!narrow(window), |row| row.child(picture))
                    .child(reading),
            )
            .into_any_element()
    }

    fn node_caption(&self, cx: &App) -> Words {
        let session = self.session.read(cx).get();
        Words::as_is(crate::backend::placed(
            &session.network,
            &session.connected_rpc,
        ))
    }
}

impl Render for LauncherLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.launcher", 1);
        let shown = *self.screen.read(cx).get();
        let screen = match shown {
            Screen::Connect => self.connect(window, cx),
            Screen::Unlock { .. } => self.unlock(window, cx),
            Screen::Phrase => self.phrase(window, cx),
            Screen::Recover { retype } => self.recover(retype, window, cx),
            Screen::Account { .. } => self.account_step(window, cx),
            Screen::Founding => self.founding_screen(window, cx),
            Screen::Layout => self.layout_step(window, cx),
            Screen::Desk => return div(),
        };
        if self.spin.read(cx).figure() != figure(shown) {
            let this = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |this, cx| this.draw_figure(cx));
            });
        }
        div().size_full().child(screen)
    }
}

fn closing(children: impl IntoIterator<Item = AnyElement>, ink: &Ink) -> Div {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(10.))
        .pt(px(20.))
        .border_t_1()
        .border_color(ink.line)
        .children(children)
}

#[cfg(test)]
mod tests {
    use super::{Ink, Progress, Tongue, Words, row, step_rows};
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Pixels, Render, Styled as _, TestAppContext,
        VisualTestContext, Window, div, px, size,
    };

    struct Marks;

    impl Render for Marks {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let ink = Ink::of(design::Look::default(), false);
            let steps = [
                row(
                    Words::as_is("Your key"),
                    Words::as_is("Kept on this device"),
                    Progress::Done,
                ),
                row(
                    Words::as_is("The network"),
                    Words::as_is("Its first block"),
                    Progress::Running,
                ),
            ];
            div()
                .flex()
                .flex_col()
                .children(step_rows(&steps, &ink, Tongue::English))
        }
    }

    fn against_its_label(
        native: &mut VisualTestContext,
        mark: &'static str,
        label: &'static str,
    ) -> (Pixels, Pixels, Pixels) {
        let mark = native
            .debug_bounds(mark)
            .unwrap_or_else(|| panic!("{mark} is not drawn"));
        let label = native
            .debug_bounds(label)
            .unwrap_or_else(|| panic!("{label} is not drawn"));
        (
            label.left(),
            mark.top() - label.top(),
            mark.bottom() - label.bottom(),
        )
    }

    #[gpui_kit::test]
    fn where_a_step_stands_is_said_with_its_name(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, native) = cx.add_window_view(|_, _| Marks);
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
        let tree = native.update(|window, _| window.sent_a11y_tree()).unwrap();
        let said: Vec<_> = (tree.nodes.iter())
            .filter_map(|(_, node)| node.label())
            .collect();
        assert_eq!(
            said,
            [
                "Your key, done, Kept on this device",
                "The network, under way, Its first block"
            ]
        );
    }

    #[gpui_kit::test]
    fn the_running_mark_takes_the_done_glyphs_place_beside_its_label(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(600.), px(900.)), |_, _| Marks);
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        assert_eq!(
            against_its_label(&mut native, "step/1/mark", "step/1/label"),
            against_its_label(&mut native, "step/0/mark", "step/0/label"),
            "the running mark stands where the done glyph does and its label starts where the done one does"
        );
    }
}
