//! The founding screens: a new node set up by the code it printed, the network founded, its models
//! connected while the node sets up (or, from the desk, the models screen alone), and the team
//! that Start makes.

use super::super::super::entities::{
    Api, Founding, FoundingState, ModelKind, ModelsNext, NodeAt, Progress,
};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::{NativeInput, TextField};
use super::{Footer, LauncherLayer, LauncherScreen, buttons, progress, row, running, step_rows};
use ducktape_host::session::{OFFERED, model_name, newest};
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
        let reaching = fields
            .setup_endpoint
            .state
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let asking = Vec::from_iter(busy.then(|| {
            row(
                format!("Asking the node at {reaching}"),
                "It checks the setup code and says what it is",
                Progress::Running,
            )
        }));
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
        let go = ink::button(
            "setup-continue",
            match busy {
                true => "Checking…",
                false => "Continue",
            },
            Kind::Primary,
            ask,
            Press::busy(busy),
            &ink,
        );
        let body = [
            Some(self.typed_field(&fields.setup_endpoint, address, window, cx, &ink)),
            Some(self.typed_field(&fields.setup_code, code, window, cx, &ink)),
            self.founding_error(cx, &ink),
        ]
        .into_iter()
        .flatten()
        .chain(step_rows(&asking, &ink));
        self.frame(
            LauncherScreen {
                id: "setup",
                caption: "A node of your own.".into(),
                now: running(&asking),
                footer: Footer {
                    back: Some(("setup-back", "Back", Box::new(self.on_founding(Founding::back)))),
                    actions: vec![go],
                    ..Footer::default()
                },
                label: "Node".into(),
                headline: "Set up a new node".into(),
                lead: Some("Run ducktape run on the computer that will host your network. It prints a setup code and the address it answers at.".into()),
                body: body.collect(),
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
        let go = ink::button(
            "found-next",
            "Next",
            Kind::Primary,
            found,
            Press::busy(state.busy),
            &ink,
        );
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
            (!state.found.is_empty()).then(|| progress("Founding", &state.found, &ink)),
        ]
        .into_iter()
        .flatten()
        .chain(step_rows(&state.found, &ink));
        self.frame(
            LauncherScreen {
                id: "found",
                caption: "A node of your own.".into(),
                now: running(&state.found),
                footer: Footer {
                    back: Some((
                        "found-back",
                        "Back",
                        Box::new(self.on_founding(Founding::back)),
                    )),
                    nudge: (!state.found.is_empty())
                        .then(|| "Each step ticks as the node answers.".into()),
                    actions: vec![go],
                    ..Footer::default()
                },
                label: "Network".into(),
                headline: "Found your network".into(),
                lead: None,
                body: body.collect(),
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
        let body = std::iter::once(progress(&state.network, &state.steps, &ink))
            .chain(rows)
            .chain(self.founding_error(cx, &ink))
            .collect();
        let waiting = !founding.set_up_done();
        self.frame(
            LauncherScreen {
                id: "founding",
                caption: "A node of your own.".into(),
                now: running(&state.steps),
                footer: Footer {
                    nudge: waiting.then(|| "Each step ticks as the node answers.".into()),
                    actions: retry.into_iter().chain(std::iter::once(connect)).collect(),
                    ..Footer::default()
                },
                label: "Setting up".into(),
                headline: format!("Setting up {}", state.network),
                lead: None,
                body,
            },
            window,
            cx,
        )
    }

    fn account_rows(&self, state: &FoundingState, provider: &str, ink: &Ink) -> Vec<AnyElement> {
        let danger = ink.danger;
        let theirs = state.accounts.iter();
        let theirs = theirs.filter(|account| account.provider == provider);
        let rows = theirs.map(|account| {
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
                .child(div().text_color(danger).child(ink::link_running(
                    "model-remove",
                    "Remove",
                    remove,
                    true,
                    ink,
                )))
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

    fn providers(
        &self,
        state: &FoundingState,
        pick: bool,
        cx: &Context<Self>,
        ink: &Ink,
    ) -> Vec<AnyElement> {
        let mut providers: Vec<&str> = Vec::new();
        let named = state
            .accounts
            .iter()
            .map(|account| account.provider.as_str());
        let listed = state.models.iter().map(|model| model.provider.as_str());
        for provider in named.chain(listed) {
            if !providers.contains(&provider) {
                providers.push(provider);
            }
        }
        if providers.is_empty() {
            let none = match state.asking {
                true => "Asking the providers you signed in to for their models.",
                false => "No account yet. Each subscription you sign in to brings its models.",
            };
            return vec![lead("models-none", none, ink).into_any_element()];
        }
        let leading = newest(&state.models);
        let this = cx.weak_entity();
        let group = |provider: &str| {
            let label = OFFERED.iter().find(|(id, _)| *id == provider);
            let label = label.map_or(provider.to_owned(), |(_, name)| (*name).to_owned());
            let theirs =
                (0..state.models.len()).filter(|nth| state.models[*nth].provider == provider);
            let (first, rest): (Vec<usize>, Vec<usize>) =
                theirs.partition(|nth| leading.contains(nth));
            let others = self.others.contains(provider);
            let shown = first.iter().chain(rest.iter().filter(|_| others));
            let chip = |nth: usize| {
                let model = &state.models[nth];
                let id = SharedString::from(format!("model/{}/{}", model.provider, model.id));
                let name = model_name(&state.models, nth).to_owned();
                let kind = match state.model == Some(nth) {
                    true => Kind::Primary,
                    false => Kind::Secondary,
                };
                match pick {
                    true => {
                        let choose =
                            self.on_founding(move |founding, cx| founding.pick_model(nth, cx));
                        ink::button(id, name, kind, choose, false, ink)
                    }
                    false => mono(400, 13.).id(id).child(name).into_any_element(),
                }
            };
            let models: Vec<AnyElement> = shown.map(|&nth| chip(nth)).collect();
            let this = this.clone();
            let expanding = provider.to_owned();
            let flip = move |cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    if !this.others.remove(&expanding) {
                        this.others.insert(expanding.clone());
                    }
                    cx.notify();
                });
            };
            let toggle = (!rest.is_empty()).then(|| {
                let text = match others {
                    true => "Newest only".to_owned(),
                    false => format!("Others ({})", rest.len()),
                };
                ink::link_running("models-others", text, flip, true, ink)
            });
            div()
                .id(SharedString::from(format!("models-provider/{provider}")))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(tag("models-provider", label, ink))
                .children(self.account_rows(state, provider, ink))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .children(models)
                        .children(toggle),
                )
                .into_any_element()
        };
        providers.into_iter().map(group).collect()
    }

    fn signs(&self, state: &FoundingState, offered: usize, locked: bool, ink: &Ink) -> AnyElement {
        let press = match locked {
            true => Press::Off,
            false => Press::busy(state.busy),
        };
        let signs = SIGNS.iter().take(offered).map(|&(kind, text)| {
            let id = SharedString::from(format!("sign/{text}"));
            let sign = self.on_founding(move |founding, cx| founding.sign_in(kind, cx));
            ink::button(id, text, Kind::Secondary, sign, press, ink)
        });
        buttons(signs).into_any_element()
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
        let go = ink::button(
            "place-continue",
            "Continue",
            Kind::Primary,
            self.on_founding(Founding::place),
            false,
            &ink,
        );
        let here = state.place == NodeAt::Here;
        self.frame(
            LauncherScreen {
                id: "place",
                caption: "A node of your own.".into(),
                now: None,
                footer: Footer {
                    back: Some(("place-back", "Back", Box::new(self.on_founding(Founding::back)))),
                    nudge: here.then(|| "Next: download and start the node here.".into()),
                    actions: vec![go],
                    ..Footer::default()
                },
                label: "Node".into(),
                headline: "Where will your network run?".into(),
                lead: Some("On a node: a small program that keeps your network and keeps running when the app is closed.".into()),
                body: vec![cards.into_any_element()],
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
        let same_node = note(
            SharedString::from("installing-same-node"),
            "A terminal reaches this node with ducktape --workspace ~/.ducktape/local service stop, or service uninstall.",
            ink.muted,
        );
        let body = std::iter::once(progress("Node", &state.install, &ink))
            .chain(step_rows(&state.install, &ink))
            .chain(self.founding_error(cx, &ink))
            .chain([same_node.into_any_element()])
            .collect();
        self.frame(
            LauncherScreen {
                id: "installing",
                caption: "A node of your own.".into(),
                now: running(&state.install),
                footer: Footer {
                    back: Some((
                        "installing-back",
                        "Back",
                        Box::new(self.on_founding(Founding::back)),
                    )),
                    nudge: (!failed).then(|| "Founding opens by itself.".into()),
                    actions: again.into_iter().collect(),
                    ..Footer::default()
                },
                label: "Node".into(),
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
        let mut body = Vec::new();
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
        let picked = state
            .model
            .and_then(|nth| state.models.get(nth).map(|model| (nth, model)));
        let their_model = match picked {
            Some((nth, model)) => {
                let provider = OFFERED.iter().find(|(id, _)| *id == model.provider);
                let provider = provider.map_or(model.provider.as_str(), |(_, name)| *name);
                format!("{} · {provider}", model_name(&state.models, nth))
            }
            None => "None picked yet: go back to Models.".to_owned(),
        };
        body.push(
            field(
                "start-model-label",
                "Their model",
                sans(400, 15.).child(their_model).into_any_element(),
                Some(
                    note(
                        "start-model-caption",
                        "Change any agent's model later.",
                        ink.muted,
                    )
                    .into_any_element(),
                ),
                &ink,
            )
            .into_any_element(),
        );
        body.extend(self.founding_error(cx, &ink));
        let room = match &state.onboarding {
            Some(Ok(onboarding)) => format!(" in #{}", onboarding.room),
            _ => String::new(),
        };
        let words = format!(
            "They work with you on {}. Start makes their accounts, writes their prompts and opens their rooms; then they say hello{room}, and help opens in front.",
            state.network
        );
        let back = (!state.busy).then(|| -> super::Back {
            (
                "start-back",
                "Models",
                Box::new(self.on_founding(Founding::back)),
            )
        });
        let windows = self.windows.clone();
        let session = self.session.entity().clone();
        let begin = self.on_founding(move |founding, cx| {
            let (windows, session) = (windows.clone(), session.clone());
            let open = move |room: String, cx: &mut App| {
                let chain = session.read(cx).get().chain.clone();
                if let Some(link) = room_link(&chain, &room) {
                    windows.update(cx, |windows, cx| windows.open_link(&link, None, cx));
                }
            };
            founding.start(open, cx)
        });
        let onboarded = matches!(state.onboarding, Some(Ok(_)));
        let unready = state.model.is_none() || !onboarded;
        let start = ink::button(
            "start-begin",
            match state.busy {
                true => "Starting…",
                false => "Start",
            },
            Kind::Primary,
            begin,
            Press::busy(state.busy || unready),
            &ink,
        );
        body.extend((!state.team.is_empty()).then(|| progress("Team", &state.team, &ink)));
        body.extend(step_rows(&state.team, &ink));
        self.frame(
            LauncherScreen {
                id: "start",
                caption: "A node of your own.".into(),
                now: running(&state.team),
                footer: Footer {
                    back,
                    actions: vec![start],
                    ..Footer::default()
                },
                label: "Team".into(),
                headline: "Meet your team".into(),
                lead: Some(words),
                body,
            },
            window,
            cx,
        )
    }

    pub(super) fn models(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let founding = self.founding.read(cx);
        let state = founding.get();
        let to_team = state.models_next == ModelsNext::Team;
        let ready = founding.set_up_done();
        let failed = (state.steps.iter()).any(|step| step.progress == Progress::Failed);
        let retry = failed.then(|| {
            ink::button(
                "models-retry",
                "Try again",
                Kind::Secondary,
                self.on_founding(Founding::retry),
                false,
                &ink,
            )
        });
        let setting_up = (!ready).then(|| {
            std::iter::once(progress(&state.network, &state.steps, &ink))
                .chain(step_rows(&state.steps, &ink))
        });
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
            self.signs(state, SIGNS.len(), !ready, &ink),
        ];
        add.extend(self.signing(state, window, cx, &ink));
        add.push(
            note(
                "models-sealed",
                "Your browser opens the provider's sign-in and comes back here by itself. The token goes to your node sealed to its key; this device never keeps it.",
                ink.muted,
            )
            .into_any_element(),
        );
        let unpicked = !ready || state.model.is_none();
        let next = match (state.busy, unpicked) {
            (true, _) => Press::Busy,
            (false, off) => Press::from(off),
        };
        let go = match to_team {
            true => ink::button(
                "models-next",
                "Next",
                Kind::Primary,
                self.on_founding(Founding::meet_team),
                next,
                &ink,
            ),
            false => ink::button(
                "models-done",
                "Done",
                Kind::Secondary,
                self.on_founding(Founding::leave_models),
                false,
                &ink,
            ),
        };
        let body = (setting_up.into_iter().flatten())
            .chain(self.providers(state, to_team, cx, &ink))
            .chain(more)
            .chain(add)
            .chain(self.founding_error(cx, &ink))
            .collect();
        let nudge = match (to_team, ready) {
            (false, _) => None,
            (true, false) => Some(format!(
                "Sign-in opens once {} holds model accounts.",
                state.network
            )),
            (true, true) => Some("Next: meet your team.".to_owned()),
        };
        let (headline, words) = match to_team {
            true => (
                "Connect your models",
                "Each subscription you sign in to brings its models. Pick the one your agents start on.",
            ),
            false => (
                "Models",
                "Each subscription this network signs in with, and the models it brings.",
            ),
        };
        self.frame(
            LauncherScreen {
                id: "models",
                caption: "The models this network reaches, and the sign-ins it reaches them with."
                    .into(),
                now: (!ready).then(|| running(&state.steps)).flatten(),
                footer: Footer {
                    nudge,
                    actions: retry.into_iter().chain(std::iter::once(go)).collect(),
                    ..Footer::default()
                },
                label: "Models".into(),
                headline: headline.into(),
                lead: Some(words.into()),
                body,
            },
            window,
            cx,
        )
    }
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
