//! ⌘K, one for the whole app: the typed text and the picked row, the rows of every network the app
//! keeps connected, and the ones the text finds, best fit first. The field owns what is typed and
//! writes it here; only the overlay layer reads it, so a keystroke draws Spotlight and nothing else.
use super::{Picked, RowNetwork, Slice, Spot, SpotRow};
use crate::backend::SpotlightRecent;
use crate::runtime::{RailRow, Ships};
use ducktape_host::session::NetworkAction;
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
const NOT_CONNECTED: &str = "not connected";
const RECENT_SHOWN: usize = 10;

/// A network Spotlight lists, in the order Settings › Networks lists them: its name, the node a
/// pick of it reaches, and what it offers once the app holds it connected.
pub(crate) struct SpotNetwork<'a> {
    pub(crate) label: String,
    pub(crate) host: String,
    pub(crate) node: String,
    pub(crate) reached: Option<Reached<'a>>,
}

/// A network the app holds: its chain, whether its node answers now, its rail, what its account
/// can do, and the programs its own windows hold.
pub(crate) struct Reached<'a> {
    pub(crate) chain: String,
    pub(crate) connected: bool,
    pub(crate) rail: &'a [RailRow],
    pub(crate) keyed: bool,
    pub(crate) without_an_account: bool,
    pub(crate) held: Vec<&'static str>,
}

pub(crate) fn listed(
    networks: &[SpotNetwork<'_>],
    headless: bool,
    framed: bool,
    on_top: Option<bool>,
) -> Vec<SpotRow> {
    let row = |kind: &str, title: String, meta: String, spot, network| SpotRow {
        kind: kind.to_owned(),
        title,
        meta,
        spot,
        held: false,
        section: None,
        network,
    };
    let reached: Vec<(RowNetwork, &Reached<'_>)> = networks
        .iter()
        .filter_map(|network| {
            let reached = network.reached.as_ref()?;
            let named = RowNetwork {
                chain: reached.chain.clone(),
                label: network.label.clone(),
                connected: reached.connected,
            };
            Some((named, reached))
        })
        .collect();
    let mut rows = Vec::new();
    for (named, reached) in &reached {
        let views = reached
            .rail
            .iter()
            .filter(|listed| listed.ships == Ships::View);
        rows.extend(views.map(|listed| SpotRow {
            kind: PROGRAM.to_owned(),
            title: listed.label.clone(),
            meta: listed.group.clone().unwrap_or_default(),
            spot: Spot::Open(listed.program),
            held: reached.held.contains(&listed.program),
            section: None,
            network: Some(named.clone()),
        }));
        let items = crate::runtime::slot::findable(&reached.chain);
        rows.extend(items.into_iter().map(|(program, item)| {
            let offered_by = (reached.rail.iter())
                .find(|listed| listed.program == program)
                .map_or_else(|| program.to_owned(), |listed| listed.label.clone());
            let spot = Spot::Link(item.link);
            row(
                &offered_by,
                item.title,
                String::new(),
                spot,
                Some(named.clone()),
            )
        }));
    }
    for network in networks {
        let meta = match network.reached {
            Some(_) => network.host.clone(),
            None => NOT_CONNECTED.to_owned(),
        };
        let spot = Spot::Network(NetworkAction::Switch(network.node.clone()));
        rows.push(row(NETWORK, network.label.clone(), meta, spot, None));
    }
    rows.push(row(
        COMMAND,
        "Help".into(),
        "keys and the desk".into(),
        Spot::Help,
        None,
    ));
    rows.push(row(
        COMMAND,
        "Ducktape settings".into(),
        "theme, networks".into(),
        Spot::Settings,
        None,
    ));
    if headless {
        rows.push(row(
            COMMAND,
            "Notifications".into(),
            "needs you, unread".into(),
            Spot::Notifications,
            None,
        ));
    }
    for (named, reached) in &reached {
        if headless {
            let spot = Spot::Account;
            rows.push(row(
                COMMAND,
                "Account".into(),
                String::new(),
                spot,
                Some(named.clone()),
            ));
        }
        let can_create_one = reached.keyed & reached.without_an_account;
        if can_create_one {
            let spot = Spot::CreateAccount;
            let title = "Create account".into();
            rows.push(row(
                COMMAND,
                title,
                String::new(),
                spot,
                Some(named.clone()),
            ));
        }
    }
    if reached.iter().any(|(_, reached)| reached.keyed) {
        rows.push(row(
            COMMAND,
            "Lock".into(),
            "this device's key".into(),
            Spot::Lock,
            None,
        ));
    }
    if framed {
        for (title, spot) in [
            ("Fill window", Spot::FillWindow),
            ("Move or size window", Spot::HoldWindow),
        ] {
            rows.push(row(COMMAND, title.into(), "this desk".into(), spot, None));
        }
    }
    if let Some(on) = on_top {
        let state = if on { "on" } else { "off" };
        rows.push(row(
            COMMAND,
            "Keep on top".into(),
            format!("this window, {state}"),
            Spot::KeepOnTop,
            None,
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
        let spot = Spot::Appearance(mode);
        rows.push(row(COMMAND, title.into(), String::new(), spot, None));
    }
    for action in ducktape_host::session::SWITCHER_TAIL {
        let title = match action {
            NetworkAction::Manage => "Manage networks…",
            _ => "Add a network…",
        };
        let spot = Spot::Network(action);
        rows.push(row(COMMAND, title.into(), String::new(), spot, None));
    }
    rows
}

impl SpotlightState {
    pub(crate) fn found(&self, listed: Vec<SpotRow>, recent: &SpotlightRecent) -> Vec<SpotRow> {
        found_for(&self.query, listed, recent)
    }

    pub(crate) fn picked(&self, rows: &[SpotRow]) -> Option<Picked> {
        rows.get(self.pick).map(SpotRow::picked)
    }
}

pub(crate) fn found_for(
    query: &str,
    listed: Vec<SpotRow>,
    recent: &SpotlightRecent,
) -> Vec<SpotRow> {
    let query = query.trim().to_lowercase();
    match query.is_empty() {
        true => recent_first(listed, recent),
        false => ranked(listed, &query, recent),
    }
}

fn recent_first(mut listed: Vec<SpotRow>, recent: &SpotlightRecent) -> Vec<SpotRow> {
    let mut rows = Vec::with_capacity(listed.len());
    for ran in &recent.rows {
        if rows.len() == RECENT_SHOWN {
            break;
        }
        let at = (listed.iter()).position(|row| ran.records(row.chain(), &row.spot.key()));
        if let Some(at) = at {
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

fn ranked(listed: Vec<SpotRow>, query: &str, recent: &SpotlightRecent) -> Vec<SpotRow> {
    let standing = |row: &SpotRow| {
        recent
            .standing(row.chain(), &row.spot.key())
            .map_or((0, usize::MAX), |(at, count)| (count, at))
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
    use crate::backend::RecentRow;
    use crate::runtime::Prep;

    fn row(title: &str, meta: &str, spot: Spot) -> SpotRow {
        SpotRow {
            kind: COMMAND.to_owned(),
            title: title.to_owned(),
            meta: meta.to_owned(),
            spot,
            held: false,
            section: None,
            network: None,
        }
    }

    fn on(network: &str, row: SpotRow) -> SpotRow {
        SpotRow {
            network: Some(RowNetwork {
                chain: format!("{network}-chain"),
                label: network.to_owned(),
                connected: true,
            }),
            ..row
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

    fn ran(rows: &[(Option<&str>, &Spot, u64)]) -> SpotlightRecent {
        let rows = rows.iter().map(|(chain, spot, count)| RecentRow {
            chain: chain.map(str::to_owned),
            key: spot.key(),
            count: *count,
        });
        SpotlightRecent {
            rows: rows.collect(),
        }
    }

    fn rail_row(program: &'static str, label: &str, ships: Ships) -> RailRow {
        RailRow {
            program,
            label: label.to_owned(),
            icon: String::new(),
            tint: Default::default(),
            group: None,
            description: String::new(),
            note: None,
            ships,
            prep: Prep::Settled,
        }
    }

    fn named(rows: &[SpotRow]) -> Vec<(&str, Option<&str>)> {
        (rows.iter())
            .map(|row| {
                let network = row.network.as_ref().map(|network| network.label.as_str());
                (row.title.as_str(), network)
            })
            .collect()
    }

    #[test]
    fn every_connected_network_lists_its_views_by_its_name_and_the_apps_commands_come_once() {
        let duckpond = [
            rail_row("chat", "Chat", Ships::View),
            rail_row("access", "access", Ships::Unknown),
            rail_row("blobs", "blobs", Ships::Nothing),
        ];
        let acme = [
            rail_row("chat", "Chat", Ships::View),
            rail_row("forge", "Forge", Ships::View),
        ];
        let network = |label: &str, reached| SpotNetwork {
            label: label.to_owned(),
            host: format!("{label}.example"),
            node: format!("https://{label}.example"),
            reached,
        };
        let reached = |chain: &str, rail, keyed, without_an_account| Reached {
            chain: chain.to_owned(),
            connected: true,
            rail,
            keyed,
            without_an_account,
            held: Vec::new(),
        };
        let networks = [
            network(
                "duckpond",
                Some(reached("duckpond-chain", &duckpond[..], true, false)),
            ),
            network("acme", Some(reached("acme-chain", &acme[..], true, true))),
            network("zeta", None),
        ];
        let rows = listed(&networks, false, false, None);
        let programs: Vec<_> = (rows.iter())
            .filter(|row| row.kind == PROGRAM)
            .cloned()
            .collect();
        assert_eq!(
            named(&programs),
            [
                ("Chat", Some("duckpond")),
                ("Chat", Some("acme")),
                ("Forge", Some("acme"))
            ],
            "a view still coming and a program with none stay out"
        );
        let networks_rows: Vec<_> = (rows.iter())
            .filter(|row| row.kind == NETWORK)
            .map(|row| (row.title.as_str(), row.meta.as_str(), row.network.is_none()))
            .collect();
        assert_eq!(
            networks_rows,
            [
                ("duckpond", "duckpond.example", true),
                ("acme", "acme.example", true),
                ("zeta", NOT_CONNECTED, true)
            ]
        );
        let commands: Vec<_> = (rows.iter())
            .filter(|row| row.kind == COMMAND)
            .cloned()
            .collect();
        let count = |title: &str| commands.iter().filter(|row| row.title == title).count();
        assert_eq!(
            (count("Help"), count("Lock"), count("Ducktape settings")),
            (1, 1, 1)
        );
        assert_eq!(
            (commands.iter())
                .filter(|row| row.network.is_some())
                .map(|row| (
                    row.title.as_str(),
                    row.network.as_ref().map(|it| it.label.as_str())
                ))
                .collect::<Vec<_>>(),
            [("Create account", Some("acme"))],
            "only acme's key holds no account on its network"
        );
        assert_eq!(count("Account"), 0, "the console's own menu holds it");
        assert_eq!(
            count("Fill window") + count("Keep on top"),
            0,
            "no window in front"
        );
    }

    #[test]
    fn with_no_network_connected_only_the_networks_and_the_apps_commands_are_listed() {
        let networks = [SpotNetwork {
            label: "duckpond".into(),
            host: "duckpond.example".into(),
            node: "https://duckpond.example".into(),
            reached: None,
        }];
        let rows = listed(&networks, true, false, None);
        assert!(rows.iter().all(|row| row.network.is_none()));
        assert!(
            rows.iter()
                .all(|row| row.title != "Lock" && row.title != "Account")
        );
        assert_eq!(
            rows[0].spot,
            Spot::Network(NetworkAction::Switch("https://duckpond.example".into()))
        );
        assert!(rows.iter().any(|row| row.spot == Spot::Notifications));
    }

    #[test]
    fn a_picked_row_names_its_network_and_a_row_of_the_whole_app_names_none() {
        let rows = [
            on("acme", row("Chat", "", Spot::Open("chat"))),
            row("Help", "", Spot::Help),
        ];
        let first = typed("").picked(&rows);
        assert_eq!(
            first,
            Some(Picked {
                chain: Some("acme-chain".into()),
                spot: Spot::Open("chat")
            })
        );
        let help = SpotlightState {
            query: String::new(),
            pick: 1,
        };
        assert_eq!(
            help.picked(&rows),
            Some(Picked {
                chain: None,
                spot: Spot::Help
            })
        );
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
        let found = typed(" Set ").found(listed, &SpotlightRecent::default());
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
        let found = typed("dk set").found(listed, &SpotlightRecent::default());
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
        let recent = ran(&[(None, &board, 1), (None, &chat, 3), (None, &pages, 1)]);
        let found = typed("open").found(listed, &recent);
        assert_eq!(titles(&found), ["Open chat", "Open board", "Open pages"]);
    }

    #[test]
    fn the_same_view_on_two_networks_keeps_its_own_standing_and_ties_keep_the_network_order() {
        let chat = Spot::Open("chat");
        let listed = vec![
            on("duckpond", row("Chat", "", chat.clone())),
            on("acme", row("Chat", "", chat.clone())),
        ];
        let unrun = typed("chat").found(listed.clone(), &SpotlightRecent::default());
        assert_eq!(
            named(&unrun),
            [("Chat", Some("duckpond")), ("Chat", Some("acme"))]
        );
        let recent = ran(&[(Some("acme-chain"), &chat, 2)]);
        let found = typed("chat").found(listed, &recent);
        assert_eq!(
            named(&found),
            [("Chat", Some("acme")), ("Chat", Some("duckpond"))]
        );
    }

    #[test]
    fn an_empty_query_lists_the_recent_rows_first_then_all_the_rest_in_their_order() {
        let (chat, lock, gone) = (Spot::Open("chat"), Spot::Lock, link("closed-view"));
        let listed = vec![
            on("duckpond", row("Chat", "", chat.clone())),
            on("acme", row("Chat", "", chat.clone())),
            on("duckpond", row("Board", "", Spot::Open("board"))),
            row("Lock", "", lock.clone()),
        ];
        let recent = ran(&[
            (Some("duckpond-chain"), &lock, 1),
            (Some("acme-chain"), &gone, 4),
            (Some("acme-chain"), &chat, 2),
        ]);
        let found = typed("").found(listed.clone(), &recent);
        assert_eq!(
            named(&found),
            [
                ("Lock", None),
                ("Chat", Some("acme")),
                ("Chat", Some("duckpond")),
                ("Board", Some("duckpond"))
            ],
            "Lock run on duckpond before is the one Lock of the app"
        );
        let sections: Vec<_> = found.iter().map(|row| row.section).collect();
        assert_eq!(sections, [Some(RECENT), Some(RECENT), Some(ALL), Some(ALL)]);
        let first_time = typed("").found(listed, &SpotlightRecent::default());
        assert_eq!(titles(&first_time), ["Chat", "Chat", "Board", "Lock"]);
        assert!(first_time.iter().all(|row| row.section.is_none()));
    }

    #[test]
    fn the_recent_section_shows_ten_rows() {
        let spots: Vec<Spot> = (0..12).map(|nth| link(&format!("page/{nth}"))).collect();
        let listed: Vec<SpotRow> = (spots.iter())
            .map(|spot| on("duckpond", row("Page", "", spot.clone())))
            .collect();
        let ran_rows: Vec<_> = (spots.iter())
            .map(|spot| (Some("duckpond-chain"), spot, 1))
            .collect();
        let found = typed("").found(listed, &ran(&ran_rows));
        let recent = found.iter().filter(|row| row.section == Some(RECENT));
        assert_eq!(recent.count(), RECENT_SHOWN);
    }

    #[test]
    fn a_rows_key_is_fixed_in_code_and_never_its_title() {
        assert_eq!(Spot::Open("chat").key(), "program/chat");
        assert_eq!(Spot::Another("chat").key(), "program/chat");
        assert_eq!(
            Spot::Network(NetworkAction::Switch("https://a".into())).key(),
            "network/https://a"
        );
        assert_eq!(
            Spot::Appearance(crate::backend::Appearance::Dark).key(),
            "appearance/dark"
        );
        assert_eq!(link("page/7").key(), "duck://test/page/7");
        assert_eq!(Spot::Network(NetworkAction::Add).key(), "add-network");
        assert_eq!(
            Spot::Network(NetworkAction::Manage).key(),
            "manage-networks"
        );
    }
}
