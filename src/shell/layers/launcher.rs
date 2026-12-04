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
//! its figure is written from its observers and, a frame after a screen
//! change, from a next-frame callback; never from a draw. What a
//! screen asks of the app is one call on `Session` or `Account`
//! (`on_session`, `on_account`), a typed secret going in the call.

use super::super::entities::{
    Account, Entities, Founding, ModelsNext, Observed, Origin, Phase, Prefs, Progress, Screen,
    Secret, Session, Slice, Teardown, Windows,
};
use super::super::figure::Figure;
use super::super::ink::{self, *};
use super::super::spin::{self, Spin};
use super::super::{WindowKey, theme};
use super::fields::NativeInput;
use ducktape_host::session::Step;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

mod account;
mod connect;
mod founding;
mod key;
mod layout;
mod recovery;

pub(in crate::shell) const LAUNCHER_SIZE: (f32, f32) = (960., 640.);

const COLUMN_MIN: f32 = 440.;

const FIGURE_W: f32 = 300.;

const _: () = assert!(LAUNCHER_SIZE.0 >= FIGURE_W + COLUMN_MIN);

type Back = (&'static str, &'static str, Box<dyn Fn(&mut App)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    Founding,
    Joining,
}

impl Path {
    fn title(self) -> &'static str {
        match self {
            Path::Founding => "Founding a network",
            Path::Joining => "Joining a network",
        }
    }

    fn steps(self) -> &'static [&'static str] {
        match self {
            Path::Founding => &["Node", "Network", "Models", "Team", "Screen layout"],
            Path::Joining => &["Network", "Key", "Account", "Screen layout"],
        }
    }
}

fn flow(screen: Screen, founding: bool, signed_in_before: bool) -> Option<(Path, usize)> {
    let shared = match founding {
        true => Path::Founding,
        false => Path::Joining,
    };
    match screen {
        Screen::Models if founding => Some((Path::Founding, 2)),
        Screen::Models | Screen::Phrase { .. } | Screen::Desk => None,
        Screen::Unlock { .. } if signed_in_before => None,
        Screen::Where | Screen::Installing | Screen::Setup => Some((Path::Founding, 0)),
        Screen::Found | Screen::Founding => Some((Path::Founding, 1)),
        Screen::Start => Some((Path::Founding, 3)),
        Screen::Connect => Some((Path::Joining, 0)),
        Screen::Unlock { .. } if !founding => Some((Path::Joining, 1)),
        Screen::Unlock { .. } | Screen::Account { .. } | Screen::Recover if founding => {
            Some((Path::Founding, 1))
        }
        Screen::Unlock { .. } | Screen::Account { .. } | Screen::Recover => {
            Some((Path::Joining, 2))
        }
        Screen::Layout => Some((shared, shared.steps().len().saturating_sub(1))),
    }
}

fn step_tag(path: Path, at: usize) -> String {
    let steps = path.steps();
    format!("{} · {} of {}", steps[at], at + 1, steps.len())
}

fn rail(path: Path, at: usize, now: Option<String>, ink: &Ink) -> Stateful<Div> {
    let now = &now;
    let steps = path.steps().iter().enumerate().map(|(nth, name)| {
        let (mark, color, weight) = match nth.cmp(&at) {
            std::cmp::Ordering::Less => ("✓", ink.ink, 400),
            std::cmp::Ordering::Equal => ("●", ink.ink, 600),
            std::cmp::Ordering::Greater => ("○", ink.muted, 400),
        };
        let here = now.clone().filter(|_| nth == at);
        div()
            .id(SharedString::from(format!("flow/{nth}")))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(12.))
                    .child(sans(500, 13.).text_color(color).child(mark))
                    .child(sans(weight, 15.).text_color(color).child(*name)),
            )
            .children(here.map(|now| sans(400, 13.).pl(px(25.)).text_color(ink.muted).child(now)))
    });
    div()
        .id("flow")
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(tag("flow-path", path.title(), ink))
        .children(steps)
}

fn row(title: impl Into<String>, caption: impl Into<String>, progress: Progress) -> Step {
    Step {
        title: title.into(),
        caption: caption.into(),
        progress,
    }
}

fn progress(label: &str, steps: &[Step], ink: &Ink) -> AnyElement {
    let done = steps
        .iter()
        .filter(|step| matches!(step.progress, Progress::Done))
        .count();
    let filled = match steps.len() {
        0 => 0.,
        all => done as f32 / all as f32,
    };
    div()
        .id("progress")
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(sans(500, 13.).child(format!("{label} · {done} of {}", steps.len())))
        .child(
            div()
                .h(px(4.))
                .w_full()
                .bg(ink.line)
                .child(div().h_full().w(relative(filled)).bg(ink.ink)),
        )
        .into_any_element()
}

fn running(steps: &[Step]) -> Option<String> {
    let now = steps
        .iter()
        .find(|step| matches!(step.progress, Progress::Running));
    now.map(|step| step.title.clone())
}

fn step_rows<'a>(steps: &'a [Step], ink: &'a Ink) -> impl Iterator<Item = AnyElement> + 'a {
    steps.iter().enumerate().map(move |(nth, step)| {
        let (mark, color) = match step.progress {
            Progress::Done => ("✓", ink.ink),
            Progress::Running => ("…", ink.ink),
            Progress::Waiting => ("○", ink.muted),
            Progress::Failed => ("×", ink.danger),
        };
        div()
            .id(SharedString::from(format!("step/{nth}")))
            .flex()
            .items_baseline()
            .gap(px(12.))
            .py(px(12.))
            .border_b_1()
            .border_color(ink.line)
            .child(sans(500, 15.).text_color(color).child(mark))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(sans(500, 15.).child(step.title.clone()))
                    .child(
                        sans(400, 13.)
                            .text_color(ink.muted)
                            .child(step.caption.clone()),
                    ),
            )
            .into_any_element()
    })
}

#[derive(Default)]
struct Footer {
    back: Option<Back>,
    links: Vec<AnyElement>,
    nudge: Option<String>,
    actions: Vec<AnyElement>,
}

impl Footer {
    fn draw(self, ink: &Ink) -> Option<Div> {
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
            button(key, format!("← {text}"), Kind::Secondary, run, false, ink)
        });
        let nudge = nudge.map(|nudge| sans(400, 13.).text_color(ink.muted).child(nudge));
        Some(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(16.))
                .px(px(40.))
                .py(px(16.))
                .border_t_1()
                .border_color(ink.line)
                .children(back)
                .child(div().flex().items_center().gap(px(20.)).children(links))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_end()
                        .children(nudge),
                )
                .child(div().flex().items_center().gap(px(12.)).children(actions)),
        )
    }
}

struct LauncherScreen {
    id: &'static str,
    caption: String,
    now: Option<String>,
    footer: Footer,
    label: String,
    headline: String,
    lead: Option<String>,
    body: Vec<AnyElement>,
}

fn figure(screen: Screen) -> Figure {
    match screen {
        Screen::Connect
        | Screen::Where
        | Screen::Installing
        | Screen::Setup
        | Screen::Found
        | Screen::Start
        | Screen::Founding
        | Screen::Models
        | Screen::Layout
        | Screen::Desk => Figure::Roll,
        Screen::Unlock { .. } => Figure::Ring,
        Screen::Phrase { .. } | Screen::Recover => Figure::Card,
        Screen::Account { .. } => Figure::Pair,
    }
}

pub(in crate::shell) struct Fields {
    pub(in crate::shell) endpoint: NativeInput,
    pub(in crate::shell) password: NativeInput,
    pub(in crate::shell) restore: NativeInput,
    pub(in crate::shell) words: [NativeInput; 3],
    pub(in crate::shell) name: NativeInput,
    pub(in crate::shell) setup_endpoint: NativeInput,
    pub(in crate::shell) setup_code: NativeInput,
    pub(in crate::shell) network_name: NativeInput,
    pub(in crate::shell) halo_other: NativeInput,
    pub(in crate::shell) model_name: NativeInput,
    pub(in crate::shell) model_base: NativeInput,
    pub(in crate::shell) model_key: NativeInput,
    pub(in crate::shell) model_pasted: NativeInput,
}

pub(in crate::shell) struct LauncherLayer {
    key: WindowKey,
    screen: Observed<Slice<Screen>>,
    session: Observed<Session>,
    account: Observed<Account>,
    founding: Observed<Founding>,
    teardown: Observed<Teardown>,
    windows: Entity<Windows>,
    prefs: Observed<Slice<Prefs>>,
    pub(in crate::shell) spin: Entity<Spin>,
    pub(in crate::shell) fields: Fields,
    endpoint: String,
    phrase: Option<Secret>,
    shown: Screen,
    layout: crate::backend::Layout,
    layout_stop: FocusHandle,
    others: std::collections::BTreeSet<String>,
    _subscriptions: [Subscription; 3],
}

impl LauncherLayer {
    pub(in crate::shell) fn new(
        entities: &Entities,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (screen, session, account, prefs) = (
            entities.screen.clone(),
            entities.session.clone(),
            entities.account.clone(),
            entities.prefs.clone(),
        );
        let founding = entities.net.founding.clone();
        let teardown = entities.net.teardown.clone();
        let shown = *screen.read(cx).get();
        let spin = {
            let prefs = prefs.read(cx).get();
            let (motion, ink) = (
                prefs.motion,
                Ink::of(ducktape_host::theme::chosen(cx), prefs.dark()).figure,
            );
            cx.new(|cx| Spin::new(figure(shown), motion, ink, cx))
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
                "",
                false,
                typed,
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
        let fields = Fields {
            endpoint: NativeInput::new(
                "127.0.0.1:8844",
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
                "",
                true,
                typed,
                enter(|fields| &fields.password, crate::shell::sign_in::unlock),
                window,
                cx,
            ),
            restore: NativeInput::new(
                "24 words, separated by spaces",
                false,
                typed,
                enter(|fields| &fields.restore, Account::recover_with),
                window,
                cx,
            ),
            words: [word(window, cx), word(window, cx), word(window, cx)],
            name: NativeInput::new(
                "",
                false,
                typed,
                enter(|fields| &fields.name, Account::create_submit),
                window,
                cx,
            ),
            setup_endpoint: NativeInput::new(
                "The address the node printed",
                false,
                founding_typed,
                unentered,
                window,
                cx,
            ),
            setup_code: NativeInput::new(
                "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX",
                false,
                founding_typed,
                unentered,
                window,
                cx,
            ),
            network_name: NativeInput::new("", false, founding_typed, unentered, window, cx),
            halo_other: NativeInput::new("host:port", false, founding_typed, unentered, window, cx),
            model_name: NativeInput::new("", false, founding_typed, unentered, window, cx),
            model_base: NativeInput::new(
                "http://127.0.0.1:11434",
                false,
                founding_typed,
                unentered,
                window,
                cx,
            ),
            model_key: NativeInput::new("", true, founding_typed, unentered, window, cx),
            model_pasted: NativeInput::new(
                "code#state, or the whole address",
                false,
                founding_typed,
                unentered,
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
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.session_moved(window, cx)
            }),
        ];
        let mut this = Self {
            screen: Observed::new(&screen, cx),
            session: Observed::new(&session, cx),
            account: Observed::new(&account, cx),
            founding: Observed::new(&founding, cx),
            teardown: Observed::new(&teardown, cx),
            windows: entities.windows.clone(),
            prefs: Observed::new(&prefs, cx),
            key,
            spin,
            fields,
            endpoint,
            phrase: None,
            shown,
            layout: Default::default(),
            layout_stop: cx.focus_handle().tab_stop(true),
            others: Default::default(),
            _subscriptions: subscriptions,
        };
        this.phrase = this.phrase_words(cx);
        this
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
        self.spin
            .update(cx, |spin, cx| spin.set(figure, motion, ink, cx));
    }

    fn screen_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = *self.screen.read(cx).get();
        let was = std::mem::replace(&mut self.shown, now);
        if was == now {
            return;
        }
        if was == Screen::Desk {
            self.draw_figure(cx);
        }
        let fields = &self.fields;
        for field in [
            &fields.password,
            &fields.restore,
            &fields.setup_code,
            &fields.model_key,
            &fields.model_pasted,
        ]
        .into_iter()
        .chain(&fields.words)
        {
            field.wipe(window, cx);
        }
        if !matches!(now, Screen::Account { .. } | Screen::Recover) {
            fields.name.wipe(window, cx);
        }
        self.phrase = self.phrase_words(cx);
    }

    fn session_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let endpoint = &self.session.read(cx).get().endpoint;
        if *endpoint != self.endpoint {
            self.endpoint = endpoint.clone();
            self.fields.endpoint.set(endpoint.clone(), window, cx);
        }
    }

    fn phrase_words(&self, cx: &App) -> Option<Secret> {
        self.account.read(cx).phrase().cloned()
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
        let signed_in_before = self.account.read(cx).get().presumed_signed_in;
        let walked = flow(
            *self.screen.read(cx).get(),
            self.founding_here(cx),
            signed_in_before,
        );
        let label = walked.map_or(label, |(path, at)| step_tag(path, at));
        let walked = walked.map(|(path, at)| rail(path, at, now, &ink));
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
                .child(sans(500, 13.).text_color(ink.ink).child("Ducktape"))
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
            .border_color(ink.line)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(ink.surface)
                    .child(spin::drawing(&self.spin)),
            )
            .children(walked)
            .child(tag("caption", caption, &ink));
        let column = div()
            .flex_shrink_0()
            .pt(px(28.))
            .px(px(40.))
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
                    .child(h1("headline", headline, &ink))
                    .children(lead.map(|text| ink::lead("lead", text, &ink))),
            )
            .children(body);
        let reading = div()
            .id(id)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("launcher-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(column),
            )
            .children(footer.draw(&ink));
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
                    .when(
                        f32::from(window.viewport_size().width) >= FIGURE_W + COLUMN_MIN,
                        |row| row.child(picture),
                    )
                    .child(reading),
            )
            .into_any_element()
    }

    fn founding_here(&self, cx: &App) -> bool {
        let founding = self.founding.read(cx).get();
        let founded_from_here = !founding.steps.is_empty();
        let on_that_network = founding.network == self.account.read(cx).network();
        let onboarding = founding.models_next == ModelsNext::Team;
        founded_from_here && on_that_network && onboarding
    }

    fn node_caption(&self, cx: &App) -> String {
        let session = self.session.read(cx).get();
        let host = noded_client::endpoint::host_of(&session.connected_rpc);
        format!("{} · {host}", session.network)
    }
}

impl Render for LauncherLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.launcher", 1);
        let shown = *self.screen.read(cx).get();
        let teardown = self.teardown.read(cx).get();
        let ending = teardown.from == Origin::Founding && teardown.phase != Phase::Closed;
        if ending {
            let ink = Ink::of(
                ducktape_host::theme::chosen(cx),
                self.prefs.read(cx).get().dark(),
            );
            let sheet = super::teardown::sheet(teardown, self.teardown.entity(), &ink);
            return div()
                .size_full()
                .flex()
                .justify_center()
                .p(px(24.))
                .child(sheet);
        }
        let screen = match shown {
            Screen::Connect => self.connect(window, cx),
            Screen::Unlock { .. } => self.unlock(window, cx),
            Screen::Phrase { quiz: None } => self.phrase(window, cx),
            Screen::Phrase { quiz: Some(asked) } => self.phrase_check(asked, window, cx),
            Screen::Recover => self.recover(window, cx),
            Screen::Account { .. } => self.account_step(window, cx),
            Screen::Setup => self.setup(window, cx),
            Screen::Where => self.place(window, cx),
            Screen::Installing => self.installing(window, cx),
            Screen::Found => self.found(window, cx),
            Screen::Start => self.start(window, cx),
            Screen::Founding => self.founding_steps(window, cx),
            Screen::Models => self.models(window, cx),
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

fn buttons(children: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .mt(px(4.))
        .children(children)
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
mod flow_tests {
    use super::{Path, Screen, flow, step_tag};

    #[test]
    fn each_screen_names_its_step_on_the_path_it_is_walked_on() {
        let connect = flow(Screen::Connect, false, false);
        assert_eq!(connect, Some((Path::Joining, 0)));
        let opening = Screen::Unlock { awaiting: false };
        assert_eq!(flow(opening, false, false), Some((Path::Joining, 1)));
        let awaiting = Screen::Unlock { awaiting: true };
        assert_eq!(flow(awaiting, true, false), Some((Path::Founding, 1)));
        assert_eq!(flow(Screen::Found, false, false), Some((Path::Founding, 1)));
        let founding = flow(Screen::Founding, true, false);
        assert_eq!(founding, Some((Path::Founding, 1)));
        assert_eq!(flow(Screen::Models, true, false), Some((Path::Founding, 2)));
        assert_eq!(flow(Screen::Start, true, false), Some((Path::Founding, 3)));
        let recover = flow(Screen::Recover, false, false);
        assert_eq!(recover, Some((Path::Joining, 2)));
        assert_eq!(flow(Screen::Layout, true, false), Some((Path::Founding, 4)));
        assert_eq!(flow(Screen::Layout, false, false), Some((Path::Joining, 3)));
        assert_eq!(flow(Screen::Desk, true, false), None);
    }

    #[test]
    fn the_step_tag_names_the_step_and_where_it_falls_on_its_path() {
        assert_eq!(step_tag(Path::Founding, 2), "Models · 3 of 5");
        assert_eq!(step_tag(Path::Joining, 0), "Network · 1 of 4");
        assert_eq!(step_tag(Path::Founding, 4), "Screen layout · 5 of 5");
    }

    #[test]
    fn a_screen_the_desk_opens_or_a_returning_sign_in_shows_no_path() {
        assert_eq!(flow(Screen::Models, false, false), None);
        assert_eq!(flow(Screen::Models, false, true), None);
        assert_eq!(flow(Screen::Phrase { quiz: None }, false, false), None);
        let asked = Some([1, 2, 3]);
        let quiz = Screen::Phrase { quiz: asked };
        assert_eq!(flow(quiz, true, true), None);
        let opening = Screen::Unlock { awaiting: false };
        assert_eq!(flow(opening, false, true), None);
        assert_eq!(flow(opening, true, true), None);
    }
}
