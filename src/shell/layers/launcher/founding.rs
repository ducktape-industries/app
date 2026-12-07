//! The founding screens: a new node set up by the code it printed, the network founded, its models
//! connected while the node sets up (or, from the desk, the models screen alone), and the team
//! that Start makes.

use super::super::super::entities::{
    Adding, Founding, FoundingState, ModelsNext, NodeAt, Progress, Provider, Way,
};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::{NativeInput, TextField};
use super::{Footer, LauncherLayer, LauncherScreen, buttons, progress, row, running, step_rows};
use crate::a11y::Control as _;
use ducktape_host::session::{PROVIDERS, model_name, newest, provider_named, providers_matching};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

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

    fn way_form(
        &self,
        way: Way,
        state: &FoundingState,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> Vec<AnyElement> {
        let fields = &self.fields;
        let busy = Press::busy(state.busy);
        let mut add = Vec::new();
        if let Way::Plan(_) = way {
            if state.login.is_none() {
                return add;
            }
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
        let named = Typed {
            key: "model-name",
            label: "Name",
            mono: false,
            caption: None,
        };
        add.push(self.typed_field(&fields.model_name, named, window, cx, ink));
        let key = Typed {
            key: "model-key",
            label: "API key",
            mono: true,
            caption: Some("It goes to the node sealed; this device keeps only the name."),
        };
        add.push(self.typed_field(&fields.model_key, key, window, cx, ink));
        let added = self.with_typed(
            [&fields.model_name, &fields.model_key],
            |founding, [name, key], cx| founding.add_key(name, key, cx),
        );
        let add_account = ink::button("model-add", "Add account", Kind::Primary, added, busy, ink);
        add.push(
            div()
                .flex()
                .justify_end()
                .child(add_account)
                .into_any_element(),
        );
        add
    }

    fn adding_sheet(
        &self,
        adding: Adding,
        state: &FoundingState,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> AnyElement {
        let press = self.sheet_press(cx);
        let cancel = ink::link_pressed(
            "models-sheet-cancel",
            "Cancel",
            self.on_founding(Founding::cancel_adding),
            true,
            press,
            ink,
        );
        let (title, body) = match adding {
            Adding::Providers => (
                sans(500, 18.)
                    .child(words("models-sheet-title", "Add an account"))
                    .into_any_element(),
                self.provider_rows(window, cx, ink),
            ),
            Adding::Ways { provider, way } => (
                ink::link_pressed(
                    "models-sheet-back",
                    format!("‹ {}", provider.name),
                    self.on_founding(Founding::back_to_providers),
                    false,
                    press,
                    ink,
                ),
                self.ways(provider, way, state, window, cx, ink),
            ),
        };
        let card = div()
            .id("models-sheet")
            .control(Role::Dialog, "Add an account")
            .occlude()
            .w_full()
            .max_w(px(560.))
            .max_h_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .border_1()
            .border_color(ink.line)
            .bg(ink.bg)
            .text_color(ink.ink)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .child(title)
                    .child(cancel),
            )
            .children(body)
            .children(self.founding_error(cx, ink));
        div()
            .id("models-sheet-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .bg(ink.bg.opacity(0.6))
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(crate::a11y::modal(card))
            .into_any_element()
    }

    fn sheet_press(&self, cx: &App) -> Press {
        Press::busy(self.founding.read(cx).changing())
    }

    fn provider_rows(&self, window: &mut Window, cx: &App, ink: &Ink) -> Vec<AnyElement> {
        let press = self.sheet_press(cx);
        let search = &self.fields.model_search;
        let typed = search.state.read(cx).value().to_string();
        let input = search.input(
            "model-search",
            TextField {
                label: "Search providers".into(),
                private: false,
                error: None,
                size: 15.,
            },
            cx,
        );
        let focused = search.focused(window, cx);
        let boxed = field_box(input, focused, ink.field, 44., ink).into_any_element();
        let row = |provider: &'static Provider| {
            let pick = self.on_founding(move |founding, cx| founding.pick_provider(provider, cx));
            let ways = provider.ways.iter().map(|way| way_short(*way));
            let caption = std::iter::once(provider.company).chain(ways);
            let shown = SheetRow {
                id: SharedString::from(format!("provider/{}", provider.id)),
                lead: Some(provider.name),
                title: provider.name.into(),
                caption: caption.collect::<Vec<_>>().join(" · "),
                picked: false,
                press,
            };
            sheet_row(shown, pick, ink)
        };
        let rows: Vec<AnyElement> = providers_matching(&typed).into_iter().map(row).collect();
        let listed = match rows.is_empty() {
            true => vec![
                note(
                    "models-sheet-none",
                    format!("No provider is called \"{}\".", typed.trim()),
                    ink.muted,
                )
                .into_any_element(),
            ],
            false => rows,
        };
        let list = div()
            .id("models-sheet-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(listed);
        vec![boxed, list.into_any_element()]
    }

    fn ways(
        &self,
        provider: &'static Provider,
        picked: Option<Way>,
        state: &FoundingState,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> Vec<AnyElement> {
        let press = self.sheet_press(cx);
        let company = note("models-sheet-company", provider.company, ink.muted);
        let mut shown = vec![company.into_any_element()];
        let choosing = provider.ways.len() > 1;
        if choosing {
            let asked = format!("How will this network reach {}?", provider.name);
            let asked = sans(500, 15.).child(words("models-sheet-ask", asked));
            shown.push(asked.into_any_element());
            let rows = provider.ways.iter().map(|&way| {
                let (title, caption) = way_words(provider, way);
                let pick = self.on_founding(move |founding, cx| founding.pick_way(way, cx));
                let shown = SheetRow {
                    id: SharedString::from(format!("way/{}", way_short(way))),
                    lead: None,
                    title: title.into(),
                    caption,
                    picked: picked == Some(way),
                    press,
                };
                sheet_row(shown, pick, ink)
            });
            shown.push(div().flex().flex_col().children(rows).into_any_element());
        }
        if let Some(way) = picked {
            shown.extend(self.way_form(way, state, window, cx, ink));
        }
        shown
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
            let label = provider_named(provider);
            let label = label.map_or(provider.to_owned(), |known| known.name.to_owned());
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
        let again = failed.then(|| {
            ink::button(
                "installing-again",
                "Try again",
                Kind::Primary,
                self.on_founding(Founding::place),
                false,
                &ink,
            )
        });
        let same_node = state.node_workspace.as_ref().map(|workspace| {
            let reached = format!(
                "A terminal reaches this node with ducktape --workspace {} service stop, or service uninstall.",
                workspace.display()
            );
            note(SharedString::from("installing-same-node"), reached, ink.muted)
        });
        let body = std::iter::once(progress("Node", &state.install, &ink))
            .chain(step_rows(&state.install, &ink))
            .chain(self.founding_error(cx, &ink))
            .chain(same_node.map(|note| note.into_any_element()))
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
                let provider = provider_named(&model.provider);
                let provider = provider.map_or(model.provider.as_str(), |known| known.name);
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
        let opens = match ready {
            true => Press::busy(state.busy),
            false => Press::Off,
        };
        let add = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .child(ink::button(
                "models-add",
                "+ Add an account",
                Kind::Secondary,
                self.on_founding(Founding::add_account),
                opens,
                &ink,
            ))
            .child(note(
                "models-offered",
                offered_caption(&PROVIDERS),
                ink.muted,
            ));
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
        let sheet_closed = state.adding.is_none();
        let error = sheet_closed
            .then(|| self.founding_error(cx, &ink))
            .flatten();
        let body = (setting_up.into_iter().flatten())
            .chain(self.providers(state, to_team, cx, &ink))
            .chain(std::iter::once(add.into_any_element()))
            .chain(error)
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
        let screen = self.frame(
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
        );
        let Some(adding) = state.adding else {
            return screen;
        };
        let sheet = self.adding_sheet(adding, state, window, cx, &ink);
        div()
            .id("models-adding")
            .relative()
            .size_full()
            .child(screen)
            .child(sheet)
            .into_any_element()
    }
}

fn way_short(way: Way) -> &'static str {
    match way {
        Way::Plan(_) => "Plan sign-in",
        Way::Key(_) => "API key",
    }
}

fn way_words(provider: &Provider, way: Way) -> (String, String) {
    match way {
        Way::Plan(_) => (
            format!("Sign in with a {} plan", provider.name),
            format!("Opens {}'s sign-in in your browser.", provider.name),
        ),
        Way::Key(_) => (
            "API key".to_owned(),
            format!("A key you make in your {} account.", provider.company),
        ),
    }
}

fn offered_caption(providers: &[Provider]) -> String {
    let mut ways: Vec<&str> = Vec::new();
    for way in providers.iter().flat_map(|provider| provider.ways) {
        let named = match way {
            Way::Plan(_) => "a plan sign-in",
            Way::Key(_) => "an API key",
        };
        if !ways.contains(&named) {
            ways.push(named);
        }
    }
    let counted = match providers.len() {
        1 => "1 provider".to_owned(),
        count => format!("{count} providers"),
    };
    let either = match ways.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    };
    format!("{counted}: {either}")
}

/// One row of the add-account sheet: a provider or one of its ways.
struct SheetRow {
    id: SharedString,
    lead: Option<&'static str>,
    title: SharedString,
    caption: String,
    picked: bool,
    press: Press,
}

fn sheet_row(shown: SheetRow, pick: impl Fn(&mut App) + 'static, ink: &Ink) -> AnyElement {
    let SheetRow {
        id,
        lead,
        title,
        caption,
        picked,
        press,
    } = shown;
    let disabled = press != Press::Ready;
    let initial = lead.and_then(|name| name.chars().next()).map(|letter| {
        div()
            .size(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(ink.surface)
            .child(sans(500, 14.).child(letter.to_string()))
    });
    let hover = ink.surface;
    let row = div()
        .id(id)
        .control(Role::Button, title.clone())
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(14.))
        .py(px(10.))
        .when(picked, |row| row.bg(ink.surface))
        .when(disabled, |row| row.opacity(0.3))
        .when(!disabled, move |row| {
            row.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(move |_, _, cx| pick(cx))
        })
        .children(initial)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(sans(500, 15.).truncate().child(title))
                .child(
                    sans(400, 13.)
                        .truncate()
                        .text_color(ink.muted)
                        .child(caption),
                ),
        )
        .child(sans(400, 15.).text_color(ink.muted).child("›"));
    crate::a11y::Patch {
        busy: matches!(press, Press::Busy),
        disabled,
        ..Default::default()
    }
    .on(crate::a11y::keyboard(row, ink.ring(false)))
    .into_any_element()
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

    #[test]
    fn the_add_buttons_caption_counts_the_providers_and_names_each_way_once() {
        use super::{PROVIDERS, Provider, Way, offered_caption};
        let plans = Provider {
            id: "plans",
            name: "Plans",
            company: "Plans",
            ways: &[Way::Plan(view_wire::methods::ModelPlan::Claude)],
        };
        let one = offered_caption(std::slice::from_ref(&plans));
        assert_eq!(one, "1 provider: a plan sign-in");
        let both = offered_caption(&PROVIDERS[..1]);
        assert_eq!(both, "1 provider: a plan sign-in or an API key");
        let every = format!(
            "{} providers: a plan sign-in or an API key",
            PROVIDERS.len()
        );
        assert_eq!(offered_caption(&PROVIDERS), every);
    }

    #[gpui_kit::test]
    fn one_button_opens_the_providers_and_a_provider_shows_its_ways_then_the_keys_form(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::shell::entities::Screen;
        use crate::shell::layers::tests::{Seed, drawn, named, open_console, press};
        let seed = Seed {
            screen: Screen::Models,
            ..Seed::boot()
        };
        let (app, _, _, mut native) = open_console(seed, cx);
        let models = drawn(&mut native);
        assert!(named(&models, "+ Add an account"), "{models:?}");
        press("+ Add an account", &mut native);
        let providers = drawn(&mut native);
        for provider in &super::PROVIDERS {
            assert!(named(&providers, provider.name), "{providers:?}");
        }
        press("Claude", &mut native);
        let ways = drawn(&mut native);
        assert!(named(&ways, "Sign in with a Claude plan"), "{ways:?}");
        assert!(named(&ways, "API key"), "{ways:?}");
        assert!(!named(&ways, "Add account"), "a form opened before its way");
        press("API key", &mut native);
        let form = drawn(&mut native);
        assert!(named(&form, "Add account"), "{form:?}");
        press("‹ Claude", &mut native);
        let back = drawn(&mut native);
        assert!(named(&back, "ChatGPT"), "{back:?}");
        press("Cancel", &mut native);
        let closed =
            (app.net.founding).read_with(&native, |founding, _| founding.get().adding.is_none());
        assert!(closed, "Cancel left the sheet open");
    }
}
