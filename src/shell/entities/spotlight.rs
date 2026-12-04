//! ⌘K in one window: the typed text and the picked row, the rows it can list, and the
//! ones the text finds, best fit first. The field owns what is typed and writes it here;
//! only the overlay layer reads it, so a keystroke draws Spotlight and nothing else.
use super::{AccountState, Rail, SessionState, Slice, Spot, SpotRow};
use crate::backend::RecentRow;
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

const PROGRAM: &str = "Program";
const NETWORK: &str = "Network";
const COMMAND: &str = "Command";
const RECENT: &str = "Recent";
const ALL: &str = "All";

impl SpotlightState {
    pub(crate) fn listed(
        &self,
        rail: &Rail,
        session: &SessionState,
        account: &AccountState,
        framed: bool,
        on_top: Option<bool>,
        held: Option<&[&'static str]>,
    ) -> Vec<SpotRow> {
        let items = crate::runtime::slot::findable(&session.chain);
        let row = |kind: &str, title: String, meta: String, spot| SpotRow {
            kind: kind.to_owned(),
            title,
            meta,
            spot,
            held: false,
            section: None,
        };
        let mut rows: Vec<SpotRow> = rail
            .rows()
            .iter()
            .filter(|listed| !listed.empty)
            .map(|listed| SpotRow {
                kind: PROGRAM.to_owned(),
                title: listed.label.clone(),
                meta: listed.group.clone().unwrap_or_default(),
                spot: Spot::Open(listed.program),
                held: held.is_some_and(|held| held.contains(&listed.program)),
                section: None,
            })
            .collect();
        rows.extend(items.into_iter().map(|(program, item)| {
            let offered_by = (rail.rows().iter())
                .find(|listed| listed.program == program)
                .map_or_else(|| program.to_owned(), |listed| listed.label.clone());
            row(
                &offered_by,
                item.title,
                String::new(),
                Spot::Link(item.link),
            )
        }));
        for network in ducktape_host::session::networks_of(session) {
            let host = network.node_in_use().host().to_owned();
            rows.extend(
                network
                    .offers(ducktape_host::session::Surface::Switcher, false)
                    .into_iter()
                    .map(|action| {
                        row(
                            NETWORK,
                            network.label(),
                            host.clone(),
                            Spot::Network(action),
                        )
                    }),
            );
        }
        rows.push(row(
            COMMAND,
            "Help".into(),
            "keys and the desk".into(),
            Spot::Help,
        ));
        rows.push(row(
            COMMAND,
            "Ducktape settings".into(),
            "theme, networks".into(),
            Spot::Settings,
        ));
        if held.is_some() {
            rows.push(row(
                COMMAND,
                "Notifications".into(),
                "needs you, unread".into(),
                Spot::Notifications,
            ));
            rows.push(row(
                COMMAND,
                "Account".into(),
                session.network.clone(),
                Spot::Account,
            ));
        }
        let keyed = !account.signer_key().is_empty();
        if matches!(account.account, Some(None)) && keyed {
            rows.push(row(
                COMMAND,
                "Create account".into(),
                session.network.clone(),
                Spot::CreateAccount,
            ));
        }
        if keyed {
            rows.push(row(
                COMMAND,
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
                rows.push(row(COMMAND, title.into(), "this desk".into(), spot));
            }
        }
        if let Some(on) = on_top {
            let state = if on { "on" } else { "off" };
            rows.push(row(
                COMMAND,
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
                COMMAND,
                title.into(),
                String::new(),
                Spot::Appearance(mode),
            ));
        }
        for action in ducktape_host::session::SWITCHER_TAIL {
            let title = match action {
                ducktape_host::session::NetworkAction::Manage => "Manage networks…",
                _ => "Add a network…",
            };
            rows.push(row(
                COMMAND,
                title.into(),
                String::new(),
                Spot::Network(action),
            ));
        }
        rows
    }

    pub(crate) fn found(&self, listed: Vec<SpotRow>, recent: &[RecentRow]) -> Vec<SpotRow> {
        let query = self.query.trim().to_lowercase();
        match query.is_empty() {
            true => recent_first(listed, recent),
            false => ranked(listed, &query, recent),
        }
    }

    pub(crate) fn picked(&self, rows: &[SpotRow]) -> Option<Spot> {
        rows.get(self.pick).map(|row| row.spot.clone())
    }
}

fn recent_first(mut listed: Vec<SpotRow>, recent: &[RecentRow]) -> Vec<SpotRow> {
    let mut rows = Vec::with_capacity(listed.len());
    for opened in recent {
        if let Some(at) = listed.iter().position(|row| row.spot.key() == opened.key) {
            rows.push(SpotRow {
                section: Some(RECENT),
                ..listed.remove(at)
            });
        }
    }
    if rows.is_empty() {
        return listed;
    }
    rows.extend(listed.into_iter().map(|row| SpotRow {
        section: Some(ALL),
        ..row
    }));
    rows
}

fn ranked(listed: Vec<SpotRow>, query: &str, recent: &[RecentRow]) -> Vec<SpotRow> {
    let standing = |row: &SpotRow| {
        let key = row.spot.key();
        recent
            .iter()
            .position(|opened| opened.key == key)
            .map_or((0, usize::MAX), |at| (recent[at].count, at))
    };
    let mut fitted: Vec<(Fit, u64, usize, SpotRow)> = listed
        .into_iter()
        .filter_map(|row| {
            let fit = fit(query, &row)?;
            let (count, at) = standing(&row);
            Some((fit, count, at, row))
        })
        .collect();
    fitted.sort_by_key(|(fit, count, at, _)| {
        (std::cmp::Reverse(*fit), std::cmp::Reverse(*count), *at)
    });
    fitted.into_iter().map(|(.., row)| row).collect()
}

/// How well a row fits what was typed, the weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The typed fragments, in order, inside the row's caption.
    Caption,
    /// The typed fragments, in order, inside the title.
    Fragments,
    /// A word of the title starts with what was typed.
    Word,
    /// The title starts with what was typed.
    Prefix,
}

fn fit(query: &str, row: &SpotRow) -> Option<Fit> {
    let title = row.title.to_lowercase();
    let starts_a_word = title
        .split(|letter: char| !letter.is_alphanumeric())
        .any(|word| word.starts_with(query));
    [
        (title.starts_with(query), Fit::Prefix),
        (starts_a_word, Fit::Word),
        (in_order(&title, query), Fit::Fragments),
        (in_order(&row.meta.to_lowercase(), query), Fit::Caption),
    ]
    .into_iter()
    .find_map(|(fits, fit)| fits.then_some(fit))
}

fn in_order(text: &str, query: &str) -> bool {
    let mut rest = text.chars();
    query.split_whitespace().all(|fragment| {
        fragment
            .chars()
            .all(|wanted| rest.any(|seen| seen == wanted))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, meta: &str, spot: Spot) -> SpotRow {
        SpotRow {
            kind: COMMAND.to_owned(),
            title: title.to_owned(),
            meta: meta.to_owned(),
            spot,
            held: false,
            section: None,
        }
    }

    fn link(at: &str) -> Spot {
        Spot::Link(format!("duck://test/{at}"))
    }

    fn typed(query: &str) -> SpotlightState {
        SpotlightState {
            query: query.to_owned(),
            pick: 0,
        }
    }

    fn titles(rows: &[SpotRow]) -> Vec<&str> {
        rows.iter().map(|row| row.title.as_str()).collect()
    }

    fn opened(spot: &Spot, count: u64) -> RecentRow {
        RecentRow {
            key: spot.key(),
            count,
        }
    }

    #[test]
    fn a_typed_query_ranks_the_title_start_then_a_word_start_then_fragments_then_the_caption() {
        let listed = vec![
            row("Reset layout", "", link("a")),
            row("Help", "keys and the desk", link("b")),
            row("Lock", "set up the key", link("c")),
            row("Ducktape settings", "theme, networks", link("d")),
            row("Settings › Model accounts", "", link("e")),
        ];
        let found = typed(" Set ").found(listed, &[]);
        assert_eq!(
            titles(&found),
            [
                "Settings › Model accounts",
                "Ducktape settings",
                "Reset layout",
                "Lock"
            ]
        );
        assert!(found.iter().all(|row| row.section.is_none()));
    }

    #[test]
    fn spaced_fragments_find_a_title_in_order_and_nothing_out_of_order() {
        let listed = vec![
            row("Ducktape settings", "", link("a")),
            row("Help", "", link("b")),
            row("Settings for Ducktape", "", link("c")),
        ];
        let found = typed("dk set").found(listed, &[]);
        assert_eq!(titles(&found), ["Ducktape settings"]);
    }

    #[test]
    fn equal_fits_put_the_row_run_most_often_first_then_the_one_run_last() {
        let (chat, board, pages) = (link("chat"), link("board"), link("pages"));
        let listed = vec![
            row("Open pages", "", pages.clone()),
            row("Open board", "", board.clone()),
            row("Open chat", "", chat.clone()),
        ];
        let recent = [opened(&board, 1), opened(&chat, 3), opened(&pages, 1)];
        let found = typed("open").found(listed, &recent);
        assert_eq!(titles(&found), ["Open chat", "Open board", "Open pages"]);
    }

    #[test]
    fn an_empty_query_lists_the_recent_rows_first_then_all_the_rest_in_their_order() {
        let (chat, lock, gone) = (Spot::Open("chat"), Spot::Lock, link("closed-view"));
        let listed = vec![
            row("Chat", "", chat.clone()),
            row("Board", "", Spot::Open("board")),
            row("Lock", "", lock.clone()),
        ];
        let recent = [opened(&lock, 1), opened(&gone, 4), opened(&chat, 2)];
        let found = typed("").found(listed.clone(), &recent);
        assert_eq!(titles(&found), ["Lock", "Chat", "Board"]);
        let sections: Vec<_> = found.iter().map(|row| row.section).collect();
        assert_eq!(sections, [Some(RECENT), Some(RECENT), Some(ALL)]);
        let first_time = typed("").found(listed, &[]);
        assert_eq!(titles(&first_time), ["Chat", "Board", "Lock"]);
        assert!(first_time.iter().all(|row| row.section.is_none()));
    }

    #[test]
    fn a_rows_key_is_fixed_in_code_and_never_its_title() {
        assert_eq!(Spot::Open("chat").key(), "program/chat");
        assert_eq!(Spot::Another("chat").key(), "program/chat");
        assert_eq!(
            Spot::Network(ducktape_host::session::NetworkAction::Switch(
                "https://a".into()
            ))
            .key(),
            "network/https://a"
        );
        assert_eq!(
            Spot::Appearance(crate::backend::Appearance::Dark).key(),
            "appearance/dark"
        );
        assert_eq!(link("page/7").key(), "duck://test/page/7");
        assert_eq!(
            Spot::Network(ducktape_host::session::NetworkAction::Add).key(),
            "add-network"
        );
        assert_eq!(
            Spot::Network(ducktape_host::session::NetworkAction::Manage).key(),
            "manage-networks"
        );
    }
}
