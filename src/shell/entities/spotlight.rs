//! ⌘K in one window: the typed text and the picked row, and the rows the
//! text finds. The text is written from Spotlight's field as it changes
//! (the field owns what is typed); only the overlay layer reads it, so a
//! keystroke draws Spotlight and nothing else.
use super::{AccountState, Rail, SessionState, Slice, Spot, SpotRow};
use gpui_kit::Context;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpotlightState {
    pub(crate) query: String,
    pub(crate) pick: usize,
}

pub(crate) struct Spotlight(Slice<SpotlightState>);

impl Default for Spotlight {
    fn default() -> Self {
        Self(Slice::new(SpotlightState::default()))
    }
}

impl std::ops::Deref for Spotlight {
    type Target = Slice<SpotlightState>;

    fn deref(&self) -> &Slice<SpotlightState> {
        &self.0
    }
}

impl std::ops::DerefMut for Spotlight {
    fn deref_mut(&mut self) -> &mut Slice<SpotlightState> {
        &mut self.0
    }
}

impl Spotlight {
    pub(crate) fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        let _timed = crate::perf::time(crate::perf::Key::Shell, "reducer.overlay");
        self.set(SpotlightState { query, pick: 0 }, cx);
    }

    pub(crate) fn move_pick(&mut self, down: bool, rows: usize, cx: &mut Context<Self>) {
        let _timed = crate::perf::time(crate::perf::Key::Shell, "reducer.overlay");
        self.edit(
            |spotlight| {
                spotlight.pick = match (down, rows) {
                    (_, 0) => 0,
                    (true, rows) => (spotlight.pick + 1).min(rows - 1),
                    (false, _) => spotlight.pick.saturating_sub(1),
                }
            },
            cx,
        );
    }
}

impl SpotlightState {
    pub(crate) fn rows(
        &self,
        rail: &Rail,
        session: &SessionState,
        account: &AccountState,
        framed: bool,
        on_top: Option<bool>,
        held: Option<&[&'static str]>,
    ) -> Vec<SpotRow> {
        let items = crate::runtime::slot::findable(&session.chain);
        let row = |group, title: String, meta: String, spot| SpotRow {
            group,
            title,
            meta,
            spot,
            held: false,
        };
        let mut rows: Vec<SpotRow> = rail
            .rows()
            .iter()
            .filter(|listed| !listed.empty)
            .map(|listed| SpotRow {
                group: "Programs",
                title: listed.label.clone(),
                meta: listed.group.clone().unwrap_or_default(),
                spot: Spot::Open(listed.program),
                held: held.is_some_and(|held| held.contains(&listed.program)),
            })
            .collect();
        rows.extend(items.iter().map(|item| SpotRow {
            group: "Items",
            title: item.title.clone(),
            meta: String::new(),
            spot: Spot::Link(item.link.clone()),
            held: false,
        }));
        rows.extend(
            session
                .recent_endpoints
                .iter()
                .filter(|entry| entry.url != session.connected_rpc)
                .map(|entry| {
                    row(
                        "Networks",
                        entry.name(),
                        entry.host().to_owned(),
                        Spot::Switch(entry.url.clone()),
                    )
                }),
        );
        if cfg!(not(target_arch = "wasm32")) {
            rows.extend(
                session
                    .recent_endpoints
                    .iter()
                    .filter(|entry| crate::shell::apart::separable(entry, &session.chain).is_some())
                    .map(|entry| {
                        row(
                            "Networks",
                            format!("Open {} separately", entry.name()),
                            entry.host().to_owned(),
                            Spot::Apart(entry.url.clone()),
                        )
                    }),
            );
        }
        rows.push(row(
            "Actions",
            "Help".into(),
            "keys and the desk".into(),
            Spot::Help,
        ));
        rows.push(row(
            "Actions",
            "Ducktape settings".into(),
            "theme, networks".into(),
            Spot::Settings,
        ));
        if held.is_some() {
            rows.push(row(
                "Actions",
                "Notifications".into(),
                "needs you, unread".into(),
                Spot::Notifications,
            ));
            rows.push(row(
                "Actions",
                "Account".into(),
                session.network.clone(),
                Spot::Account,
            ));
        }
        let keyed = !account.signer_key().is_empty();
        if matches!(account.account, Some(None)) && keyed {
            rows.push(row(
                "Actions",
                "Create account".into(),
                session.network.clone(),
                Spot::CreateAccount,
            ));
        }
        if keyed {
            rows.push(row(
                "Actions",
                "Lock".into(),
                "this device's key".into(),
                Spot::Lock,
            ));
        }
        if framed {
            for (title, spot) in [
                ("Fill window", Spot::FillWindow),
                ("Move or size window", Spot::HoldWindow),
            ] {
                rows.push(row("Actions", title.into(), "this desk".into(), spot));
            }
        }
        if let Some(on) = on_top {
            let state = if on { "on" } else { "off" };
            rows.push(row(
                "Actions",
                "Keep on top".into(),
                format!("this window, {state}"),
                Spot::KeepOnTop,
            ));
        }
        for (title, mode) in [
            ("Light appearance", crate::backend::Appearance::Light),
            ("Dark appearance", crate::backend::Appearance::Dark),
            (
                "Match the system's appearance",
                crate::backend::Appearance::System,
            ),
        ] {
            rows.push(row(
                "Actions",
                title.into(),
                String::new(),
                Spot::Appearance(mode),
            ));
        }
        rows.push(row(
            "Actions",
            "Add a network…".into(),
            String::new(),
            Spot::OtherNetwork,
        ));
        if held.is_some() {
            rows.iter_mut()
                .filter(|row| row.group == "Actions")
                .for_each(|row| row.group = "Ducktape");
        }
        let query = self.query.trim().to_lowercase();
        rows.retain(|row| {
            query.is_empty()
                || row.title.to_lowercase().contains(&query)
                || row.meta.to_lowercase().contains(&query)
        });
        rows
    }

    pub(crate) fn picked(&self, rows: &[SpotRow]) -> Option<Spot> {
        rows.get(self.pick).map(|row| row.spot.clone())
    }
}
