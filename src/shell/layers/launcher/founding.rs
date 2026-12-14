//! The founding screens, drawn from the founding's stage: where the node runs, its install, the
//! founding the node shows with what it waits on, the network opening, and from the desk the models
//! screen alone.

use super::super::super::entities::{Adding, Founding, FoundingState, NodeAt, Provider, Way};
use super::super::super::ink::{self, *};
use super::super::super::theme;
use super::super::fields::{NativeInput, TextField};
use super::{Back, Footer, LauncherLayer, LauncherScreen, walk};
use crate::a11y::Control as _;
use ducktape_host::session::{
    Attached, Course, Founded, Input, InputKind, PROVIDERS, Stage, Step, TeamModel, Waiting,
    courses, model_name, newest, provider_named, providers_matching,
};
use gpui_kit::component::select::{Select, SelectItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Clone)]
pub(super) struct ModelChoice {
    id: TeamModel,
    label: SharedString,
}

impl SelectItem for ModelChoice {
    type Value = TeamModel;

    fn value(&self) -> &TeamModel {
        &self.id
    }

    fn title(&self) -> SharedString {
        self.label.clone()
    }
}

pub(super) fn choices(state: &FoundingState) -> Vec<ModelChoice> {
    state
        .logins
        .iter()
        .flat_map(|row| {
            row.models.iter().map(move |model| ModelChoice {
                id: TeamModel {
                    login: row.login.clone(),
                    id: model.id.clone(),
                },
                label: format!(
                    "{} · via {} ({})",
                    model.name, row.login.name, row.login.provider
                )
                .into(),
            })
        })
        .collect()
}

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

    fn providers(&self, state: &FoundingState, cx: &Context<Self>, ink: &Ink) -> Vec<AnyElement> {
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
                mono(400, 13.).id(id).child(name).into_any_element()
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

    pub(super) fn founding_screen(&self, window: &mut Window, cx: &App) -> AnyElement {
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

    fn back(&self) -> Back {
        (
            "founding-back",
            "Back",
            Box::new(self.on_founding(Founding::back)),
        )
    }

    fn footer(&self, forward: Vec<AnyElement>, cx: &App, ink: &Ink) -> Footer {
        let state = self.founding.read(cx).get();
        let mut footer = Footer {
            actions: forward,
            ..Footer::default()
        };
        for course in courses(state) {
            let (id, label, kind) = match course {
                Course::Back => {
                    footer.back = Some(self.back());
                    continue;
                }
                Course::TryAgain | Course::RetryStep => {
                    ("founding-try-again", "Try again", Kind::Primary)
                }
                Course::AddModel => (
                    "founding-add-model",
                    "Add a model account…",
                    Kind::Secondary,
                ),
                Course::OpenDesk => ("founding-open-desk", "Open the desk", Kind::Secondary),
                Course::StartOver => ("founding-start-over", "Start over", Kind::Primary),
                Course::Remove => ("founding-remove", "Remove this node", Kind::Secondary),
                Course::Forget => ("founding-forget", "Forget this founding", Kind::Secondary),
            };
            let act = self.on_founding(move |founding, cx| founding.take(course, cx));
            let available = matches!(course, Course::TryAgain | Course::Remove | Course::Forget);
            let pressed = Press::busy(!available && state.busy);
            let button = ink::button(id, label, kind, act, pressed, ink);
            match course {
                Course::Remove | Course::Forget => footer.links.push(button),
                Course::AddModel | Course::OpenDesk => footer.actions.insert(0, button),
                _ => footer.actions.push(button),
            }
        }
        footer
    }

    fn place(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = self.ink(cx);
        let state = self.founding.read(cx).get();
        let remote_only = matches!(state.stage, Stage::Address);
        let remote = remote_only || state.place == NodeAt::Elsewhere;
        let mut body = Vec::new();
        if !remote_only {
            let card =
                |place: NodeAt, id: &'static str, title: &'static str, words: &'static str| {
                    let pick = self.on_founding(move |founding, cx| founding.pick_place(place, cx));
                    let label = if state.place == place {
                        format!("◉ {title}")
                    } else {
                        format!("○ {title}")
                    };
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(ink::button(id, label, Kind::Secondary, pick, false, &ink))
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
                            "This computer",
                            "Ducktape downloads and runs the node here.",
                        ),
                        card(
                            NodeAt::Elsewhere,
                            "place-elsewhere",
                            "Another computer",
                            "Use a node you started with ducktape run.",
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
                "Continue",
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
                "Builds and checks (compute) run on a Linux computer or a Mac. You can add one to your network at any time.",
                ink.muted,
            ))
            .child(ink::link_running(
                "place-compute-guide",
                "How to add compute",
                |cx| cx.open_url(COMPUTE_GUIDE),
                true,
                &ink,
            ));
        body.push(compute.into_any_element());
        body.extend(self.founding_error(cx, &ink));
        self.frame(
            LauncherScreen {
                id: "place",
                caption: "A node of your own.".into(),
                now: None,
                footer: self.footer(vec![go], cx, &ink),
                label: "Node".into(),
                headline: "Where will your network run?".into(),
                lead: Some("Nothing is downloaded or installed until you press Found.".into()),
                body,
            },
            window,
            cx,
        )
    }

    pub(super) fn confirm_details(&self) -> impl Fn(&mut App) + 'static {
        let model = self.fields.team_model.clone();
        let network = self.fields.network_name.state.clone();
        let user = self.fields.founder_name.state.clone();
        let founding = self.founding.entity().clone();
        move |cx| {
            let Some(model) = model.read(cx).selected_value().cloned() else {
                return;
            };
            let network = network.read(cx).value().to_string();
            let user = user.read(cx).value().to_string();
            let empty = network.trim().is_empty() || user.trim().is_empty();
            if empty {
                return;
            }
            founding.update(cx, |founding, cx| {
                founding.confirm(network, user, model, cx)
            });
        }
    }

    fn details(&self, window: &mut Window, cx: &App) -> AnyElement {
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
            name("network-name", "Network name"),
            window,
            cx,
            &ink,
        );
        let user = self.typed_field(
            &fields.founder_name,
            name("founder-name", "Your name"),
            window,
            cx,
            &ink,
        );
        let names = div()
            .flex()
            .gap_4()
            .child(div().flex_1().min_w_0().child(network))
            .child(div().flex_1().min_w_0().child(user));
        let ready = state.logins.iter().any(|row| !row.models.is_empty());
        let accounts = state.logins.iter().enumerate().map(|(index, row)| {
            let login = &row.login;
            let removed = login.clone();
            let remove = self.on_founding(move |founding, cx| founding.remove_login(&removed, cx));
            let provider = provider_named(&login.provider)
                .map_or(login.provider.as_str(), |provider| provider.name);
            let color = if row.models.is_empty() {
                ink.danger
            } else {
                ink.muted
            };
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .justify_between()
                .child(sans(500, 14.).child(format!("{} · {provider}", login.name)))
                .child(note(
                    ("founding-account-status", index),
                    row.status.clone(),
                    color,
                ))
                .child(ink::button(
                    ("founding-remove-login", index),
                    "Remove",
                    Kind::Small,
                    remove,
                    state.busy,
                    &ink,
                ))
        });
        let add = ink::button(
            "founding-add-account",
            "Add a model account…",
            Kind::Secondary,
            self.on_founding(Founding::add_account),
            Press::busy(state.busy),
            &ink,
        );
        let account = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(sans(500, 14.).child("Model accounts"))
            .children(accounts)
            .child(div().flex().child(add));
        let picker = Select::new(&fields.team_model)
            .id("founding-team-model")
            .accessibility_label("Team model")
            .placeholder(if ready {
                "Choose a model"
            } else {
                "No account can answer"
            })
            .disabled(!ready || state.busy);
        let model = field(
            "founding-model-label",
            "Team model",
            picker.into_any_element(),
            None,
            &ink,
        );
        let selected = fields
            .team_model
            .read(cx)
            .selected_value()
            .filter(|selected| state.logins.iter().any(|row| row.offers(selected)));
        let network_missing = fields.network_name.state.read(cx).value().trim().is_empty();
        let name_missing = fields.founder_name.state.read(cx).value().trim().is_empty();
        let missing = match () {
            _ if network_missing => Some("Name your network."),
            _ if name_missing => Some("Enter your name."),
            _ if !ready => Some("Add an account that can answer now."),
            _ if selected.is_none() => Some("Choose a model for your team."),
            _ => None,
        };
        let press = if state.busy {
            Press::Busy
        } else {
            Press::from(missing.is_some())
        };
        let found = ink::button(
            "founding-found",
            "Found",
            Kind::Primary,
            self.confirm_details(),
            press,
            &ink,
        );
        let mut footer = self.footer(vec![found], cx, &ink);
        footer.nudge = match missing {
            Some(reason) => Some(reason.into()),
            None => {
                Some("All usable accounts will be added. Remove any you don’t want billed.".into())
            }
        };
        let mut body = vec![
            names.into_any_element(),
            account.into_any_element(),
            model.into_any_element(),
        ];
        body.extend(self.founding_error(cx, &ink));
        let screen = self.frame(
            LauncherScreen {
                id: "founding-details",
                caption: "A node of your own.".into(),
                now: None,
                footer,
                label: "Details".into(),
                headline: "About your network".into(),
                lead: None,
                body,
            },
            window,
            cx,
        );
        self.with_account_sheet(screen, state, window, cx, &ink)
    }

    fn installing(&self, steps: &[Step], window: &mut Window, cx: &App) -> AnyElement {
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
                caption: "A node of your own.".into(),
                now: None,
                footer: self.footer(Vec::new(), cx, &ink),
                label: "Node".into(),
                headline: walk::installing(steps).into(),
                lead,
                body,
            },
            window,
            cx,
        )
    }

    fn address(&self, window: &mut Window, cx: &App) -> ([AnyElement; 2], AnyElement) {
        let ink = self.ink(cx);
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
        let attach = self.with_typed(
            [&fields.setup_endpoint, &fields.setup_code],
            |founding, [endpoint, code], cx| founding.elsewhere(endpoint, code, cx),
        );
        let go = ink::button(
            "setup-continue",
            "Continue",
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

    fn attached(&self, attached: &Attached, window: &mut Window, cx: &App) -> AnyElement {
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
                    caption: "A node of your own.".into(),
                    now: None,
                    footer: self.footer(Vec::new(), cx, &ink),
                    label: "Network".into(),
                    headline: "Reaching your node".into(),
                    lead: Some(format!(
                        "The node at {} shows its founding here.",
                        attached.endpoint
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
                "Making your founder key".into(),
                None,
                Vec::new(),
                Vec::new(),
            ),
            Waiting::Key { network, .. } => {
                let found = ink::button(
                    "founding-found",
                    format!("Found {network}"),
                    Kind::Primary,
                    self.on_founding(Founding::found),
                    Press::busy(state.busy),
                    &ink,
                );
                let lead = "This device makes the founder's key and signs the network's first steps. You press once; the node does the rest.";
                (
                    format!("Found {network}"),
                    Some(lead.to_owned()),
                    Vec::new(),
                    vec![found],
                )
            }
            Waiting::Details { .. } if walk::asks_details(state) => {
                return self.details(window, cx);
            }
            Waiting::Details { .. } => (
                "Handing over your answers".into(),
                Some("Your model account is sealed for this node.".into()),
                Vec::new(),
                Vec::new(),
            ),
            Waiting::Stopped { why, .. } | Waiting::Failed(why) => {
                let failed = heard
                    .progress
                    .iter()
                    .find(|step| step.progress == ducktape_host::session::Progress::Failed);
                let heading = failed
                    .map(|step| format!("Stopped at {}", step.title))
                    .unwrap_or_else(|| "Founding stopped".into());
                (
                    heading,
                    failed.map(|step| step.caption.clone()),
                    vec![alert("founding-stopped-step", why.clone(), &ink)],
                    Vec::new(),
                )
            }
            Waiting::Working | Waiting::Sign { .. } | Waiting::Done => {
                let (headline, lead) = walk::working(&heard.progress, &heard.waiting);
                (headline, lead, Vec::new(), Vec::new())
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
        let label = "Network".to_owned();
        let screen = self.frame(
            LauncherScreen {
                id: "founding",
                caption: "A node of your own.".into(),
                now: None,
                footer: self.footer(actions, cx, &ink),
                label,
                headline,
                lead: lead.filter(|lead| !lead.is_empty()),
                body,
            },
            window,
            cx,
        );
        self.with_account_sheet(screen, state, window, cx, &ink)
    }

    fn with_account_sheet(
        &self,
        screen: AnyElement,
        state: &FoundingState,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> AnyElement {
        let Some(adding) = state.adding else {
            return screen;
        };
        let sheet = self.adding_sheet(adding, state, window, cx, ink);
        div()
            .id("founding-adding")
            .relative()
            .size_full()
            .child(screen)
            .child(sheet)
            .into_any_element()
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
        match &input.kind {
            InputKind::Text { .. } => {
                let typed = Typed {
                    key: "founding-answer",
                    label: "Answer",
                    mono: false,
                    caption: None,
                };
                let answer = self.typed_field(&self.fields.answer, typed, window, cx, ink);
                let next = self.with_typed([&self.fields.answer], |founding, [text], cx| {
                    founding.answer_text(text, cx)
                });
                let next = ink::button(
                    "founding-next",
                    "Next",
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
                    "Next",
                    Kind::Primary,
                    self.on_founding(Founding::answer_chosen),
                    press,
                    ink,
                );
                (vec![options.into_any_element()], Some(next))
            }
            InputKind::ModelAccount { .. } => {
                let add = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.))
                    .child(ink::button(
                        "founding-add-account",
                        "+ Add a model account",
                        Kind::Primary,
                        self.on_founding(Founding::add_account),
                        Press::busy(busy),
                        ink,
                    ))
                    .child(note(
                        "founding-offered",
                        offered_caption(&PROVIDERS),
                        ink.muted,
                    ));
                (vec![add.into_any_element()], None)
            }
        }
    }

    fn opening(&self, opening: &Founded, window: &mut Window, cx: &App) -> AnyElement {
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
                caption: "A node of your own.".into(),
                now: None,
                footer: self.footer(Vec::new(), cx, &ink),
                label: "Opening".into(),
                headline: format!("Opening {}", opening.network),
                lead: Some(format!(
                    "Finding your account on the network at {}.",
                    opening.endpoint
                )),
                body,
            },
            window,
            cx,
        )
    }

    pub(super) fn models(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let ink = self.ink(cx);
        let founding = self.founding.read(cx);
        let state = founding.get();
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
                Press::busy(state.busy),
                &ink,
            ))
            .child(note(
                "models-offered",
                offered_caption(&PROVIDERS),
                ink.muted,
            ));
        let done = ink::button(
            "models-done",
            "Done",
            Kind::Secondary,
            self.on_founding(Founding::leave_models),
            false,
            &ink,
        );
        let sheet_closed = state.adding.is_none();
        let error = sheet_closed
            .then(|| self.founding_error(cx, &ink))
            .flatten();
        let body = self
            .providers(state, cx, &ink)
            .into_iter()
            .chain(std::iter::once(add.into_any_element()))
            .chain(error)
            .collect();
        let screen = self.frame(
            LauncherScreen {
                id: "models",
                caption: "The models this network reaches, and the sign-ins it reaches them with."
                    .into(),
                now: None,
                footer: Footer {
                    actions: vec![done],
                    ..Footer::default()
                },
                label: "Models".into(),
                headline: "Models".into(),
                lead: Some(
                    "Each subscription this network signs in with, and the models it brings."
                        .into(),
                ),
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
        (true, true) => "☑",
        (true, false) => "☐",
        (false, true) => "◉",
        (false, false) => "○",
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
        .child(sans(500, 14.).child(mark))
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

#[cfg(test)]
mod tests {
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
    fn a_model_can_be_added_before_a_node_is_installed(cx: &mut gpui_kit::TestAppContext) {
        use crate::shell::entities::Screen;
        use crate::shell::layers::tests::{Seed, drawn, named, open_console, press};
        let seed = Seed {
            screen: Screen::Founding,
            ..Seed::boot()
        };
        let (app, _, _, mut native) = open_console(seed, cx);
        press("Continue", &mut native);
        let details = drawn(&mut native);
        assert!(named(&details, "Found"));
        press("Add a model account…", &mut native);
        assert!(named(&drawn(&mut native), "Claude"));
        app.net.founding.read_with(&native, |founding, _| {
            let state = founding.get();
            assert_eq!(state.stage, super::Stage::Details);
            assert!(state.node.is_none());
        });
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
