//! The founding screens, drawn from the founding's stage: where the node runs, its install, the
//! founding the node shows with what it waits on, and the network opening.

use super::super::super::entities::{Founding, NodeAt, Phase};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::{NativeInput, TextField};
use super::super::teardown::Sheet;
use super::{Back, Footer, LauncherLayer, LauncherScreen, part_list, walk};
use ducktape_host::locale::Tongue;
use ducktape_host::session::{
    Attached, Course, Founded, Input, InputKind, Stage, Step, Waiting, courses,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const COMPUTE_GUIDE: &str = "https://ducktape.industries/start.html#compute";

struct Typed {
    key: &'static str,
    label: &'static str,
    mono: bool,
    caption: Option<&'static str>,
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
        self.refusable_field(native, typed, None, window, cx, ink)
    }

    fn refusable_field(
        &self,
        native: &NativeInput,
        typed: Typed,
        error: Option<String>,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> AnyElement {
        let Typed {
            key,
            label,
            mono,
            caption,
        } = typed;
        let input = native.input(
            key,
            TextField {
                label: label.into(),
                private: false,
                error,
                size: 15.,
            },
            cx,
        );
        let focused = native.focused(window, cx);
        let boxed = field_box(input, focused, ink.field, 44., ink)
            .when(mono, |boxed| boxed.font_family(theme::FAMILY_MONO));
        let below = caption.map(|caption| {
            note(
                SharedString::from(format!("{key}-caption")),
                caption,
                ink.muted,
            )
            .into_any_element()
        });
        field(
            SharedString::from(format!("{key}-label")),
            label,
            boxed.into_any_element(),
            below,
            ink,
        )
        .into_any_element()
    }

    fn founding_error(&self, cx: &App, ink: &Ink) -> Option<AnyElement> {
        let error = &self.founding.read(cx).get().error;
        (!error.is_empty()).then(|| alert("founding-error", error.clone(), ink))
    }

    fn giving_up(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.teardown.read(cx).get();
        let sheet = Sheet::of(state, self.teardown.entity(), &ink, t);
        self.frame(
            LauncherScreen {
                id: "giving-up",
                caption: t.says("A node of your own.", "나만의 노드.").into(),
                now: None,
                footer: Footer {
                    actions: sheet.verbs,
                    ..Footer::default()
                },
                label: t.says("Removing", "제거").into(),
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
        let stage = self.founding.read(cx).get().stage.clone();
        match stage {
            Stage::Closed | Stage::Where => self.place(window, cx),
            Stage::Details => self.details(window, cx),
            Stage::Installing(steps) => self.installing(&steps, window, cx),
            Stage::Address => self.place(window, cx),
            Stage::Attached(attached) => self.attached(&attached, window, cx),
            Stage::Opening(opening) => self.opening(&opening, window, cx),
        }
    }

    fn ink(&self, cx: &App) -> Ink {
        Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        )
    }

    fn back(&self, t: Tongue) -> Back {
        (
            "founding-back",
            t.says("Back", "뒤로"),
            Box::new(self.on_founding(Founding::back)),
        )
    }

    fn footer(&self, forward: Vec<AnyElement>, cx: &App, ink: &Ink) -> Footer {
        let t = ducktape_host::locale::Tongue::of(cx);
        let state = self.founding.read(cx).get();
        let mut footer = Footer {
            actions: forward,
            ..Footer::default()
        };
        for course in courses(state) {
            let (id, label, kind) = match course {
                Course::Back => {
                    footer.back = Some(self.back(t));
                    continue;
                }
                Course::TryAgain | Course::RetryStep => (
                    "founding-try-again",
                    t.says("Try again", "다시 시도"),
                    Kind::Primary,
                ),
                Course::OpenDesk => (
                    "founding-open-desk",
                    t.says("Open the desk", "데스크 열기"),
                    Kind::Secondary,
                ),
                Course::StartOver => (
                    "founding-start-over",
                    t.says("Start over", "처음부터 다시"),
                    Kind::Primary,
                ),
                Course::Remove => (
                    "founding-remove",
                    t.says("Remove this node", "이 노드 제거"),
                    Kind::Secondary,
                ),
                Course::Forget => (
                    "founding-forget",
                    t.says("Forget this founding", "이 네트워크 만들기 잊기"),
                    Kind::Secondary,
                ),
            };
            let act = self.on_founding(move |founding, cx| founding.take(course, cx));
            let available = matches!(course, Course::TryAgain | Course::Remove | Course::Forget);
            let pressed = Press::busy(!available && state.busy);
            let button = ink::button(id, label, kind, act, pressed, ink);
            match course {
                Course::Remove | Course::Forget => footer.links.push(button),
                Course::OpenDesk => footer.actions.insert(0, button),
                _ => footer.actions.push(button),
            }
        }
        footer
    }

    fn place(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.founding.read(cx).get();
        let remote_only = matches!(state.stage, Stage::Address);
        let remote = remote_only || state.place == NodeAt::Elsewhere;
        let mut body = Vec::new();
        if !remote_only {
            let card =
                |place: NodeAt, id: &'static str, title: &'static str, words: &'static str| {
                    let pick = self.on_founding(move |founding, cx| founding.pick_place(place, cx));
                    let picked = state.place == place;
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(ink::radio_button(id, title, picked, pick, &ink))
                        .child(sans(400, 13.).text_color(ink.muted).child(words))
                };
            body.push(
                div()
                    .flex()
                    .gap_4()
                    .children([
                        card(
                            NodeAt::Here,
                            "place-here",
                            t.says("This computer", "이 컴퓨터"),
                            t.says(
                                "Ducktape downloads and runs the node here.",
                                "Ducktape가 여기서 노드를 내려받아 실행합니다.",
                            ),
                        ),
                        card(
                            NodeAt::Elsewhere,
                            "place-elsewhere",
                            t.says("Another computer", "다른 컴퓨터"),
                            t.says(
                                "Use a node you started with ducktape run.",
                                "ducktape run으로 시작한 노드를 씁니다.",
                            ),
                        ),
                    ])
                    .into_any_element(),
            );
        }
        let go = if remote {
            let (fields, next) = self.address(window, cx);
            body.extend(fields);
            next
        } else {
            ink::button(
                "place-continue",
                t.says("Continue", "계속"),
                Kind::Primary,
                self.on_founding(Founding::place),
                false,
                &ink,
            )
        };
        let compute = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(ink::note(
                "place-compute",
                t.says("Builds and checks (compute) run on a Linux computer or a Mac. You can add one to your network at any time.", "빌드와 확인(compute)은 Linux 컴퓨터나 Mac에서 돌아갑니다. 언제든 네트워크에 추가할 수 있습니다."),
                ink.muted,
            ))
            .child(ink::link_running(
                "place-compute-guide",
                t.says("How to add compute", "compute 추가 방법"),
                |cx| cx.open_url(COMPUTE_GUIDE),
                true,
                &ink,
            ));
        body.push(compute.into_any_element());
        body.extend(self.founding_error(cx, &ink));
        self.frame(
            LauncherScreen {
                id: "place",
                caption: t.says("A node of your own.", "나만의 노드.").into(),
                now: None,
                footer: self.footer(vec![go], cx, &ink),
                label: t.says("Node", "노드").into(),
                headline: t
                    .says(
                        "Where will your network run?",
                        "네트워크를 어디서 돌릴까요?",
                    )
                    .into(),
                lead: Some(
                    t.says(
                        "Nothing is downloaded or installed until you press Found.",
                        "만들기를 누르기 전에는 아무것도 내려받거나 설치하지 않습니다.",
                    )
                    .into(),
                ),
                body,
            },
            window,
            cx,
        )
    }

    pub(super) fn confirm_details(&self) -> impl Fn(&mut App) + 'static {
        let network = self.fields.network_name.state.clone();
        let user = self.fields.founder_name.state.clone();
        let founding = self.founding.entity().clone();
        move |cx| {
            let network = network.read(cx).value().to_string();
            let user = user.read(cx).value().to_string();
            let empty = network.trim().is_empty() || user.trim().is_empty();
            if empty {
                return;
            }
            founding.update(cx, |founding, cx| founding.confirm(network, user, cx));
        }
    }

    fn details(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.founding.read(cx).get();
        let fields = &self.fields;
        let name = |key, label| Typed {
            key,
            label,
            mono: false,
            caption: None,
        };
        let network = self.typed_field(
            &fields.network_name,
            name("network-name", t.says("Network name", "네트워크 이름")),
            window,
            cx,
            &ink,
        );
        let user = self.typed_field(
            &fields.founder_name,
            name("founder-name", t.says("Your name", "내 이름")),
            window,
            cx,
            &ink,
        );
        let names = div()
            .flex()
            .gap_4()
            .child(div().flex_1().min_w_0().child(network))
            .child(div().flex_1().min_w_0().child(user));
        let network_missing = fields.network_name.state.read(cx).value().trim().is_empty();
        let name_missing = fields.founder_name.state.read(cx).value().trim().is_empty();
        let missing = match () {
            _ if network_missing => Some(t.says("Name your network.", "네트워크 이름을 정하세요.")),
            _ if name_missing => Some(t.says("Enter your name.", "이름을 입력하세요.")),
            _ => None,
        };
        let press = if state.busy {
            Press::Busy
        } else {
            Press::from(missing.is_some())
        };
        let found = ink::button(
            "founding-found",
            t.says("Found", "만들기"),
            Kind::Primary,
            self.confirm_details(),
            press,
            &ink,
        );
        let mut footer = self.footer(vec![found], cx, &ink);
        footer.nudge = missing.map(Into::into);
        let mut body = vec![names.into_any_element()];
        body.extend(self.founding_error(cx, &ink));
        self.frame(
            LauncherScreen {
                id: "founding-details",
                caption: t.says("A node of your own.", "나만의 노드.").into(),
                now: None,
                footer,
                label: t.says("Details", "세부 정보").into(),
                headline: t.says("About your network", "네트워크 정보").into(),
                lead: None,
                body,
            },
            window,
            cx,
        )
    }

    fn installing(&self, steps: &[Step], window: &mut Window, cx: &App) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let ink = self.ink(cx);
        let current = steps.iter().find(|step| {
            matches!(
                step.progress,
                ducktape_host::session::Progress::Running
                    | ducktape_host::session::Progress::Failed
            )
        });
        let lead = current.map(|step| format!("{} · {}", step.title, step.caption));
        let body = self.founding_error(cx, &ink).into_iter().collect();
        self.frame(
            LauncherScreen {
                id: "installing",
                caption: t.says("A node of your own.", "나만의 노드.").into(),
                now: None,
                footer: self.footer(Vec::new(), cx, &ink),
                label: t.says("Node", "노드").into(),
                headline: walk::installing(steps, t).into(),
                lead,
                body,
            },
            window,
            cx,
        )
    }

    fn address(&self, window: &mut Window, cx: &App) -> ([AnyElement; 2], AnyElement) {
        let t = ducktape_host::locale::Tongue::of(cx);
        let ink = self.ink(cx);
        let busy = self.founding.read(cx).get().busy;
        let fields = &self.fields;
        let address = Typed {
            key: "setup-endpoint",
            label: t.says("Node address", "노드 주소"),
            mono: true,
            caption: None,
        };
        let code = Typed {
            key: "setup-code",
            label: t.says("Setup code", "설정 코드"),
            mono: true,
            caption: Some(t.says(
                "Only someone holding this code can found the network.",
                "이 코드를 가진 사람만 네트워크를 만들 수 있습니다.",
            )),
        };
        let attach = self.with_typed(
            [&fields.setup_endpoint, &fields.setup_code],
            |founding, [endpoint, code], cx| founding.elsewhere(endpoint, code, cx),
        );
        let go = ink::button(
            "setup-continue",
            t.says("Continue", "계속"),
            Kind::Primary,
            attach,
            Press::busy(busy),
            &ink,
        );
        let fields = [
            self.typed_field(&fields.setup_endpoint, address, window, cx, &ink),
            self.typed_field(&fields.setup_code, code, window, cx, &ink),
        ];
        (fields, go)
    }

    fn attached(&self, attached: &Attached, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let ink = self.ink(cx);
        let state = self.founding.read(cx).get();
        let stopped = (attached.stopped.clone()).map(|why| alert("founding-stopped", why, &ink));
        let Some(heard) = &attached.heard else {
            let body = stopped
                .into_iter()
                .chain(self.founding_error(cx, &ink))
                .collect();
            return self.frame(
                LauncherScreen {
                    id: "founding-reaching",
                    caption: t.says("A node of your own.", "나만의 노드.").into(),
                    now: None,
                    footer: self.footer(Vec::new(), cx, &ink),
                    label: t.says("Network", "네트워크").into(),
                    headline: t.says("Reaching your node", "노드에 닿는 중").into(),
                    lead: Some(t.says(
                        format!("The node at {} shows its founding here.", attached.endpoint),
                        format!(
                            "{}의 노드가 여기서 네트워크 만들기를 보여 줍니다.",
                            attached.endpoint
                        ),
                    )),
                    body,
                },
                window,
                cx,
            );
        };
        let (headline, lead, mut body, actions) = match &heard.waiting {
            Waiting::Input(input) => {
                let (body, next) = self.question(input, attached, state.busy, window, cx, &ink);
                (
                    input.title.clone(),
                    Some(input.caption.clone()),
                    body,
                    next.into_iter().collect(),
                )
            }
            Waiting::Key { .. } if state.busy => (
                t.says("Making your founder key", "창립자 키 만드는 중")
                    .into(),
                None,
                Vec::new(),
                Vec::new(),
            ),
            Waiting::Key { network, .. } => {
                let found = ink::button(
                    "founding-found",
                    t.says(format!("Found {network}"), format!("{network} 만들기")),
                    Kind::Primary,
                    self.on_founding(Founding::found),
                    Press::busy(state.busy),
                    &ink,
                );
                let lead = t.says("This device makes the founder's key and signs the network's first steps. You press once; the node does the rest.", "이 기기가 창립자 키를 만들고 네트워크의 첫 단계에 서명합니다. 한 번만 누르면 나머지는 노드가 합니다.");
                (
                    t.says(format!("Found {network}"), format!("{network} 만들기")),
                    Some(lead.to_owned()),
                    Vec::new(),
                    vec![found],
                )
            }
            Waiting::Details { .. } if walk::asks_details(state) => {
                return self.details(window, cx);
            }
            Waiting::Details { .. } => (
                t.says("Handing over your answers", "답을 넘기는 중").into(),
                None,
                Vec::new(),
                Vec::new(),
            ),
            Waiting::Stopped { why, .. } | Waiting::Failed(why) => {
                let failed = heard
                    .progress
                    .iter()
                    .find(|step| step.progress == ducktape_host::session::Progress::Failed);
                let heading = failed
                    .map(|step| {
                        t.says(
                            format!("Stopped at {}", step.title),
                            format!("{}에서 멈췄습니다", step.title),
                        )
                    })
                    .unwrap_or_else(|| {
                        t.says("Founding stopped", "네트워크 만들기가 멈췄습니다")
                            .into()
                    });
                let parts = failed.map_or(&[][..], |step| step.parts.as_slice());
                let mut body = vec![alert("founding-stopped-step", why.clone(), &ink)];
                body.extend(part_list(parts, &ink));
                (
                    heading,
                    failed.map(|step| step.caption.clone()),
                    body,
                    Vec::new(),
                )
            }
            Waiting::Working | Waiting::Sign { .. } | Waiting::Done => {
                let (headline, lead) = walk::working(&heard.progress, &heard.waiting, t);
                let parts = part_list(walk::parts(&heard.progress), &ink);
                (headline, lead, parts.into_iter().collect(), Vec::new())
            }
        };
        for step in &heard.progress {
            let note =
                step.progress == ducktape_host::session::Progress::Done && !step.caption.is_empty();
            if note {
                body.push(alert("founding-step-result", step.caption.clone(), &ink));
            }
        }
        body.extend(stopped);
        body.extend((attached.refused.clone()).map(|why| alert("founding-refused", why, &ink)));
        body.extend(self.founding_error(cx, &ink));
        let label = t.says("Network", "네트워크").to_owned();
        self.frame(
            LauncherScreen {
                id: "founding",
                caption: t.says("A node of your own.", "나만의 노드.").into(),
                now: None,
                footer: self.footer(actions, cx, &ink),
                label,
                headline,
                lead: lead.filter(|lead| !lead.is_empty()),
                body,
            },
            window,
            cx,
        )
    }

    fn question(
        &self,
        input: &Input,
        attached: &Attached,
        busy: bool,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> (Vec<AnyElement>, Option<AnyElement>) {
        let t = ducktape_host::locale::Tongue::of(cx);
        match &input.kind {
            InputKind::Text { .. } => {
                let typed = Typed {
                    key: "founding-answer",
                    label: t.says("Answer", "답"),
                    mono: false,
                    caption: None,
                };
                let answer = self.typed_field(&self.fields.answer, typed, window, cx, ink);
                let next = self.with_typed([&self.fields.answer], |founding, [text], cx| {
                    founding.answer_text(text, cx)
                });
                let next = ink::button(
                    "founding-next",
                    t.says("Next", "다음"),
                    Kind::Primary,
                    next,
                    Press::busy(busy),
                    ink,
                );
                (vec![answer], Some(next))
            }
            InputKind::Choose { choices, many } => {
                let rows = choices.iter().map(|offered| {
                    let id = offered.id.clone();
                    let pick =
                        self.on_founding(move |founding, cx| founding.toggle(id.clone(), cx));
                    let picked = attached.chosen.contains(&offered.id);
                    option(
                        &offered.id,
                        &offered.title,
                        &offered.caption,
                        picked,
                        *many,
                        pick,
                        ink,
                    )
                });
                let options = match many {
                    true => div().flex().flex_wrap().gap(px(8.)).children(rows),
                    false => div().flex().flex_col().gap(px(8.)).children(rows),
                };
                let unchosen = attached.chosen.is_empty();
                let press = match (busy, unchosen) {
                    (true, _) => Press::Busy,
                    (false, off) => Press::from(off),
                };
                let next = ink::button(
                    "founding-next",
                    t.says("Next", "다음"),
                    Kind::Primary,
                    self.on_founding(Founding::answer_chosen),
                    press,
                    ink,
                );
                (vec![options.into_any_element()], Some(next))
            }
            InputKind::Open { back, .. } => {
                let open = ink::button(
                    "founding-open-page",
                    t.says("Open the page", "페이지 열기"),
                    Kind::Secondary,
                    self.on_founding(Founding::open_page),
                    Press::busy(busy),
                    ink,
                );
                let label = match back.is_empty() {
                    true => t.says("Code from the page", "페이지의 코드"),
                    false => t.says(
                        "Or paste the address the page ended on",
                        "또는 페이지가 끝난 주소 붙여넣기",
                    ),
                };
                let typed = Typed {
                    key: "founding-pasted",
                    label,
                    mono: true,
                    caption: None,
                };
                let pasted = self.typed_field(&self.fields.pasted, typed, window, cx, ink);
                let next = self.with_typed([&self.fields.pasted], |founding, [text], cx| {
                    founding.answer_text(text, cx)
                });
                let next = ink::button(
                    "founding-next",
                    t.says("Next", "다음"),
                    Kind::Primary,
                    next,
                    Press::busy(busy),
                    ink,
                );
                let open = div().flex().child(open).into_any_element();
                (vec![open, pasted], Some(next))
            }
            InputKind::Secret => {
                let typed = Typed {
                    key: "founding-secret",
                    label: t.says("Answer", "답"),
                    mono: true,
                    caption: None,
                };
                let secret = self.typed_field(&self.fields.secret, typed, window, cx, ink);
                let next = self.with_typed([&self.fields.secret], |founding, [text], cx| {
                    founding.answer_text(text, cx)
                });
                let next = ink::button(
                    "founding-next",
                    t.says("Next", "다음"),
                    Kind::Primary,
                    next,
                    Press::busy(busy),
                    ink,
                );
                (vec![secret], Some(next))
            }
            InputKind::ModelAccount { .. } => {
                let older = t.says(
                    "This node asks for a model account the way older apps answered. Update the node, then start again.",
                    "이 노드는 예전 앱 방식으로 모델 계정을 묻습니다. 노드를 업데이트한 뒤 다시 시작하세요.",
                );
                (vec![alert("founding-older-node", older.into(), ink)], None)
            }
        }
    }

    fn opening(&self, opening: &Founded, window: &mut Window, cx: &App) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let ink = self.ink(cx);
        let body = opening
            .stopped
            .clone()
            .map(|why| alert("opening-stopped", why, &ink))
            .into_iter()
            .chain(self.founding_error(cx, &ink))
            .collect();
        self.frame(
            LauncherScreen {
                id: "opening",
                caption: t.says("A node of your own.", "나만의 노드.").into(),
                now: None,
                footer: self.footer(Vec::new(), cx, &ink),
                label: t.says("Opening", "여는 중").into(),
                headline: t.says(
                    format!("Opening {}", opening.network),
                    format!("{} 여는 중", opening.network),
                ),
                lead: Some(t.says(
                    format!(
                        "Finding your account on the network at {}.",
                        opening.endpoint
                    ),
                    format!(
                        "{}의 네트워크에서 내 계정을 찾는 중입니다.",
                        opening.endpoint
                    ),
                )),
                body,
            },
            window,
            cx,
        )
    }
}

fn option(
    id: &str,
    title: &str,
    caption: &str,
    picked: bool,
    many: bool,
    pick: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> AnyElement {
    let border = match picked {
        true => ink.ink,
        false => ink.line,
    };
    let mark = match (many, picked) {
        (true, true) => "icons/square-check.svg",
        (true, false) => "icons/square.svg",
        (false, picked) => radio_mark(picked),
    };
    let words = (!caption.is_empty()).then(|| {
        sans(400, 12.)
            .text_color(ink.muted)
            .child(caption.to_owned())
    });
    div()
        .id(SharedString::from(format!("founding-option/{id}")))
        .when(many, |row| row.w(px(200.)))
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
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(sans(500, 14.).child(title.to_owned()))
                .children(words.filter(|_| !many)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    #[gpui_kit::test]
    fn a_page_to_open_offers_its_button_and_a_paste_field_and_a_secret_is_typed_masked(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::shell::entities::Screen;
        use crate::shell::layers::tests::{Seed, drawn, named, open_console, press};
        use ducktape_host::session::{FoundingState, Heard};
        let seed = Seed {
            screen: Screen::Founding,
            ..Seed::boot()
        };
        let (app, _, _, mut native) = open_console(seed, cx);
        let asking = |kind: super::InputKind, seen| {
            let heard = Heard {
                founding: 1,
                seen,
                progress: Vec::new(),
                waiting: super::Waiting::Input(super::Input {
                    title: "A model account".into(),
                    caption: String::new(),
                    kind,
                }),
            };
            FoundingState {
                stage: super::Stage::Attached(super::Attached {
                    endpoint: "http://127.0.0.1:8545".into(),
                    network: Some("pond".into()),
                    heard: Some(heard),
                    chosen: Vec::new(),
                    stopped: None,
                    refused: None,
                }),
                ..FoundingState::default()
            }
        };
        let page = super::InputKind::Open {
            url: "https://example.com/authorize".into(),
            back: String::new(),
        };
        let founding = app.net.founding.clone();
        founding.update(&mut native, |founding, cx| {
            founding.seed(asking(page, 1), cx)
        });
        let shown = drawn(&mut native);
        assert!(named(&shown, "Open the page"), "{shown:?}");
        assert!(named(&shown, "Code from the page"), "{shown:?}");
        let secret = asking(super::InputKind::Secret, 2);
        founding.update(&mut native, |founding, cx| founding.seed(secret, cx));
        let shown = drawn(&mut native);
        assert!(named(&shown, "Answer"), "{shown:?}");
        press("Next", &mut native);
        let refused = founding.read_with(&native, |founding, _| founding.get().error.clone());
        assert_eq!(refused, "Write an answer first.");
    }

    #[gpui_kit::test]
    fn a_founding_given_up_shows_what_goes_and_deletes_it_only_once_confirmed(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::shell::entities::Screen;
        use crate::shell::layers::tests::{Seed, drawn, named, open_console, press};
        use ducktape_host::contract::testing::computer_for_test;
        use ducktape_teardown::{AccountKeys, Chain, OnChain, Plan, Untold, Walk, What, Workspace};
        let computer = computer_for_test(None, Vec::new());
        let seed = Seed {
            screen: Screen::Founding,
            ..Seed::boot()
        };
        let (app, _, _, mut native) = open_console(seed, cx);
        let node = Workspace {
            path: "/nodes/a".into(),
            bytes: 1,
        };
        let given_up = Chain {
            name: "pond".to_owned(),
            founded: 7,
            genesis: None,
        };
        let walk = Walk::new(Plan {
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
        assert!(named(&shown, "Delete the node's workspace"), "{shown:?}");
        assert!(computer.removed().is_empty(), "deleted before the confirm");
        press("End network", &mut native);
        assert_eq!(computer.removed(), vec![What::Workspace("/nodes/a".into())]);
    }
}
