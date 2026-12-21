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
//! (`on_session`, `on_account`), a typed secret going in the call; opening
//! a network is one call on `Windows` (`on_windows`), its one owner.

use super::super::entities::{
    Account, Entities, Founding, Known, Observed, Prefs, Progress, Screen, Session, Slice, Windows,
};
use super::super::figure::Figure;
use super::super::ink::{self, *};
use super::super::spin::{self, Spin};
use super::super::{WindowKey, theme};
use super::fields::NativeInput;
use ducktape_host::session::{Part, Stage, Step, Waiting};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

mod account;
mod connect;
mod founding;
mod key;
mod layout;
mod models;
mod recovery;
mod walk;

pub(in crate::shell) const LAUNCHER_SIZE: (f32, f32) = (960., 640.);

const COLUMN_MIN: f32 = 440.;

const FIGURE_W: f32 = 300.;

const _: () = assert!(LAUNCHER_SIZE.0 >= FIGURE_W + COLUMN_MIN);

type Back = (&'static str, &'static str, Box<dyn Fn(&mut App)>);

fn rail(
    walked: &walk::Walk,
    now: Option<String>,
    ink: &Ink,
    t: ducktape_host::locale::Tongue,
) -> Stateful<Div> {
    let phases = walk::phases(t).into_iter().enumerate().map(|(nth, phase)| {
        let here = nth == walked.at;
        let (mark, color, weight) = match nth.cmp(&walked.at) {
            std::cmp::Ordering::Less => ("✓", ink.ink, 400),
            std::cmp::Ordering::Equal => ("●", ink.ink, 600),
            std::cmp::Ordering::Greater => ("○", ink.muted, 400),
        };
        let name = match walked.network.filter(|_| here) {
            Some(network) => format!("{phase} · {network}"),
            None => phase.to_owned(),
        };
        let steps: &[Step] = match here {
            true => walked.steps,
            false => &[],
        };
        let rows = steps.iter().enumerate().map(|(row, step)| {
            let color = match step.progress {
                Progress::Waiting => ink.muted,
                Progress::Failed => ink.danger,
                Progress::Done | Progress::Running => ink.ink,
            };
            div()
                .id(SharedString::from(format!("flow/{nth}/{row}")))
                .flex()
                .items_baseline()
                .gap(px(10.))
                .pl(px(25.))
                .child(
                    progress_mark(step.progress, 12., color)
                        .debug_selector(move || format!("flow/{nth}/{row}/mark")),
                )
                .child(
                    sans(400, 13.)
                        .debug_selector(move || format!("flow/{nth}/{row}/label"))
                        .text_color(color)
                        .child(step.title.clone()),
                )
        });
        let now = now.clone().filter(|_| here && steps.is_empty());
        div()
            .id(SharedString::from(format!("flow/{nth}")))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(12.))
                    .child(sans(500, 13.).text_color(color).child(mark))
                    .child(sans(weight, 15.).text_color(color).child(name)),
            )
            .children(now.map(|now| sans(400, 13.).pl(px(25.)).text_color(ink.muted).child(now)))
            .children(rows)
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

fn row(title: impl Into<String>, caption: impl Into<String>, progress: Progress) -> Step {
    Step {
        title: title.into(),
        caption: caption.into(),
        progress,
        about: String::new(),
        parts: Vec::new(),
    }
}

fn part_list(parts: &[Part], ink: &Ink) -> Option<AnyElement> {
    if parts.is_empty() {
        return None;
    }
    let rows = parts.iter().enumerate().map(|(nth, part)| {
        let color = match part.progress {
            Progress::Waiting => ink.muted,
            Progress::Failed => ink.danger,
            Progress::Done | Progress::Running => ink.ink,
        };
        div()
            .id(SharedString::from(format!("part/{nth}")))
            .flex()
            .items_baseline()
            .gap(px(10.))
            .child(
                progress_mark(part.progress, 12., color)
                    .debug_selector(move || format!("part/{nth}/mark")),
            )
            .child(
                sans(400, 14.)
                    .debug_selector(move || format!("part/{nth}/label"))
                    .text_color(color)
                    .child(part.title.clone()),
            )
    });
    let list = div()
        .id("parts")
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(rows);
    Some(list.into_any_element())
}

fn progress(
    label: &str,
    steps: &[Step],
    ink: &Ink,
    t: ducktape_host::locale::Tongue,
) -> AnyElement {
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
        .child(sans(500, 13.).child(t.says(
            format!("{label} · {done} of {} done", steps.len()),
            format!("{label} · {}개 중 {done}개 완료", steps.len()),
        )))
        .child(
            div()
                .h(px(4.))
                .w_full()
                .bg(ink.line)
                .child(div().h_full().w(relative(filled)).bg(ink.ink)),
        )
        .into_any_element()
}

fn progress_mark(progress: Progress, size: f32, color: Hsla) -> Div {
    sans(500, size)
        .text_color(color)
        .child(progress_glyph(walk::mark(progress), "mark", color))
}

fn step_rows<'a>(steps: &'a [Step], ink: &'a Ink) -> impl Iterator<Item = AnyElement> + 'a {
    steps.iter().enumerate().map(move |(nth, step)| {
        let color = match step.progress {
            Progress::Waiting => ink.muted,
            Progress::Failed => ink.danger,
            Progress::Done | Progress::Running => ink.ink,
        };
        div()
            .id(SharedString::from(format!("step/{nth}")))
            .flex()
            .items_baseline()
            .gap(px(12.))
            .py(px(12.))
            .border_b_1()
            .border_color(ink.line)
            .child(
                progress_mark(step.progress, 15., color)
                    .debug_selector(move || format!("step/{nth}/mark")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        sans(500, 15.)
                            .debug_selector(move || format!("step/{nth}/label"))
                            .child(step.title.clone()),
                    )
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
    fn draw(self, ink: &Ink, wrap: bool) -> Option<Div> {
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
                .when(wrap, |row| row.flex_wrap())
                .items_center()
                .gap(px(16.))
                .px(px(40.))
                .py(px(16.))
                .border_t_1()
                .border_color(ink.line)
                .children(back)
                .child(
                    div()
                        .flex()
                        .when(wrap, |row| row.flex_wrap().min_w_0())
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
                        .children(nudge),
                )
                .child(
                    div()
                        .flex()
                        .when(wrap, |row| row.flex_wrap().min_w_0().justify_end())
                        .items_center()
                        .gap(px(12.))
                        .children(actions),
                ),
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
        Screen::Connect | Screen::Founding | Screen::Models | Screen::Layout | Screen::Desk => {
            Figure::Roll
        }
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
    network_name: NativeInput,
    founder_name: NativeInput,
    team_model: Entity<SelectState<models::Menu>>,
    pub(in crate::shell) answer: NativeInput,
    pub(in crate::shell) model_name: NativeInput,
    pub(in crate::shell) model_search: NativeInput,
    pub(in crate::shell) model_key: NativeInput,
    pub(in crate::shell) model_pasted: NativeInput,
}

pub(in crate::shell) struct LauncherLayer {
    key: WindowKey,
    screen: Observed<Slice<Screen>>,
    session: Observed<Session>,
    account: Observed<Account>,
    founding: Observed<Founding>,
    windows: Entity<Windows>,
    prefs: Observed<Slice<Prefs>>,
    known: Observed<Known>,
    pub(in crate::shell) spin: Entity<Spin>,
    pub(in crate::shell) fields: Fields,
    endpoint: String,
    shown: Screen,
    layout: crate::backend::Layout,
    layout_stop: FocusHandle,
    others: std::collections::BTreeSet<String>,
    team_others: Option<bool>,
    asked: Option<u64>,
    _subscriptions: [Subscription; 5],
}

impl LauncherLayer {
    pub(in crate::shell) fn new(
        entities: &Entities,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = ducktape_host::locale::Tongue::of(cx);
        let (screen, session, account, prefs) = (
            entities.screen.clone(),
            entities.session.clone(),
            entities.account.clone(),
            entities.prefs.clone(),
        );
        let founding = entities.net.founding.clone();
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
        let (items, team_others) = models::choices(
            &founding.read(cx).get().logins,
            false,
            None,
            ducktape_host::locale::Tongue::of(cx),
        );
        let team_model = cx.new(|cx| SelectState::new(items, None, window, cx).searchable(true));
        let confirm = |this: &mut Self, cx: &mut Context<Self>| {
            let submit = this.confirm_details();
            submit(cx);
        };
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
                ducktape_host::locale::Tongue::of(cx).says(
                    "24 words, separated by spaces",
                    "띄어쓰기로 구분한 24개 단어",
                ),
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
                t.says("The address the node printed", "노드가 출력한 주소"),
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
            network_name: NativeInput::new("", false, founding_typed, confirm, window, cx),
            founder_name: NativeInput::new("", false, founding_typed, confirm, window, cx),
            team_model,
            answer: NativeInput::new("", false, founding_typed, unentered, window, cx),
            model_name: NativeInput::new("", false, founding_typed, unentered, window, cx),
            model_search: NativeInput::new(
                t.says("Search providers", "제공자 검색"),
                false,
                founding_typed,
                unentered,
                window,
                cx,
            ),
            model_key: NativeInput::new("", true, founding_typed, unentered, window, cx),
            model_pasted: NativeInput::new(
                ducktape_host::locale::Tongue::of(cx).says(
                    "code#state, or the whole address",
                    "code#state 또는 주소 전체",
                ),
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
            cx.subscribe_in(
                &fields.team_model,
                window,
                |this, _, _: &SelectEvent<models::Menu>, window, cx| {
                    if this.team_others == Some(false) {
                        this.refresh_models(false, window, cx);
                    }
                    this.founding
                        .entity()
                        .update(cx, |founding, cx| founding.clear_error(cx));
                    cx.notify();
                },
            ),
            cx.observe_in(&screen, window, |this, _, window, cx| {
                this.screen_moved(window, cx)
            }),
            cx.observe(&prefs, |this, _, cx| this.draw_figure(cx)),
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.session_moved(window, cx)
            }),
            cx.observe_in(&founding, window, |this, founding, window, cx| {
                this.founding_moved(&founding, window, cx)
            }),
        ];
        Self {
            screen: Observed::new(&screen, cx),
            session: Observed::new(&session, cx),
            account: Observed::new(&account, cx),
            founding: Observed::new(&founding, cx),
            windows: entities.windows.clone(),
            prefs: Observed::new(&prefs, cx),
            known: Observed::new(&entities.known, cx),
            key,
            spin,
            fields,
            endpoint,
            shown,
            layout: Default::default(),
            layout_stop: cx.focus_handle().tab_stop(true),
            others: Default::default(),
            team_others,
            asked: None,
            _subscriptions: subscriptions,
        }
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
    }

    fn session_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let endpoint = &self.session.read(cx).get().endpoint;
        if *endpoint != self.endpoint {
            self.endpoint = endpoint.clone();
            self.fields.endpoint.set(endpoint.clone(), window, cx);
        }
    }

    fn refresh_models(&mut self, expanded: bool, window: &mut Window, cx: &mut Context<Self>) {
        let logins = &self.founding.read(cx).get().logins;
        let selected = self.fields.team_model.read(cx).selected_value();
        let (items, toggle) = models::choices(
            logins,
            expanded,
            selected,
            ducktape_host::locale::Tongue::of(cx),
        );
        self.team_others = toggle;
        self.fields
            .team_model
            .update(cx, |select, cx| select.set_items(items, window, cx));
        cx.notify();
    }

    fn founding_moved(
        &mut self,
        founding: &Entity<Founding>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = match &founding.read(cx).get().stage {
            Stage::Attached(attached) => attached
                .heard
                .as_ref()
                .map(|heard| (heard.seen, heard.waiting.clone())),
            _ => None,
        };
        if let Some((seen, waiting)) = asked {
            let new_question = self.asked != Some(seen);
            if new_question {
                self.asked = Some(seen);
                let default = match waiting {
                    Waiting::Input(input) => match input.kind {
                        ducktape_host::session::InputKind::Text { default } => Some(default),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(default) = default {
                    self.fields.answer.set(default, window, cx);
                }
            }
        }
        let state = founding.read(cx).get();
        let sheet_closed = state.adding.is_none();
        let choosing = matches!(state.stage, Stage::Details)
            || matches!(state.stage.waiting(), Some(Waiting::Details { .. }));
        let fresh = matches!(state.stage, Stage::Closed | Stage::Where | Stage::Address)
            && state.logins.is_empty();
        let sync = fresh || (choosing && sheet_closed);
        if fresh {
            self.fields.network_name.wipe(window, cx);
            self.fields.founder_name.wipe(window, cx);
        }
        if sync {
            self.refresh_models(self.team_others == Some(true), window, cx);
        }
        if sheet_closed {
            let fields = &self.fields;
            let sheet = [
                &fields.model_search,
                &fields.model_name,
                &fields.model_key,
                &fields.model_pasted,
            ];
            for field in sheet {
                field.wipe(window, cx);
            }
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
        let walked = match *self.screen.read(cx).get() {
            Screen::Founding => walk::shown(founding),
            _ => None,
        };
        let t = ducktape_host::locale::Tongue::of(cx);
        let label = walked.as_ref().map_or(label, |walked| walked.tag(t));
        let wrap = walked.is_some();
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
            .border_color(ink.line);
        let picture = picture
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
            .child(gpui_kit::base::PopupRoom::new(
                div()
                    .id("launcher-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(column),
            ))
            .children(footer.draw(&ink, wrap));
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
        let screen = match shown {
            Screen::Connect => self.connect(window, cx),
            Screen::Unlock { .. } => self.unlock(window, cx),
            Screen::Phrase { quiz: None } => self.phrase(window, cx),
            Screen::Phrase { quiz: Some(asked) } => self.phrase_check(asked, window, cx),
            Screen::Recover => self.recover(window, cx),
            Screen::Account { .. } => self.account_step(window, cx),
            Screen::Founding => self.founding_screen(window, cx),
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
    use super::{Ink, Part, Progress, part_list, rail, row, step_rows, walk};
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Pixels, Render, Styled as _, TestAppContext,
        VisualTestContext, Window, div, px, size,
    };

    struct Marks;

    impl Render for Marks {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let ink = Ink::of(design::Look::default(), false);
            let steps = [
                row("Your key", "Kept on this device", Progress::Done),
                row("The network", "Its first block", Progress::Running),
            ];
            let parts = [
                Part {
                    title: "Your agents".into(),
                    progress: Progress::Done,
                },
                Part {
                    title: "Creating the network".into(),
                    progress: Progress::Running,
                },
            ];
            let walked = walk::Walk {
                at: 0,
                steps: &steps,
                network: Some("franklin"),
            };
            let english = ducktape_host::locale::Tongue::English;
            div()
                .flex()
                .flex_col()
                .child(rail(&walked, None, &ink, english))
                .children(part_list(&parts, &ink))
                .children(step_rows(&steps, &ink))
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
    fn the_running_mark_takes_the_done_glyphs_place_beside_its_label(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(600.), px(900.)), |_, _| Marks);
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        let rows = [
            (
                "the walk",
                ["flow/0/0/mark", "flow/0/0/label"],
                ["flow/0/1/mark", "flow/0/1/label"],
            ),
            (
                "a step's parts",
                ["part/0/mark", "part/0/label"],
                ["part/1/mark", "part/1/label"],
            ),
            (
                "a screen's steps",
                ["step/0/mark", "step/0/label"],
                ["step/1/mark", "step/1/label"],
            ),
        ];
        for (place, [done_mark, done_label], [running_mark, running_label]) in rows {
            assert_eq!(
                against_its_label(&mut native, running_mark, running_label),
                against_its_label(&mut native, done_mark, done_label),
                "in {place}, the running mark stands where the done glyph does and its label starts where the done one does"
            );
        }
    }
}
