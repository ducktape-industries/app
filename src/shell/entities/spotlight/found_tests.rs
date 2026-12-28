//! What a typed text finds: the app's rows, and what each network's finder told.
use super::*;
use crate::runtime::{Door, Place, Prep, Ships};

const CHAIN: &str = "found-0a1b2c3d";

fn network(chain: &str) -> RowNetwork {
    RowNetwork {
        chain: chain.to_owned(),
        label: chain.to_uppercase(),
        connected: true,
    }
}

fn link(at: &str) -> String {
    format!("duck://a/{at}")
}

fn found(title: &str, program: &str, by_name: bool) -> SlotFoundRow {
    SlotFoundRow {
        title: title.to_owned(),
        meta: String::new(),
        link: link(title),
        program: program.to_owned(),
        by_name,
    }
}

fn says(title: &str) -> SlotFoundRow {
    found(title, "notes", false)
}

fn told(text: &str, rows: &[SlotFoundRow]) -> SlotFound {
    SlotFound {
        text: text.to_owned(),
        rows: rows.to_vec(),
        ..SlotFound::default()
    }
}

fn rail() -> [RailRow; 2] {
    [("notes", "Notes"), ("rooms", "Rooms")].map(|(program, label)| RailRow {
        program,
        label: Phrase::as_is(label),
        icon: String::new(),
        tint: Default::default(),
        group: None,
        description: Phrase::default(),
        places: Vec::new(),
        note: None,
        ships: Ships::View,
        prep: Prep::Settled,
        door: Door::Rail,
    })
}

fn row(title: &str, network: Option<RowNetwork>) -> SpotRow {
    SpotRow {
        kind: Phrase::as_is("Rooms"),
        title: Words::as_is(title.to_owned()),
        also: Words::default(),
        meta: Words::default(),
        spot: Spot::Link(link(title)),
        held: false,
        network,
    }
}

fn of(chain: &str, rows: Vec<SpotRow>, told: Option<SlotFound>) -> Theirs {
    let network = network(chain);
    let told = told.map(|found| Told::of(found, &rail(), &network));
    Theirs {
        network,
        rows,
        told,
    }
}

fn typed(text: &str) -> SpotlightState {
    let mut state = SpotlightState::default();
    state.typed(text.to_owned());
    state
}

fn shows(text: &str, a: Option<SlotFound>, b: Option<SlotFound>) -> Vec<Source> {
    let offered = OnOffer {
        networks: vec![of("a", Vec::new(), a), of("b", Vec::new(), b)],
        own: Vec::new(),
    };
    typed(text).found(offered, "").sources
}

fn in_sections(source: &Source) -> Vec<(Option<Words>, Vec<&str>)> {
    let sections = source.sections.iter().map(|section| {
        let titles = section.rows.iter().map(|row| row.title.as_str());
        (
            section.title.as_ref().map(Phrase::english),
            titles.collect(),
        )
    });
    sections.collect()
}

fn stands(source: &Source) -> (bool, bool, bool) {
    (source.searching, source.earlier, source.missed)
}

#[test]
fn what_a_program_of_the_network_found_stands_by_its_name_or_under_that_of_its_program() {
    let on_a = [
        found("Plans", "rooms", true),
        says("a plan of it"),
        found("the plan", "unlisted", false),
        says("no plan"),
    ];
    let on_b = [found("Planet", "rooms", true)];
    let sources = shows("plan", Some(told("plan", &on_a)), Some(told("plan", &on_b)));
    assert_eq!(
        in_sections(&sources[0]),
        [
            (None, vec!["Plans"]),
            (Some(Words::as_is("Notes")), vec!["a plan of it", "no plan"]),
            (Some(Words::as_is("Unlisted")), vec!["the plan"]),
        ]
    );
    assert_eq!(in_sections(&sources[1]), [(None, vec!["Planet"])]);
    assert_eq!(in_sections(&sources[2]), [(None, vec![])], "the app");
    let plans = &sources[0].sections[0].rows[0];
    assert_eq!(plans.spot, Spot::Link(link("Plans")));
    assert_eq!(plans.kind, Phrase::as_is("Rooms"));
    assert_eq!(plans.chain(), Some("a"));
}

#[test]
fn a_name_its_program_knows_better_stands_though_the_app_would_not_have_matched_it() {
    let task = [found("Ship the release", "rooms", true)];
    let sources = shows("2447", Some(told("2447", &task)), None);
    assert_eq!(in_sections(&sources[0])[0].1, ["Ship the release"]);
}

#[test]
fn an_agents_list_holds_once_what_was_found_by_name_and_nothing_that_only_says_it() {
    let on_a = |title| row(title, Some(network("a")));
    let by_name = |title| found(title, "rooms", true);
    let answer = [
        by_name("Plans"),
        by_name("Ship the release"),
        says("a plan of it"),
    ];
    let listed = vec![on_a("Plans"), on_a("Budget")];
    let offered = OnOffer {
        networks: vec![of("a", listed, Some(told("plan", &answer)))],
        own: vec![row("Help", None)],
    };
    let rows = best_first("plan", offered);
    let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Plans", "Ship the release"]);
}

#[test]
fn a_thing_found_stands_before_what_can_be_done_with_it() {
    let star = || SpotRow {
        spot: Spot::Act(ActSpot {
            chain: "a".into(),
            instance: 1,
            key: 1,
            name: "Star".into(),
            title: "Star · Reading list".into(),
            inputs: Vec::new(),
            values: Vec::new(),
        }),
        ..row("Star · Reading list", Some(network("a")))
    };
    let offered = || {
        let page = told("list", &[found("Reading list", "notes", true)]);
        OnOffer {
            networks: vec![of("a", vec![star()], Some(page))],
            own: Vec::new(),
        }
    };
    let stand = ["Reading list", "Star · Reading list"];
    let sources = typed("list").found(offered(), "a").sources;
    assert_eq!(in_sections(&sources[0]), [(None, stand.to_vec())]);
    let rows = best_first("list", offered());
    let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, stand);
}

#[test]
fn a_network_says_by_itself_that_it_still_looks_and_that_it_missed_some() {
    let quiet = (false, false, false);
    let how = |a: Option<SlotFound>| stands(&shows("plan", a, None)[0]);
    assert_eq!(how(None), (false, false, true), "nobody looked there");
    assert_eq!(how(Some(told("", &[]))), (true, false, false), "not heard");
    assert_eq!(how(Some(told("plan", &[]))), quiet);
    let missed = SlotFound {
        missed: true,
        ..told("plan", &[])
    };
    assert_eq!(how(Some(missed)), (false, false, true));
    let more_comes = |rows: &[SlotFoundRow]| SlotFound {
        searching: true,
        ..told("plan", rows)
    };
    assert_eq!(how(Some(more_comes(&[]))), (true, false, false));
    let some = || Some(more_comes(&[says("a plan")]));
    assert_eq!(how(some()), quiet, "what came first is no wait");
    let settled = |a: Option<SlotFound>| !shows("plan", a, None)[0].unsettled;
    assert!(settled(None), "nobody looks there");
    assert!(!settled(Some(told("pla", &[]))), "an earlier text's");
    assert!(!settled(some()), "one program is still out");
    assert!(settled(Some(told("plan", &[says("a plan")]))));
    let nothing_typed = shows("", Some(told("", &[])), None);
    assert_eq!(stands(&nothing_typed[0]), quiet);
}

#[test]
fn what_an_earlier_text_found_stands_by_its_words_and_by_a_name_that_still_fits() {
    let rows = [
        found("Launch", "rooms", true),
        found("Laundry", "rooms", true),
        says("we launder it"),
    ];
    let earlier = shows("launc", Some(told("laun", &rows)), Some(told("laun", &[])));
    assert_eq!(
        in_sections(&earlier[0]),
        [
            (None, vec!["Launch"]),
            (Some(Words::as_is("Notes")), vec!["we launder it"])
        ]
    );
    assert_eq!(stands(&earlier[0]), (false, true, false));
    assert_eq!(stands(&earlier[1]), (false, true, false), "nothing stands");
}

#[test]
fn a_thing_a_listed_row_already_opens_is_left_out() {
    let listed = vec![
        row("Plans", Some(network("a"))),
        row("Board", Some(network("a"))),
    ];
    let rows = [found("Plans", "rooms", true), says("Plans"), says("plan b")];
    let offered = OnOffer {
        networks: vec![of("a", listed, Some(told("plan", &rows)))],
        own: vec![row("Help", None)],
    };
    let shown = typed(" plan ").found(offered, "a");
    assert_eq!(shown.text, "plan");
    assert!(shown.sources[0].in_front);
    assert_eq!(
        in_sections(&shown.sources[0]),
        [
            (None, vec!["Plans"]),
            (Some(Words::as_is("Notes")), vec!["plan b"])
        ]
    );
    assert_eq!(in_sections(&shown.sources[1]), [(None, vec![])], "no fit");
}

#[test]
fn a_place_in_an_app_a_page_of_the_apps_own_and_recovery_words_are_listed_by_name() {
    let mut rail = rail();
    rail[0].places = vec![Place {
        route: "invites".into(),
        icon: String::new(),
        name: Phrase::as_is("Invites"),
    }];
    let reached = Reached {
        chain: CHAIN.into(),
        connected: true,
        rail: &rail,
        findable: Vec::new(),
        found: None,
        acts: Vec::new(),
        keyed: true,
        without_an_account: false,
        held: Vec::new(),
    };
    let networks = [SpotNetwork {
        label: "acme".into(),
        host: "acme.example".into(),
        node: "https://acme.example".into(),
        reached: Some(reached),
    }];
    let finds = |text: &str| {
        let offered = listed(&networks, Tongue::ENGLISH, false, None, None);
        let shown = typed(text).found(offered, CHAIN);
        let sections = shown.sources.into_iter().flat_map(|it| it.sections);
        let rows = sections.flat_map(|section| section.rows);
        rows.map(|row| row.spot).collect::<Vec<_>>()
    };
    let invites = ducklink::mint(CHAIN, "notes", &["invites"]).expect("a place's link");
    assert_eq!(finds("invit"), [Spot::Link(invites)]);
    for text in ["language", "dark mode"] {
        let page = Spot::Page(SettingsPage::Appearance);
        assert!(finds(text).contains(&page), "{text}: {:?}", finds(text));
    }
    assert_eq!(finds("recovery key"), [Spot::RecoveryWords]);
}
