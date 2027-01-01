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
//! a network is one call on `Windows` (`connect_typed`), its one owner.

use super::super::entities::{
    Account, AccountStep, Entities, Founding, Known, Net, Observed, Overlay, Overlays, Prefs,
    Progress, Screen, Session, Slice, Teardown, WayBack, Windows,
};
use super::super::figure::Figure;
use super::super::ink::{self, *};
use super::super::spin::{Spin, WentOn};
use super::super::{WindowKey, theme};
use super::fields::NativeInput;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{
    FoundingError, InputKind, LocalNodes, OPENED_BY, SetupField, Stage, Step, Waiting,
};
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
    let path = [
        walk::Phase::Workspace,
        walk::Phase::Profile,
        walk::Phase::Making,
        walk::Phase::Desk,
    ];
    let at = path.iter().position(|phase| *phase == walked.at);
    let at = at.unwrap_or_default();
    let phases = path.iter().enumerate().map(|(nth, phase)| {
        let (here, phase) = (nth == at, phase.name(t));
        let place = nth.cmp(&at);
        let stands = match place {
            std::cmp::Ordering::Less => say!(t, done_in_text),
            std::cmp::Ordering::Equal => say!(t, now),
            std::cmp::Ordering::Greater => say!(t, to_come),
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
                    .child(sans(weight, BODY).child(on_the_line(mark)))
                    .child(sans(weight, BODY).text_color(color).child(name)),
            )
            .children(now.map(|now| {
                sans(400, SECONDARY)
                    .pl(px(28.))
                    .text_color(ink.muted)
                    .child(now)
            }))
    });
    div()
        .id("flow")
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(tag("flow-path", say!(t, founding_network), ink))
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
    let said = say!(
        t,
        label_done_of_steps_done,
        label,
        done,
        steps = steps.len()
    );
    div()
        .id("progress")
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(sans(500, BODY).child(status("progress/said", said)))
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

fn progress_mark(progress: Progress, ink: &Ink) -> Div {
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
    sans(400, BODY).child(on_the_line(mark))
}

/// Where a step stands, which its mark alone draws.
fn stands(progress: Progress, t: Tongue) -> Words {
    match progress {
        Progress::Waiting => say!(t, to_come),
        Progress::Running => say!(t, under_way),
        Progress::Done => say!(t, done_in_text),
        Progress::Failed => say!(t, failed_in_text),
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
                progress_mark(step.progress, ink)
                    .debug_selector(move || format!("step/{nth}/mark")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        sans(weight, BODY)
                            .debug_selector(move || format!("step/{nth}/label"))
                            .text_color(color)
                            .child(step.title.clone()),
                    )
                    .children((!step.caption.is_empty()).then(|| {
                        sans(400, SECONDARY)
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
            sans(400, SECONDARY)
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
    invite: bool,
    shown: Screen,
    layout: crate::backend::Layout,
    layout_stop: FocusHandle,
    places_stop: FocusHandle,
    asked: Option<u64>,
    name_step: Option<walk::Phase>,
    workspace_scroll: ScrollHandle,
    choices: founding::Choices,
    arranging: bool,
    _subscriptions: [Subscription; 9],
}

impl LauncherLayer {
    pub(in crate::shell) fn new(
        entities: &Entities,
        key: WindowKey,
        figure_so_far: Option<Entity<Spin>>,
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
        let spin = figure_so_far.unwrap_or_else(|| {
            let prefs = prefs.read(cx).get();
            let (motion, ink) = (
                prefs.motion,
                Ink::of(ducktape_host::theme::chosen(cx), prefs.dark()).figure,
            );
            cx.new(|cx| Spin::new(figure(shown), motion, ink, cx).in_window(key, covered))
        });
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
        let founding_typed = |this: &mut Self, _: String, cx: &mut Context<Self>| {
            this.founding
                .entity()
                .update(cx, |founding, cx| founding.clear_error(cx));
            cx.notify();
        };
        let next = |this: &mut Self, cx: &mut Context<Self>| this.enter_workspace(cx);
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
                OPENED_BY.example.said(t),
                false,
                |this: &mut Self, text: String, cx| {
                    this.endpoint = text.clone();
                    this.session
                        .entity()
                        .update(cx, |session, cx| session.set_endpoint(text, cx));
                },
                |this: &mut Self, cx| this.submit_endpoint(cx),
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
            name: NativeInput::new(
                Words::default(),
                false,
                typed,
                enter(|fields| &fields.name, Account::create_entered),
                window,
                cx,
            ),
            setup_endpoint: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                next,
                window,
                cx,
            ),
            setup_code: NativeInput::new(
                Words::as_is("XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"),
                false,
                founding_typed,
                next,
                window,
                cx,
            ),
            network_name: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                next,
                window,
                cx,
            ),
            founder_name: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                |this, cx| this.enter_profile(cx),
                window,
                cx,
            ),
            search: NativeInput::new(
                Words::default(),
                false,
                founding_typed,
                |this, cx| this.enter_search(cx),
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
                this.screen_moved(window, cx);
                this.names_moved(window, cx)
            }),
            cx.observe(&prefs, |this, _, cx| this.draw_figure(cx)),
            cx.observe(&overlays, |this, _, cx| this.draw_figure(cx)),
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.session_moved(window, cx)
            }),
            cx.observe_in(&founding, window, |this, founding, window, cx| {
                this.founding_moved(&founding, window, cx);
                this.names_moved(window, cx)
            }),
            cx.subscribe_in(
                &founding,
                window,
                |this, _, field: &SetupField, window, cx| {
                    this.show_refused_field(*field, window, cx);
                },
            ),
            cx.subscribe_in(&fields.places, window, |this, _, event, window, cx| {
                this.places_moved(*event, window, cx)
            }),
            cx.observe(&fields.places, |_, _, cx| cx.notify()),
            cx.subscribe(&spin, |_, _, _: &WentOn, cx| cx.notify()),
        ];
        if shown == Screen::Connect {
            founding.update(cx, |founding, cx| founding.recall(cx));
        }
        let mut this = Self {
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
            invite: false,
            shown,
            layout: Default::default(),
            layout_stop: cx.focus_handle().tab_stop(true),
            places_stop: cx.focus_handle().tab_stop(true),
            asked: None,
            name_step: None,
            workspace_scroll: ScrollHandle::new(),
            choices: founding::Choices::new(cx),
            arranging: false,
            _subscriptions: subscriptions,
        };
        this.draw_figure(cx);
        this.names_moved(window, cx);
        this
    }

    pub(in crate::shell) fn figure_in_sight(&self, cx: &App) -> Option<Entity<Spin>> {
        let in_sight = *self.screen.read(cx).get() != Screen::Desk;
        in_sight.then(|| self.spin.clone())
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

    fn draw_figure(&mut self, cx: &mut Context<Self>) {
        let prefs = self.prefs.read(cx).get();
        let (motion, ink) = (
            prefs.motion,
            Ink::of(ducktape_host::theme::chosen(cx), prefs.dark()).figure,
        );
        let figures = self.figures(cx);
        let covered = (self.overlays.read(cx).get()).is_some_and(Overlay::covers);
        self.spin
            .update(cx, |spin, cx| spin.set(figures, motion, covered, ink, cx));
    }

    fn figures(&self, cx: &App) -> Vec<Figure> {
        match *self.screen.read(cx).get() {
            Screen::Founding => {
                let founding = self.founding.read(cx).get();
                let opens = matches!(founding.stage, Stage::Opening(_));
                made::figures(&walk::made(founding, Tongue::of(cx)), opens)
            }
            Screen::Layout => self.spin.read(cx).figures().to_vec(),
            screen => vec![figure(screen)],
        }
    }

    fn screen_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = *self.screen.read(cx).get();
        let was = std::mem::replace(&mut self.shown, now);
        if was == now {
            return;
        }
        (self.overlays).update(cx, |overlays, cx| overlays.ask_in_the_launcher(None, cx));
        if self.invite {
            self.show_invite(false, window, cx);
        }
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
        ] {
            field.wipe(window, cx);
        }
        if !matches!(now, Screen::Account { .. } | Screen::Recover { .. }) {
            fields.name.wipe(window, cx);
        }
        let names_an_account = matches!(
            now,
            Screen::Account {
                step: AccountStep::Name
            }
        );
        if names_an_account {
            fields.name.focus(window, cx);
        }
        let recovers = matches!(now, Screen::Recover { .. });
        fields.places.update(cx, |places, cx| {
            places.wipe(window, cx);
            if recovers {
                places.focus(0, window, cx);
            }
        });
    }

    fn names_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let founds = *self.screen.read(cx).get() == Screen::Founding;
        let state = self.founding.read(cx).get();
        let asks = founds && state.stage != Stage::Closed && state.asks_names();
        let step = asks.then(|| walk::shown(state).at);
        let before = std::mem::replace(&mut self.name_step, step);
        if before == step {
            return;
        }
        let fields = &self.fields;
        let first = before.is_none() && step.is_some();
        let blank = fields.founder_name.state.read(cx).value().is_empty();
        if first & blank {
            let name = self.known.read(cx).get().name_in_common();
            if let Some(name) = name {
                fields.founder_name.set(name.to_owned(), window, cx);
            }
        }
        let name = match step {
            Some(walk::Phase::Workspace) => {
                self.workspace_scroll = ScrollHandle::new();
                if let Some(FoundingError::Field(field)) =
                    self.founding.read(cx).get().error.as_ref()
                {
                    return self.show_refused_field(*field, window, cx);
                }
                &fields.network_name
            }
            Some(walk::Phase::Profile) => &fields.founder_name,
            _ => return,
        };
        name.state.update(cx, |input, cx| {
            if input.scroll_offset().x < px(0.) {
                input.set_selected_range(0..0, cx);
                input.set_scroll_offset(Point::default(), cx);
            }
            input.focus(window, cx);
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
                let searches = founding::searches(choosing, Tongue::of(cx));
                self.fields.search.wipe(window, cx);
                self.fields.search.hint(searches, window, cx);
            }
            self.choices_moved(asks, window, cx);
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
        let founds = walked.is_some();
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
                .child((sans(500, BODY).text_color(ink.ink)).child(ink::words(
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
                    .when(founds, |well| well.pb(px(made::ROOM_FOR_NAMES)))
                    .child(Spin::shown(&self.spin))
                    .children(made::names(&made, self.spin.read(cx).at(), &ink, t)),
            )
            .children(walked)
            .child(match caption.as_str().is_empty() {
                true => ink::mono(400, ink::SECONDARY).child(caption),
                false => tag("caption", caption, &ink),
            });
        let workspace = id == walk::Phase::Workspace.id();
        let column = div()
            .when(!workspace, |column| column.flex_grow_1())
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
                    .when(!workspace, |top| top.child(tag("step", label, &ink)))
                    .child(
                        crate::a11y::Patch::default()
                            .live(accesskit::Live::Polite)
                            .on(h1("headline", headline.clone(), &ink)),
                    )
                    .children(lead.map(|text| ink::lead("lead", text, &ink))),
            )
            .children(body);
        let scroll = crate::a11y::scrolls(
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
        .child(column);
        let scroll = match workspace {
            true => self.workspace_form(scroll, window, cx, &ink),
            false => scroll,
        };
        let reading = div()
            .id(id)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(gpui_kit::base::PopupRoom::new(scroll))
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
            Screen::Recover { typed } => self.recover(typed, window, cx),
            Screen::Account { .. } => self.account_step(window, cx),
            Screen::Founding => self.founding_screen(window, cx),
            Screen::Layout => self.layout_step(window, cx),
            Screen::Desk => return div(),
        };
        if self.spin.read(cx).figures() != self.figures(cx) {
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
                .children(step_rows(&steps, &ink, Tongue::ENGLISH))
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
