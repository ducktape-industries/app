//! What a network's programs put in the app's own places: rows that open their pages in its menus, and
//! sections of its help, each as the program's view last said them on this device. The shells lay them
//! out beside the app's own and name no page of a program.
use super::faces::Face;
use super::*;
use wire::menus::Menu;

/// A row a view's manifest puts in a menu (`wire::menus::MenuRow`), its words as each reader reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub menu: Menu,
    pub card: bool,
    pub route: Option<String>,
    pub icon: String,
    pub name: Phrase,
    pub about: Option<Phrase>,
}

/// A section a view's manifest adds to the help (`wire::menus::HelpSection`), its words as each reader reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Help {
    pub title: Phrase,
    pub says: Vec<Phrase>,
}

/// A row of one program's view, in one of the app's menus.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramRow {
    pub program: &'static str,
    pub row: Row,
}

impl ProgramRow {
    /// What tells this row from every other under one menu.
    pub fn id(&self) -> String {
        let route = self.row.route.as_deref().unwrap_or_default();
        format!("{}/{route}", slug(self.program))
    }
}

/// A page of one program's view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub program: &'static str,
    pub route: &'static str,
}

/// The place where a computer comes in, in the view of the network's computers.
const ADDS_A_COMPUTER: &str = "add";

/// What the programs of one network put in the app's places.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub rows: Vec<ProgramRow>,
    /// Where somebody else is let in, where the accounts' view has such a place, else where the
    /// programs' view does, which kept a person's own pages before the accounts' view had them.
    pub invites: Option<Page>,
    /// Where a computer without the app comes in, where the computers' view has such a place.
    pub adds_a_computer: Option<Page>,
    /// What the view in the sidebar says of itself.
    pub sidebar_help: Vec<Help>,
    /// What every other view adds, in the order of its rows.
    pub help: Vec<Help>,
    /// Whether every program of the network was read, or failed to be, so that no row is on its way.
    pub all_read: bool,
}

impl Placed {
    pub fn opens_as_card(&self, program: &str, route: Option<&str>) -> bool {
        self.rows
            .iter()
            .any(|its| its.program == program && its.row.route.as_deref() == route && its.row.card)
    }

    /// A press on the network's name opens its page directly only where there is no choice to make.
    pub fn network_page(&self) -> Option<&ProgramRow> {
        if !self.all_read {
            return None;
        }
        let mut pages = self.rows.iter().filter(|row| row.row.menu == Menu::Network);
        let page = pages.next()?;
        pages.next().is_none().then_some(page)
    }

    pub fn menu(&self, menu: Menu) -> Vec<ProgramRow> {
        let in_it = |its: &&ProgramRow| its.row.menu == menu;
        self.rows.iter().filter(in_it).cloned().collect()
    }

    /// The rows under `menu`, none of them only once no program can still put one there.
    pub fn said(&self, menu: Menu) -> Option<Vec<ProgramRow>> {
        let rows = self.menu(menu);
        (self.all_read | !rows.is_empty()).then_some(rows)
    }
}

impl Network {
    /// What the programs of `rail`, and the one in `roster`'s `sidebar` role, put in the app's places:
    /// first those whose door is the app's Settings, then the rest as the rail orders them.
    pub fn placed(&self, roster: &Roster, rail: &[RailRow]) -> Placed {
        let said = |program: &str| match self.faces.of(program)? {
            Face::View { listing, .. } => Some(listing),
            Face::NoView => None,
        };
        let in_settings = |row: &&RailRow| row.door == Door::Settings;
        let (settings, others): (Vec<_>, Vec<_>) = rail.iter().partition(in_settings);
        let is_read =
            |row: &RailRow| self.faces.of(row.program).is_some() || self.failed(row.program);
        let mut placed = Placed {
            all_read: roster.was_read() && rail.iter().all(is_read),
            invites: [abi::role::IDENTITY, abi::role::PROGRAMS]
                .into_iter()
                .find_map(|role| page_in(roster, rail, role, identity::link::INVITES)),
            adds_a_computer: page_in(roster, rail, abi::role::HALO, ADDS_A_COMPUTER),
            ..Placed::default()
        };
        for row in settings.into_iter().chain(others) {
            let Some(listing) = said(row.program) else {
                continue;
            };
            let puts_a_row = listing.menus.iter().any(|its| its.menu == Menu::Account);
            let by_its_name = in_settings(&row) && !puts_a_row;
            let named = by_its_name.then(|| unnamed_in_settings(row));
            let rows = (listing.menus.iter().cloned()).chain(named.into_iter().flatten());
            placed.rows.extend(rows.map(|its| ProgramRow {
                program: row.program,
                row: its,
            }));
            placed.help.extend(listing.help.iter().cloned());
        }
        if placed.menu(Menu::Network).is_empty() {
            placed.rows.extend(older_network_page(roster, rail));
        }
        if placed.menu(Menu::Computer).is_empty() {
            placed.rows.extend(older_computer_page(roster, rail));
        }
        (placed.rows).retain(|its| its.row.route.as_deref().is_none_or(valid_route));
        let sidebar = roster.slotted().and_then(said);
        placed.sidebar_help = sidebar.map_or_else(Vec::new, |listing| listing.help.clone());
        placed
    }
}

/// The rows a view from before `menus` stands by under `menu`: its places, each by its own name.
fn by_its_places(menu: Menu, row: &RailRow) -> impl Iterator<Item = Row> {
    row.places.iter().map(move |place| {
        let route = Some(place.route.clone());
        in_its_words(menu, route, &place.icon, &place.name)
    })
}

fn view_in<'a>(roster: &Roster, rail: &'a [RailRow], role: &str) -> Option<&'a RailRow> {
    let roles = roster.roles()?;
    let program = roles.bound(role).ok()?;
    rail.iter()
        .find(|row| row.program == program && row.ships == Ships::View)
}

/// The page the view in `role` keeps at `route`, where it says it has one there.
fn page_in(roster: &Roster, rail: &[RailRow], role: &str, route: &'static str) -> Option<Page> {
    let view = view_in(roster, rail, role)?;
    let is_there = view.places.iter().any(|place| place.route == route);
    is_there.then_some(Page {
        program: view.program,
        route,
    })
}

fn of_the_view(row: &RailRow, its: Row) -> ProgramRow {
    ProgramRow {
        program: row.program,
        row: its,
    }
}

/// A view whose door is the app's Settings and that puts no row there stands by its own name, then by
/// the places inside it.
fn unnamed_in_settings(row: &RailRow) -> impl Iterator<Item = Row> {
    let front = in_its_words(Menu::Account, None, &row.icon, &row.label);
    std::iter::once(front).chain(by_its_places(Menu::Account, row))
}

/// The network's own page on a network whose views say no row for it: the places in the validators'
/// view, else that view or the one that keeps the network's logo, where nothing else opens it.
fn older_network_page(roster: &Roster, rail: &[RailRow]) -> Vec<ProgramRow> {
    let validators = view_in(roster, rail, abi::role::VALIDATORS);
    let places: Vec<_> = (validators.into_iter())
        .flat_map(|row| by_its_places(Menu::Network, row).map(|its| of_the_view(row, its)))
        .collect();
    if !places.is_empty() {
        return places;
    }
    let logo = view_in(roster, rail, "profile");
    let mut fronts = [validators, logo].into_iter().flatten();
    let opened_by_nothing = fronts.find(|row| row.door == Door::LinksOnly);
    let front = |row: &RailRow| {
        let its = in_its_words(Menu::Network, None, &row.icon, &row.label);
        of_the_view(row, its)
    };
    opened_by_nothing.map(front).into_iter().collect()
}

/// This computer's page on a network whose views say no row for it: the places in the view of the
/// network's computers.
fn older_computer_page(roster: &Roster, rail: &[RailRow]) -> Vec<ProgramRow> {
    let computers = view_in(roster, rail, abi::role::HALO).into_iter();
    computers
        .flat_map(|row| by_its_places(Menu::Computer, row).map(|its| of_the_view(row, its)))
        .collect()
}

fn in_its_words(menu: Menu, route: Option<String>, icon: &str, name: &Phrase) -> Row {
    Row {
        card: false,
        menu,
        route,
        icon: icon.to_owned(),
        name: name.clone(),
        about: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPENS_INVITES: &str = r#"[{"menu":"account","route":"invites","icon":"icons/user-plus.svg","name":"Invite someone…"}]"#;

    type Says<'a> = (&'static str, &'a [(&'a str, &'a str)]);

    fn placed(roles: &[(&str, &str)], views: &[Says<'_>]) -> Placed {
        let network = Network::new();
        for (program, lines) in views {
            seat_saying_for_test(&network, program, lines);
        }
        let programs: Vec<&str> = views.iter().map(|(program, _)| *program).collect();
        let roster = Roster::listing(&programs);
        roster.bind(Some(abi::Roles::from_iter(roles.iter().copied())));
        network.placed(&roster, &network.rail(&roster))
    }

    fn stand(placed: &Placed, menu: Menu) -> Vec<(String, Option<String>)> {
        let rows = placed.menu(menu).into_iter();
        rows.map(|its| (its.row.name.english().to_string(), its.row.route))
            .collect()
    }

    fn row(name: &str, route: Option<&str>) -> (String, Option<String>) {
        (name.to_owned(), route.map(str::to_owned))
    }

    #[test]
    fn the_target_says_whether_its_menu_route_opens_over_the_current_screen() {
        let menu = OPENS_INVITES.replace("\"route\"", "\"card\":true,\"route\"");
        let placed = placed(
            &[],
            &[
                ("new", &[("menus", &menu)]),
                ("old", &[("menus", OPENS_INVITES)]),
            ],
        );
        assert!(placed.opens_as_card("new", Some("invites")));
        assert!(!placed.opens_as_card("old", Some("invites")));
        assert!(!placed.opens_as_card("new", None));
    }

    #[test]
    fn a_place_of_the_app_leads_to_a_page_only_where_the_view_in_that_role_has_it() {
        const HAS_THEM: &[(&str, &str)] =
            &[("places", "invites icons/a.svg Invites,add icons/a.svg Add,")];
        const NAMES: &[(&str, &str)] = &[("name", "Computers")];
        let accounts = "menus-tests-accounts";
        let computers = "menus-tests-computers";
        let roles = [
            (abi::role::IDENTITY, accounts),
            (abi::role::HALO, computers),
        ];
        let its = placed(&roles, &[(accounts, HAS_THEM), (computers, HAS_THEM)]);
        let page = |program, route| Some(Page { program, route });
        assert_eq!(its.invites, page(accounts, "invites"));
        assert_eq!(its.adds_a_computer, page(computers, "add"));

        let its = placed(&roles, &[("menus-tests-older", NAMES)]);
        assert_eq!((its.invites, its.adds_a_computer), (None, None));
    }

    #[test]
    fn invites_are_in_the_accounts_view_or_on_an_older_network_in_the_programs() {
        const HAS_IT: &[(&str, &str)] = &[("places", "invites icons/a.svg Invites,")];
        const LACKS_IT: &[(&str, &str)] = &[("name", "Members")];
        let accounts = "menus-tests-members";
        let programs = "menus-tests-programs";
        let roles = [
            (abi::role::IDENTITY, accounts),
            (abi::role::PROGRAMS, programs),
        ];
        let kept_by = |in_accounts| {
            let its = placed(&roles, &[(accounts, in_accounts), (programs, HAS_IT)]);
            its.invites.map(|page| page.program)
        };
        assert_eq!(kept_by(HAS_IT), Some(accounts));
        assert_eq!(kept_by(LACKS_IT), Some(programs));
    }

    #[test]
    fn a_view_whose_door_is_settings_has_its_rows_before_every_others() {
        let early = r#"[{"menu":"account","icon":"icons/a.svg","name":"Early"},{"menu":"node","route":"here","icon":"icons/a.svg","name":"This node…"}]"#;
        let placed = placed(
            &[],
            &[
                ("menus-tests-early", &[("group", "A"), ("menus", early)]),
                (
                    "menus-tests-account",
                    &[("group", "Settings"), ("menus", OPENS_INVITES)],
                ),
            ],
        );
        let rows = [row("Invite someone…", Some("invites")), row("Early", None)];
        assert_eq!(stand(&placed, Menu::Account), rows);
        let here = [row("This node…", Some("here"))];
        assert_eq!(stand(&placed, Menu::Node), here);
        assert_eq!(stand(&placed, Menu::Network), []);
    }

    #[test]
    fn a_view_in_settings_that_puts_no_row_there_stands_by_its_name_and_its_places() {
        const OLDER: &str = "menus-tests-older-account";
        let says = [
            ("name", "Account"),
            (
                "places",
                "agents icons/bot.svg Agents,invites icons/a.svg Invites,",
            ),
        ];
        let rows = [
            row("Account", None),
            row("Agents", Some("agents")),
            row("Invites", Some("invites")),
        ];
        let of_the_role = placed(&[(abi::role::PROGRAMS, OLDER)], &[(OLDER, &says)]);
        assert_eq!(stand(&of_the_role, Menu::Account), rows);
        let on_the_rail = placed(&[], &[(OLDER, &says)]);
        assert_eq!(stand(&on_the_rail, Menu::Account), []);
    }

    #[test]
    fn a_networks_page_with_no_row_said_opens_the_validators_places_or_what_nothing_else_does() {
        const VOTES: &str = "menus-tests-votes";
        const LOGO: &str = "menus-tests-logo";
        let roles = [(abi::role::VALIDATORS, VOTES), ("profile", LOGO)];
        let doorless = |name: &'static str| [("name", name), ("doorless", "1")];
        let (settings, logo) = (doorless("Network settings"), doorless("Logo"));
        let of = |votes: &[(&str, &str)]| {
            let placed = placed(&roles, &[(VOTES, votes), (LOGO, &logo)]);
            stand(&placed, Menu::Network)
        };
        assert_eq!(of(&settings), [row("Network settings", None)]);
        let listed = [
            ("name", "Operations"),
            ("places", "settings icons/settings.svg Network settings,"),
        ];
        let its_place = row("Network settings", Some("settings"));
        assert_eq!(of(&listed), [its_place]);
        assert_eq!(of(&[("name", "Operations")]), [row("Logo", None)]);
        let says =
            r#"[{"menu":"network","route":"settings","icon":"icons/a.svg","name":"Settings"}]"#;
        let said = [("name", "Operations"), ("menus", says)];
        assert_eq!(of(&said), [row("Settings", Some("settings"))]);
        let one = placed(&roles, &[(VOTES, &said)]);
        let page = one.network_page().unwrap();
        assert_eq!(
            (page.program, page.row.route.as_deref()),
            (VOTES, Some("settings"))
        );
        let network = Network::new();
        let roster = Roster::listing(&[VOTES, LOGO]);
        seat_saying_for_test(&network, VOTES, &said);
        let reading = network.placed(&roster, &network.rail(&roster));
        assert_eq!(reading.menu(Menu::Network).len(), 1);
        assert!(
            reading.network_page().is_none(),
            "another page can still arrive"
        );
        let two = placed(&roles, &[(VOTES, &said), (LOGO, &said)]);
        assert!(two.network_page().is_none());
        assert!(Placed::default().network_page().is_none());
    }

    #[test]
    fn this_computers_rows_are_the_halo_views_places_where_none_is_said_and_never_the_validators() {
        const HALOS: &str = "menus-tests-halos";
        let of = |role: &str, lines: &[(&str, &str)]| {
            let placed = placed(&[(role, HALOS)], &[(HALOS, lines)]);
            assert!(
                placed.said(Menu::Computer).is_some(),
                "every program was read"
            );
            stand(&placed, Menu::Computer)
        };
        let listed = [
            ("name", "Nodes"),
            ("places", "mine icons/server.svg This computer,"),
        ];
        let its_place = row("This computer", Some("mine"));
        assert_eq!(of(abi::role::HALO, &listed), [its_place]);
        assert_eq!(of(abi::role::VALIDATORS, &listed), []);
        assert_eq!(of(abi::role::HALO, &[("name", "Nodes")]), []);
        let says =
            r#"[{"menu":"computer","route":"mine","icon":"icons/a.svg","name":"What runs here"}]"#;
        let said = [listed[1], ("menus", says)];
        let its_row = row("What runs here", Some("mine"));
        assert_eq!(of(abi::role::HALO, &said), [its_row]);
    }

    #[test]
    fn a_menu_is_said_to_be_empty_only_once_every_program_was_read() {
        const UNREAD: &str = "menus-tests-unread";
        const READ: &str = "menus-tests-read";
        let network = Network::new();
        let said = |roster: &Roster| {
            let placed = network.placed(roster, &network.rail(roster));
            let rows = placed.said(Menu::Computer);
            rows.map(|rows| rows.len())
        };
        assert_eq!(said(&Roster::default()), None, "no list was read");
        let roster = Roster::listing(&[READ, UNREAD]);
        assert_eq!(said(&roster), None);
        let says = r#"[{"menu":"computer","icon":"icons/a.svg","name":"What runs here"}]"#;
        seat_saying_for_test(&network, READ, &[("menus", says)]);
        assert_eq!(said(&roster), Some(1), "a row said waits for no other");
        seat_saying_for_test(&network, READ, &[]);
        assert_eq!(said(&roster), None);
        seat_saying_for_test(&network, UNREAD, &[]);
        assert_eq!(said(&roster), Some(0));
    }

    #[test]
    fn a_row_and_a_section_are_said_in_every_language_their_view_has() {
        let (invite, link) = ("Invite someone…", "A link for one person.");
        let (korean_invite, korean_link) = ("사람 초대…", "한 사람에게 줄 링크입니다.");
        let menus = format!(
            r#"[{{"menu":"account","route":"invites","icon":"icons/a.svg","name":"{invite}","about":"{link}"}}]"#
        );
        let help = format!(r#"[{{"title":"{invite}","says":["{link}"]}}]"#);
        let says = says_for_test(&[(invite, korean_invite), (link, korean_link)]);
        let lines = [
            ("menus", menus.as_str()),
            ("help", help.as_str()),
            ("says", says.as_str()),
        ];
        let placed = placed(&[], &[("menus-tests-said", &lines)]);
        let name = shown_for_test(invite, korean_invite);
        let about = shown_for_test(link, korean_link);
        assert_eq!(placed.rows[0].row.name, name);
        assert_eq!(placed.rows[0].row.about, Some(about.clone()));
        let section = Help {
            title: name,
            says: vec![about],
        };
        assert_eq!(placed.help, [section]);
    }

    #[test]
    fn a_row_leading_nowhere_is_left_out() {
        let out = r#"[{"menu":"account","route":"a/../b","icon":"icons/a.svg","name":"Out"}]"#;
        let placed = placed(&[], &[("menus-tests-out", &[("menus", out)])]);
        assert_eq!(placed.rows, []);
    }

    #[test]
    fn the_sidebars_view_tells_of_itself_apart_from_every_other() {
        const SIDEBAR: &str = "menus-tests-sidebar";
        let help = |title: &str| format!(r#"[{{"title":"{title}","says":["So."]}}]"#);
        let (sidebar, other) = (help("The sidebar"), help("Inviting someone"));
        let placed = placed(
            &[(slot::ROLE, SIDEBAR)],
            &[
                (SIDEBAR, &[("help", sidebar.as_str())]),
                ("menus-tests-beside", &[("help", other.as_str())]),
            ],
        );
        let titles = |told: &[Help]| -> Vec<String> {
            told.iter()
                .map(|told| told.title.english().to_string())
                .collect()
        };
        assert_eq!(titles(&placed.sidebar_help), ["The sidebar"]);
        assert_eq!(titles(&placed.help), ["Inviting someone"]);
    }
}
