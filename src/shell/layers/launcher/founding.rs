//! The founding screens, ported from the fnf boards: a new node set up by the code it printed, the
//! network founded, the set-up steps once the founder's account is made, and the models its node
//! serves.

use super::super::super::entities::{
    Api, Founding, FoundingState, ModelKind, NodeAt, Progress, Start, Tab,
};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::{NativeInput, TextField};
use super::{LauncherLayer, LauncherScreen, buttons, closing};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const APIS: [(Api, &str); 2] = [(Api::Anthropic, "Anthropic"), (Api::OpenAi, "OpenAI")];

const SIGNS: [(ModelKind, &str); 4] = [
    (ModelKind::ClaudePlan, "Sign in with Claude"),
    (ModelKind::ChatGptPlan, "Sign in with ChatGPT"),
    (ModelKind::ApiKey, "Add an API key"),
    (ModelKind::Local, "Add a local server"),
];

const CHAT: &str = "chat";

fn room_link(chain: &str, room: &str) -> Option<String> {
    ducklink::mint(chain, CHAT, &[room])
}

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

    pub(super) fn setup(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let busy = self.founding.read(cx).get().busy;
        let fields = &self.fields;
        let address = Typed {
            key: "setup-endpoint",
            label: "Node address",
            mono: true,
            caption: None,
        };
        let code = Typed {
            key: "setup-code",
            label: "Setup code",
            mono: true,
            caption: Some("Only someone holding this code can found the network."),
        };
        let ask = self.with_typed(
            [&fields.setup_endpoint, &fields.setup_code],
            |founding, [endpoint, code], cx| founding.ask(endpoint, code, cx),
        );
        let verbs = buttons([
            ink::button(
                "setup-back",
                "Back",
                Kind::Secondary,
                self.on_founding(Founding::back),
                false,
                &ink,
            ),
            ink::button(
                "setup-continue",
                "Continue",
                Kind::Primary,
                ask,
                Press::busy(busy),
                &ink,
            ),
        ]);
        let body = [
            Some(self.typed_field(&fields.setup_endpoint, address, window, cx, &ink)),
            Some(self.typed_field(&fields.setup_code, code, window, cx, &ink)),
            self.founding_error(cx, &ink),
            Some(verbs.into_any_element()),
        ];
        self.frame(
            LauncherScreen {
                id: "setup",
                tight: false,
                caption: "A node of your own.".into(),
                back: None,
                label: "[01 / 05] Node".into(),
                headline: "Set up a new node".into(),
                lead: Some("Run ducktape run on the computer that will host your network. It prints a setup code and the address it answers at.".into()),
                body: body.into_iter().flatten().collect(),
            },
            window,
            cx,
        )
    }

    pub(super) fn found(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let state = self.founding.read(cx).get();
        let fields = &self.fields;
        let node = noded_client::hex::hex_encode(&state.node);
        let fingerprint = match (node.get(..8), node.get(node.len().saturating_sub(4)..)) {
            (Some(head), Some(tail)) => format!("ed25519:{head}…{tail}"),
            _ => format!("ed25519:{node}"),
        };
        let facts = div()
            .flex()
            .items_baseline()
            .justify_between()
            .gap(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(ink.line)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(sans(400, 12.).text_color(ink.muted).child("This node"))
                    .child(mono(400, 13.).child(fingerprint)),
            )
            .child(sans(500, 13.).text_color(ink.ink).child("Code matched"));
        let typed_name = fields.network_name.state.read(cx).value().trim().to_owned();
        let name_refused = match typed_name.is_empty() {
            true => None,
            false => ducklink::network_label(&typed_name)
                .err()
                .map(|refused| refused.sentence),
        };
        let named = Typed {
            key: "found-network",
            label: "Network name",
            mono: false,
            caption: Some("Every member and every signed message carries it."),
        };
        let picks = state
            .halo
            .iter()
            .enumerate()
            .map(|(nth, halo)| (Some(nth), halo.clone()))
            .chain(std::iter::once((None, "Other…".to_owned())))
            .map(|(picked, text)| {
                let kind = match picked == state.halo_picked {
                    true => Kind::Primary,
                    false => Kind::Secondary,
                };
                let id = SharedString::from(format!("halo/{text}"));
                let pick = self.on_founding(move |founding, cx| founding.pick_halo(picked, cx));
                ink::button(id, text, kind, pick, false, &ink)
            });
        let halo = field(
            "found-halo-label",
            "Where members reach this node",
            buttons(picks).into_any_element(),
            Some(
                note(
                    "found-halo-caption",
                    "The address this node saw for itself. Pick Other for a public name or a forwarded port.",
                    ink.muted,
                )
                .into_any_element(),
            ),
            &ink,
        );
        let other = state.halo_picked.is_none().then(|| {
            let other = Typed {
                key: "found-halo-other",
                label: "Halo address",
                mono: true,
                caption: None,
            };
            self.typed_field(&fields.halo_other, other, window, cx, &ink)
        });
        let found = self.with_typed(
            [&fields.network_name, &fields.halo_other],
            |founding, [network, other], cx| founding.name(network, other, cx),
        );
        let verbs = buttons([
            ink::button(
                "found-back",
                "Back",
                Kind::Secondary,
                self.on_founding(Founding::back),
                false,
                &ink,
            ),
            ink::button(
                "found-next",
                "Next",
                Kind::Primary,
                found,
                Press::busy(state.busy),
                &ink,
            ),
        ]);
        let body = [
            Some(facts.into_any_element()),
            Some(self.refusable_field(&fields.network_name, named, name_refused, window, cx, &ink)),
            Some(halo.into_any_element()),
            other,
            Some(
                lead(
                    "found-founder",
                    "Your key on this device founds the network and manages its models.",
                    &ink,
                )
                .into_any_element(),
            ),
            self.founding_error(cx, &ink),
            Some(verbs.into_any_element()),
        ];
        self.frame(
            LauncherScreen {
                id: "found",
                tight: false,
                caption: "A node of your own.".into(),
                back: None,
                label: "[02 / 05] Network".into(),
                headline: "Found your network".into(),
                lead: None,
                body: body.into_iter().flatten().collect(),
            },
            window,
            cx,
        )
    }

    pub(super) fn founding_steps(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let founding = self.founding.read(cx);
        let state = founding.get();
        let rows = step_rows(&state.steps, &ink);
        let failed = state
            .steps
            .iter()
            .any(|step| step.progress == Progress::Failed);
        let retry = failed.then(|| {
            ink::button(
                "founding-retry",
                "Try again",
                Kind::Secondary,
                self.on_founding(Founding::retry),
                false,
                &ink,
            )
        });
        let connect = ink::button(
            "founding-next",
            "Next",
            Kind::Primary,
            self.on_founding(Founding::finish_setting_up),
            !founding.set_up_done(),
            &ink,
        );
        let body = rows
            .chain(self.founding_error(cx, &ink))
            .chain(std::iter::once(
                buttons(retry.into_iter().chain(std::iter::once(connect))).into_any_element(),
            ))
            .collect();
        self.frame(
            LauncherScreen {
                id: "founding",
                tight: false,
                caption: "A node of your own.".into(),
                back: None,
                label: "[04 / 05] Setting up".into(),
                headline: format!("Setting up {}", state.network),
                lead: None,
                body,
            },
            window,
            cx,
        )
    }

    fn account_rows(&self, state: &FoundingState, removable: bool, ink: &Ink) -> Vec<AnyElement> {
        let danger = ink.danger;
        let rows = state.accounts.iter().map(|account| {
            let (provider, name) = (account.provider.clone(), account.name.clone());
            let remove = self.on_founding(move |founding, cx| {
                founding.remove(provider.clone(), name.clone(), cx)
            });
            div()
                .id(SharedString::from(format!("model/{}", account.name)))
                .flex()
                .items_baseline()
                .gap(px(16.))
                .py(px(12.))
                .border_b_1()
                .border_color(ink.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(sans(500, 15.).truncate().child(account.name.clone()))
                        .child(
                            sans(400, 13.)
                                .truncate()
                                .text_color(ink.muted)
                                .child(format!(
                                    "{} · {} · {} · {}",
                                    account.provider, account.kind, account.base, account.state
                                )),
                        ),
                )
                .when(removable, |row| {
                    row.child(div().text_color(danger).child(ink::link_running(
                        "model-remove",
                        "Remove",
                        remove,
                        true,
                        ink,
                    )))
                })
                .into_any_element()
        });
        rows.collect()
    }

    fn signing(
        &self,
        state: &FoundingState,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> Vec<AnyElement> {
        let fields = &self.fields;
        let busy = Press::busy(state.busy);
        let mut add = Vec::new();
        let keyed = matches!(state.kind, ModelKind::ApiKey | ModelKind::Local);
        if state.login.is_some() {
            let pasted = Typed {
                key: "model-pasted",
                label: "If the browser doesn't come back",
                mono: true,
                caption: Some(
                    "Paste the code the sign-in page shows, or the whole address the browser ended on. It goes to the node sealed.",
                ),
            };
            add.push(self.typed_field(&fields.model_pasted, pasted, window, cx, ink));
            let finish = self.with_typed([&fields.model_pasted], |founding, [pasted], cx| {
                founding.finish_login(pasted, cx)
            });
            add.push(ink::button(
                "model-finish",
                "Finish",
                Kind::Primary,
                finish,
                busy,
                ink,
            ));
            return add;
        }
        if !keyed {
            return add;
        }
        let named = Typed {
            key: "model-name",
            label: "Name",
            mono: false,
            caption: None,
        };
        add.push(self.typed_field(&fields.model_name, named, window, cx, ink));
        let apis = APIS.map(|(api, text)| {
            let picked = match api == state.api {
                true => Kind::Primary,
                false => Kind::Secondary,
            };
            let pick = self.on_founding(move |founding, cx| founding.pick_api(api, cx));
            ink::button(
                SharedString::from(format!("api/{text}")),
                text,
                picked,
                pick,
                false,
                ink,
            )
        });
        add.push(
            field(
                "model-api-label",
                "Speaks",
                buttons(apis).into_any_element(),
                None,
                ink,
            )
            .into_any_element(),
        );
        if state.kind == ModelKind::Local {
            let base = Typed {
                key: "model-base",
                label: "Server address",
                mono: true,
                caption: Some(
                    "Where the server answers, with the path its API sits under (an OpenAI-style server's usually ends in /v1).",
                ),
            };
            add.push(self.typed_field(&fields.model_base, base, window, cx, ink));
        }
        let key = Typed {
            key: "model-key",
            label: "API key",
            mono: true,
            caption: Some("It goes to the node sealed; this device keeps only the name."),
        };
        add.push(self.typed_field(&fields.model_key, key, window, cx, ink));
        let added = self.with_typed(
            [&fields.model_name, &fields.model_base, &fields.model_key],
            |founding, [name, base, key], cx| founding.add_key(name, base, key, cx),
        );
        add.push(ink::button(
            "model-add",
            "Add account",
            Kind::Primary,
            added,
            busy,
            ink,
        ));
        add
    }

    fn model_rows(&self, state: &FoundingState, ink: &Ink) -> Vec<AnyElement> {
        if state.models.is_empty() {
            let none = "No model listed yet. Sign in to a provider under Accounts.";
            return vec![lead("models-none", none, ink).into_any_element()];
        }
        let rows = state.models.iter().map(|model| {
            let id = SharedString::from(format!("model/{}/{}", model.provider, model.id));
            div()
                .id(id)
                .flex()
                .justify_between()
                .gap(px(12.))
                .py(px(8.))
                .border_b_1()
                .border_color(ink.line)
                .child(sans(500, 15.).text_color(ink.ink).child(model.name.clone()))
                .child(
                    mono(400, 12.)
                        .text_color(ink.muted)
                        .child(format!("{} · {}", model.provider, model.id)),
                )
                .into_any_element()
        });
        rows.collect()
    }

    fn signs(&self, state: &FoundingState, offered: usize, ink: &Ink) -> AnyElement {
        let signs = SIGNS.iter().take(offered).map(|&(kind, text)| {
            let id = SharedString::from(format!("sign/{text}"));
            let sign = self.on_founding(move |founding, cx| founding.sign_in(kind, cx));
            ink::button(
                id,
                text,
                Kind::Secondary,
                sign,
                Press::busy(state.busy),
                ink,
            )
        });
        buttons(signs).into_any_element()
    }

    fn program_row(
        &self,
        offered: &noded_client::wire::Offered,
        shown: bool,
        ink: &Ink,
        cx: &App,
    ) -> AnyElement {
        let state = self.founding.read(cx).get();
        let program = offered.id.clone();
        let caption = match state.needed_by(&program) {
            Some(needer) => format!("On with {needer}"),
            None => offered.summary.clone(),
        };
        let toggled = program.clone();
        let flip = self.on_founding(move |founding, cx| founding.toggle_program(&toggled, cx));
        let picked = program.clone();
        let show = self.on_founding(move |founding, cx| founding.show_program(&picked, cx));
        let switch = ink::switch(
            crate::runtime::intern(&format!("program-switch/{program}")),
            crate::runtime::intern(&format!("Run {}", offered.title)),
            state.runs(&program),
            flip,
            ink,
        );
        div()
            .id(SharedString::from(format!("program/{program}")))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(ink.line)
            .when(shown, |row| row.bg(ink.line))
            .cursor_pointer()
            .on_click(move |_, _, cx| show(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(sans(500, 14.).truncate().child(offered.title.clone()))
                    .child(
                        sans(400, 12.)
                            .text_color(ink.muted)
                            .truncate()
                            .child(caption),
                    ),
            )
            .child(switch)
            .into_any_element()
    }

    fn program_detail(
        &self,
        offered: &noded_client::wire::Offered,
        ink: &Ink,
        cx: &App,
    ) -> AnyElement {
        let state = self.founding.read(cx).get();
        let title = |id: &str| {
            (state.offered().iter())
                .find(|other| other.id == id)
                .map_or_else(|| id.to_owned(), |other| other.title.clone())
        };
        let brings: Vec<String> = (offered.needs.iter())
            .filter(|need| {
                !state
                    .offered()
                    .iter()
                    .any(|other| &other.id == *need && other.required)
            })
            .map(|need| title(need))
            .collect();
        let figure = |key: &'static str, value: String, note: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w(px(120.))
                .child(sans(400, 12.).text_color(ink.muted).child(key))
                .child(sans(500, 15.).child(value))
                .child(sans(400, 12.).text_color(ink.muted).child(note))
        };
        let brought = match brings.len() {
            0 => figure("Brings", "Nothing more".into(), String::new()),
            1 => figure("Brings", "1 app".into(), brings.join(", ")),
            many => figure("Brings", format!("{many} apps"), brings.join(", ")),
        };
        let needed = match state.needed_by(&offered.id) {
            Some(needer) => figure("Needed by", needer.to_owned(), "on while it runs".into()),
            None => figure("Needed by", "None".into(), "nothing else needs it".into()),
        };
        let role = match offered.roles.is_empty() {
            true => figure("Fills a role", "No".into(), String::new()),
            false => figure("Fills a role", "Yes".into(), offered.roles.join(", ")),
        };
        let on = match state.runs(&offered.id) {
            true => "On",
            false => "Off",
        };
        div()
            .id("program-detail")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(12.))
                    .child(sans(500, 17.).child(offered.title.clone()))
                    .child(sans(400, 13.).text_color(ink.muted).child(on))
                    .child(
                        mono(400, 12.)
                            .text_color(ink.muted)
                            .child(offered.id.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(24.))
                    .child(brought)
                    .child(needed)
                    .child(role),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(sans(500, 14.).child("About"))
                    .child(sans(400, 13.).child(offered.summary.clone())),
            )
            .into_any_element()
    }

    pub(super) fn programs(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let state = self.founding.read(cx).get();
        let pickable: Vec<_> = (state.offered().iter())
            .filter(|offered| !offered.required)
            .collect();
        let shown = (state.shown.as_deref())
            .and_then(|id| pickable.iter().find(|offered| offered.id == id))
            .or(pickable.first())
            .copied();
        let mut side = div()
            .id("programs-list")
            .w(px(300.))
            .flex_none()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(ink.line);
        for (group, views) in [("Apps", false), ("Views", true)] {
            let listed: Vec<_> = (pickable.iter())
                .filter(|offered| offered.view == views)
                .collect();
            if listed.is_empty() {
                continue;
            }
            side = side.child(
                sans(400, 12.)
                    .text_color(ink.muted)
                    .px(px(12.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .child(group),
            );
            for offered in listed {
                let is_shown = shown.is_some_and(|shown| shown.id == offered.id);
                side = side.child(self.program_row(offered, is_shown, &ink, cx));
            }
        }
        let grid = div()
            .flex()
            .min_h(px(320.))
            .border_1()
            .border_color(ink.line)
            .child(side)
            .children(shown.map(|offered| self.program_detail(offered, &ink, cx)));
        let picked = (pickable.iter())
            .filter(|offered| state.runs(&offered.id))
            .count();
        let found_in_flight = self.founding.read(cx).found_in_flight();
        let verbs = buttons([
            ink::button(
                "programs-back",
                "Back",
                Kind::Secondary,
                self.on_founding(Founding::back),
                false,
                &ink,
            ),
            ink::button(
                "found-network",
                "Found network",
                Kind::Primary,
                self.on_founding(Founding::found),
                Press::busy(state.busy),
                &ink,
            ),
        ]);
        let body = [
            Some(lead("programs-lead", "Pick what runs from the first block. Leave one off now and add it later in Apps.", &ink).into_any_element()),
            Some(grid.into_any_element()),
            Some(note("programs-picked", format!("{picked} apps picked · add more later in Apps"), ink.muted).into_any_element()),
            Some(note("programs-system", "Always on: programs, valset, identity, blobs, awaits, halo, scheduler, access, ownership, egress. The network does not run without them.", ink.muted).into_any_element()),
            self.founding_error(cx, &ink),
            Some(verbs.into_any_element()),
            found_in_flight.then(|| note("programs-founding", "Founding the network: the node fetches its programs, then founds it. This moves on by itself when the node answers, even if you step back meanwhile.", ink.muted).into_any_element()),
        ];
        self.frame(
            LauncherScreen {
                id: "programs",
                tight: false,
                caption: "A node of your own.".into(),
                back: None,
                label: "[03 / 05] Programs".into(),
                headline: "What this network runs".into(),
                lead: None,
                body: body.into_iter().flatten().collect(),
            },
            window,
            cx,
        )
    }

    pub(super) fn place(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let state = self.founding.read(cx).get();
        let card = |place: NodeAt, title: &'static str, words: &'static str| {
            let pick = self.on_founding(move |founding, cx| founding.pick_place(place, cx));
            let id = SharedString::from(format!("place/{title}"));
            choice(id, title, words, state.place == place, pick, &ink)
        };
        let cards = div().flex().gap(px(8.)).children([
            card(NodeAt::Here, "This computer", "Ducktape downloads the node and starts it in the background. Nothing to type."),
            card(NodeAt::Elsewhere, "Another computer", "A node you started with ducktape run. Enter the address and setup code it printed."),
        ]);
        let verbs = buttons([
            ink::button(
                "place-back",
                "Back",
                Kind::Secondary,
                self.on_founding(Founding::back),
                false,
                &ink,
            ),
            ink::button(
                "place-continue",
                "Continue",
                Kind::Primary,
                self.on_founding(Founding::place),
                false,
                &ink,
            ),
        ]);
        self.frame(
            LauncherScreen {
                id: "place",
                tight: false,
                caption: "A node of your own.".into(),
                back: None,
                label: "[01 / 05] Node".into(),
                headline: "Where will your network run?".into(),
                lead: Some("On a node: a small program that keeps your network and keeps running when the app is closed.".into()),
                body: vec![cards.into_any_element(), verbs.into_any_element()],
            },
            window,
            cx,
        )
    }

    pub(super) fn installing(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let state = self.founding.read(cx).get();
        let failed = state
            .install
            .iter()
            .any(|step| step.progress == Progress::Failed);
        let founded_here = state.founded_here;
        let again = failed.then(|| match founded_here {
            true => ink::button(
                "installing-set-aside",
                "Set it aside and start over",
                Kind::Primary,
                self.on_founding(Founding::set_aside),
                false,
                &ink,
            ),
            false => ink::button(
                "installing-again",
                "Try again",
                Kind::Primary,
                self.on_founding(Founding::place),
                false,
                &ink,
            ),
        });
        let back = ink::button(
            "installing-back",
            "Back",
            Kind::Secondary,
            self.on_founding(Founding::back),
            false,
            &ink,
        );
        let same_node = note(
            SharedString::from("installing-same-node"),
            "A terminal reaches this node with ducktape --workspace ~/.ducktape/local service stop, or service uninstall.",
            ink.muted,
        );
        let body = step_rows(&state.install, &ink)
            .chain(self.founding_error(cx, &ink))
            .chain([
                same_node.into_any_element(),
                buttons(std::iter::once(back).chain(again)).into_any_element(),
            ])
            .collect();
        self.frame(
            LauncherScreen {
                id: "installing",
                tight: false,
                caption: "A node of your own.".into(),
                back: None,
                label: "[01 / 05] Node".into(),
                headline: "Starting your node".into(),
                lead: Some("On this computer, in the background. Founding opens by itself when it answers.".into()),
                body,
            },
            window,
            cx,
        )
    }

    pub(super) fn start(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let state = self.founding.read(cx).get();
        let card = |start: Start, title: &'static str, words: &'static str| {
            let pick = self.on_founding(move |founding, cx| founding.pick_start(start, cx));
            let id = SharedString::from(format!("start/{title}"));
            choice(id, title, words, state.start == start, pick, &ink)
        };
        let cards = div().flex().gap(px(8.)).children([
            card(Start::Team, "Built-in agents", "Agents that work as a team, made now. Work starts at once, and each turn spends model calls."),
            card(Start::Barebones, "Barebones", "No agents. For people who chat, share files and use forge, or who want to build their own agent from scratch. No model calls at all. Make agents any time under Agents."),
        ]);
        let mut body = vec![cards.into_any_element()];
        if state.start == Start::Team {
            let member = |name: &str, about: &str| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(sans(500, 15.).child(SharedString::from(name.to_owned())))
                    .child(
                        sans(400, 13.)
                            .text_color(ink.muted)
                            .child(SharedString::from(about.to_owned())),
                    )
                    .into_any_element()
            };
            let team: Vec<AnyElement> = match &state.onboarding {
                Some(Ok(onboarding)) => (onboarding.members.iter())
                    .map(|seeded| member(&seeded.name, &seeded.about))
                    .collect(),
                Some(Err(why)) => vec![
                    sans(400, 13.)
                        .text_color(ink.muted)
                        .child(SharedString::from(why.clone()))
                        .into_any_element(),
                ],
                None => Vec::new(),
            };
            body.push(
                field(
                    "start-team-label",
                    "Your team",
                    div().flex().flex_col().children(team).into_any_element(),
                    None,
                    &ink,
                )
                .into_any_element(),
            );
            let mut accounts = self.account_rows(state, true, &ink);
            accounts.push(self.signs(state, 3, &ink));
            accounts.extend(self.signing(state, window, cx, &ink));
            accounts.push(
                note(
                    "start-accounts-caption",
                    "Your browser opens the provider's sign-in and comes back here by itself. The token goes to your node sealed to its key; this device never keeps it. Add more later under Models.",
                    ink.muted,
                )
                .into_any_element(),
            );
            body.push(
                field(
                    "start-accounts-label",
                    "Model accounts",
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .children(accounts)
                        .into_any_element(),
                    None,
                    &ink,
                )
                .into_any_element(),
            );
            let models = state.models.iter().enumerate().map(|(nth, model)| {
                let kind = match state.model == Some(nth) {
                    true => Kind::Primary,
                    false => Kind::Secondary,
                };
                let pick = self.on_founding(move |founding, cx| founding.pick_model(nth, cx));
                let id = SharedString::from(format!("start-model/{}/{}", model.provider, model.id));
                ink::button(id, model.name.clone(), kind, pick, false, &ink)
            });
            let unlisted = match (state.models.is_empty(), state.busy || state.asking) {
                (false, _) => None,
                (true, true) => Some(
                    "Asking the providers you signed in to for their models. They show here as soon as one answers; Barebones starts without them.",
                ),
                (true, false) => Some(
                    "None of the providers you signed in to listed a model. Choose Barebones and make agents later under Agents.",
                ),
            };
            let listed = div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(models)
                .children(unlisted.map(|words| note("start-model-unlisted", words, ink.muted)));
            body.push(
                field(
                    "start-model-label",
                    "Model for the agents",
                    listed.into_any_element(),
                    Some(note("start-model-caption", "The models of the providers you signed in to, as each lists them. Change any agent's model later.", ink.muted).into_any_element()),
                    &ink,
                )
                .into_any_element(),
            );
            let local = match state.local {
                true => Kind::Primary,
                false => Kind::Secondary,
            };
            let toggle = self.on_founding(Founding::toggle_local);
            let switch = ink::button(
                "start-local",
                if state.local { "On" } else { "Off" },
                local,
                toggle,
                false,
                &ink,
            );
            let folder = state.local.then(|| {
                let typed = Typed {
                    key: "start-folder",
                    label: "Folder name",
                    mono: true,
                    caption: Some(
                        "Where the agents work: one folder name, which the node keeps in its own home under placed/.",
                    ),
                };
                self.typed_field(&self.fields.local_folder, typed, window, cx, &ink)
            });
            body.push(
                field(
                    "start-local-label",
                    "Let the agents work on this computer",
                    buttons([switch]).into_any_element(),
                    Some(note("start-local-caption", "Agents can read and write files and run commands here, as you, in the folder you choose. Turn it off any time.", ink.muted).into_any_element()),
                    &ink,
                )
                .into_any_element(),
            );
            body.extend(folder);
        }
        body.extend(self.founding_error(cx, &ink));
        let windows = self.windows.clone();
        let session = self.session.entity().clone();
        let begin = self.with_typed(
            [&self.fields.local_folder],
            move |founding, [folder], cx| {
                let (windows, session) = (windows.clone(), session.clone());
                let open = move |room: String, cx: &mut App| {
                    let chain = session.read(cx).get().chain.clone();
                    if let Some(link) = room_link(&chain, &room) {
                        windows.update(cx, |windows, cx| windows.open_link(&link, None, cx));
                    }
                };
                founding.start(folder, open, cx)
            },
        );
        let onboarded = matches!(state.onboarding, Some(Ok(_)));
        let unready = state.start == Start::Team && (state.model.is_none() || !onboarded);
        body.push(
            buttons([ink::button(
                "start-begin",
                "Start",
                Kind::Primary,
                begin,
                Press::busy(state.busy || unready),
                &ink,
            )])
            .into_any_element(),
        );
        self.frame(
            LauncherScreen {
                id: "start",
                tight: false,
                caption: "A node of your own.".into(),
                back: None,
                label: "[05 / 05] Start".into(),
                headline: "How to start".into(),
                lead: None,
                body,
            },
            window,
            cx,
        )
    }

    pub(super) fn models(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let state = self.founding.read(cx).get();
        let rows = self.account_rows(state, true, &ink).into_iter();
        let empty = state
            .accounts
            .is_empty()
            .then(|| lead("models-empty", "No model on this node yet.", &ink).into_any_element());
        let more = state.more.is_some().then(|| {
            ink::link_running(
                "models-more",
                "More",
                self.on_founding(Founding::more_models),
                true,
                &ink,
            )
        });
        let mut add = vec![
            tag("models-add", "Add an account", &ink).into_any_element(),
            self.signs(state, SIGNS.len(), &ink),
        ];
        add.extend(self.signing(state, window, cx, &ink));
        let done = closing(
            [ink::button(
                "models-done",
                "Done",
                Kind::Secondary,
                self.on_founding(Founding::leave_models),
                false,
                &ink,
            )],
            &ink,
        );
        let tabs = [(Tab::Models, "Models"), (Tab::Accounts, "Accounts")].map(|(tab, text)| {
            let kind = match state.tab == tab {
                true => Kind::Primary,
                false => Kind::Secondary,
            };
            let pick = self.on_founding(move |founding, cx| founding.pick_tab(tab, cx));
            let id = SharedString::from(format!("models-tab/{text}"));
            ink::button(id, text, kind, pick, false, &ink)
        });
        let shown: Vec<AnyElement> = match state.tab {
            Tab::Models => self.model_rows(state, &ink),
            Tab::Accounts => rows.chain(empty).chain(more).chain(add).collect(),
        };
        let body = std::iter::once(buttons(tabs).into_any_element())
            .chain(shown)
            .chain(self.founding_error(cx, &ink))
            .chain(std::iter::once(done.into_any_element()))
            .collect();
        self.frame(
            LauncherScreen {
                id: "models",
                tight: true,
                caption: "The models this network reaches, and the sign-ins it reaches them with."
                    .into(),
                back: None,
                label: "Models".into(),
                headline: match state.tab {
                    Tab::Models => "Models".into(),
                    Tab::Accounts => "Accounts".into(),
                },
                lead: None,
                body,
            },
            window,
            cx,
        )
    }
}

fn step_rows<'a>(
    steps: &'a [ducktape_host::session::Step],
    ink: &'a Ink,
) -> impl Iterator<Item = AnyElement> + 'a {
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

fn choice(
    id: SharedString,
    title: &'static str,
    words: &'static str,
    picked: bool,
    pick: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> AnyElement {
    let border = match picked {
        true => ink.ink,
        false => ink.line,
    };
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .on_click(move |_, _, cx| pick(cx))
        .child(sans(500, 15.).child(title))
        .child(sans(400, 13.).text_color(ink.muted).child(words))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_founders_room_mints_a_chat_link_to_it() {
        let link = super::room_link("halving#9a3b4797", "founders").expect("a link");
        let parsed = ducklink::Link::parse(&link).expect("it parses");
        assert_eq!(parsed.tail.join("/"), "founders");
    }
}
