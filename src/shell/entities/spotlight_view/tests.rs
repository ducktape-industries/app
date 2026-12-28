//! The view that lays Spotlight out, by what the person picked, what its network lists and what
//! came of its code.
use super::super::spotlight::{Section, Source};
use super::super::{ActSpot, Entities, Overlay, RowNetwork, SessionState, SpotlightMode};
use super::*;
use crate::backend::{RecentRow, SpotlightRecent};
use crate::shell::layers::WindowRoot;
use crate::shell::layers::tests::{native, open_now, show};
use crate::shell::panes_tests::{console, draw, settle};
use crate::shell::screens_tests::roving::press_by_key;
use crate::shell::screens_tests::told::{told, word};
use ducktape_host::locale::{Phrase, Words};
use ducktape_host::runtime::slot::errands::Notifier;
use gpui_kit::{TestAppContext, VisualTestContext};
use view_wire::methods::{Method as _, SlotAskable, SlotAskee, WatchSpotlightAsk};

const CHAIN: &str = "spotlight-choice";
const PROGRAM: &str = "acme-spotlight";
const LISTED: abi::BlobId = abi::BlobId::Sha256([0; 32]);
const BEFORE: abi::BlobId = abi::BlobId::Sha256([1; 32]);

fn theirs() -> SpotlightFrom {
    SpotlightFrom {
        chain: CHAIN.into(),
        network: "acme".into(),
        program: PROGRAM.into(),
    }
}

/// Code that opens nothing, whose manifest asks for `capabilities`, a comma after each.
fn asking(capabilities: &str) -> Blob {
    let section = view_wire::manifest::MANIFEST_SECTION;
    let wire = view_wire::WIRE_LEVEL;
    let says = format!("ducktape.view.manifest\nCompact\n\n{capabilities}\n320\n{wire}\n\n\n");
    let long = |bytes: usize| u8::try_from(bytes).expect("a short section");
    let mut code = b"\0asm\x01\0\0\0\0".to_vec();
    code.push(long(1 + section.len() + says.len()));
    code.push(long(section.len()));
    code.extend_from_slice(section.as_bytes());
    code.extend_from_slice(says.as_bytes());
    code.into()
}

fn broken() -> Blob {
    asking("spotlight,")
}

/// A view that lays out what was found and follows no asking: the app's own, which here asks for a
/// name no app knows in its place.
fn lays_no_ask_out() -> Blob {
    let mut code = spotlight_view::carried().to_vec();
    let asking = WatchSpotlightAsk::KIND.as_bytes();
    let named: Vec<usize> = (code.windows(asking.len()).enumerate())
        .filter(|(_, bytes)| *bytes == asking)
        .map(|(at, _)| at)
        .collect();
    assert!(!named.is_empty(), "the app's own lays asking out");
    for at in named {
        code[at + asking.len() - 1] = b'_';
    }
    code.into()
}

struct Desk {
    app: Entities,
    root: Entity<WindowRoot>,
    view: Entity<SpotlightView>,
    native: VisualTestContext,
}

impl Desk {
    fn new(cx: &mut TestAppContext) -> Self {
        let (app, _, root, native) = console(cx);
        let view = (app.windows).read_with(&native, |windows, _| windows.spotlight_view().clone());
        Self {
            app,
            root,
            view,
            native,
        }
    }

    /// A desk whose person picked acme's, with `kept` of it on this device.
    fn with_theirs_picked(kept: Option<Version>, cx: &mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        let mut desk = Self::new(cx);
        let prefs = desk.app.prefs.clone();
        prefs.update(&mut desk.native, |prefs, cx| {
            prefs.set_spotlight(Some(theirs()), cx)
        });
        desk.view.clone().update(&mut desk.native, |view, cx| {
            view.start(cx);
            view.kept_here(kept, cx);
        });
        settle(&mut desk.native);
        desk
    }

    /// The network this desk is on is acme, which lists its Spotlight, one that asks for `more`.
    fn acme_lists_it(&mut self, more: &[Capability]) {
        let state = SessionState {
            connected: true,
            chain: CHAIN.into(),
            network: "acme".into(),
            ..SessionState::default()
        };
        let (app, native) = (&self.app, &mut self.native);
        (app.session).update(native, |session, cx| session.seed(state, cx));
        crate::runtime::seat_spotlight_for_test(&app.net.network, PROGRAM, "Compact", more);
        let roster = crate::runtime::Roster::listing(&[PROGRAM]);
        (app.rail).update(native, |rail, cx| rail.read_off(roster, cx));
        native.run_until_parked();
    }

    fn its_code_came(&mut self, code: Blob) {
        self.version_came(LISTED, code);
    }

    fn version_came(&mut self, code: abi::BlobId, bytes: Blob) {
        self.view.update(&mut self.native, |view, cx| {
            view.came(code, Ok(Some((bytes, "node"))), cx)
        });
        settle(&mut self.native);
    }

    fn runs(&self) -> Option<SpotlightFrom> {
        self.view.read_with(&self.native, |view, _| {
            view.running.as_ref().expect("a view").from.clone()
        })
    }

    /// Each choice Settings lists: its name, whether it is picked and whether it runs here, and
    /// why not.
    fn choices(&mut self) -> Vec<(String, bool, bool, Option<Hindered>)> {
        let view = self.view.clone();
        let read = move |reads: &Reads| reads.read(&view).choices(reads);
        let choices = self
            .native
            .update(|_, cx| cx.new(|cx| Derived::new(read, cx)));
        choices.read_with(&self.native, |choices, _| {
            let choices = choices.get().iter();
            choices
                .map(|one| (one.name.english(), one))
                .map(|(name, one)| (name.to_string(), one.picked, one.runs, one.hindered))
                .collect()
        })
    }

    fn open(&mut self) {
        show(&self.root, Some(Overlay::Spotlight), &mut self.native);
        settle(&mut self.native);
    }

    /// The network this desk is on, `on`, takes questions for two agents, and the person who has
    /// Spotlight open picks one to ask.
    fn picks_an_agent(&mut self, on: &str) -> Notifier {
        let state = SessionState {
            connected: true,
            chain: on.into(),
            network: on.into(),
            ..SessionState::default()
        };
        (self.app.session).update(&mut self.native, |session, cx| session.seed(state, cx));
        let agent = |account, name: &str| SlotAskee {
            account,
            name: name.into(),
        };
        let agents = SlotAskable::These(vec![agent(21, "tech"), agent(17, "chief")]);
        let notifier = Notifier::listening(on, agents);
        self.native.run_until_parked();
        self.open();
        self.turns_to(SpotlightMode::Ask);
        let spotlight = self.spotlight();
        spotlight.update(&mut self.native, |spotlight, cx| spotlight.choose(true, cx));
        settle(&mut self.native);
        notifier
    }

    fn turns_to(&mut self, mode: SpotlightMode) {
        let spotlight = self.spotlight();
        spotlight.update(&mut self.native, |spotlight, cx| {
            spotlight.set_mode(mode, cx)
        });
        settle(&mut self.native);
    }

    fn spotlight(&self) -> Entity<super::super::Spotlight> {
        (self.app.windows).read_with(&self.native, |windows, _| windows.spotlight().clone())
    }

    fn lists_both_agents(&self) -> bool {
        let choosing = ListFor::Ask { choosing: true };
        self.laid()
            .is_some_and(|laid| (laid.of == choosing) & (laid.order.len() == 2))
    }

    /// Whose view lays out what the window lists: none for the app's own.
    fn in_front(&self) -> Option<SpotlightFrom> {
        self.view.read_with(&self.native, |view, _| {
            view.in_front().expect("a view").from.clone()
        })
    }

    fn laid(&self) -> Option<Rc<Laid>> {
        self.view
            .read_with(&self.native, |view, _| view.laid().cloned())
    }
}

fn row(chain: &str) -> SpotRow {
    SpotRow {
        kind: Phrase::as_is("Program"),
        title: Words::as_is("Chat"),
        also: Words::default(),
        meta: Words::default(),
        spot: Spot::Open("chat"),
        held: false,
        network: Some(RowNetwork {
            chain: chain.into(),
            label: chain.to_uppercase(),
            connected: true,
        }),
    }
}

fn found(rows: Vec<SpotRow>) -> ForTheView {
    let section = Section { title: None, rows };
    let source = Source {
        in_front: false,
        searching: false,
        earlier: false,
        unsettled: false,
        missed: false,
        sections: vec![section],
    };
    ForTheView::Found(Rc::new(Found {
        text: "chat".into(),
        sources: vec![source],
    }))
}

fn numbered(rows: Vec<SpotRow>, desk: &Desk) -> Vec<SpotlightRow> {
    let found = found(rows);
    desk.view.read_with(&desk.native, |view, cx| {
        match view.numbered(&found, cx).lists {
            SpotlightLists::Found(found) => found.sources[0].sections[0].rows.clone(),
            SpotlightLists::Ask(_) => panic!("rows were found"),
        }
    })
}

#[gpui_kit::test]
fn a_row_keeps_its_number_whatever_is_found_around_it(cx: &mut TestAppContext) {
    let desk = Desk::new(cx);
    let numbers = |rows| -> Vec<u64> {
        let rows = numbered(rows, &desk);
        rows.iter().map(|row| row.row).collect()
    };
    let alone = numbers(vec![row("a")]);
    let among = numbers(vec![row("b"), row("a")]);
    assert_eq!(among[1], alone[0], "found again, it is the same row");
    assert_ne!(
        among[0], among[1],
        "the same app on another network is another"
    );
    let twice = numbers(vec![row("a"), row("a")]);
    assert_ne!(twice[0], twice[1], "a row found twice stands twice");
}

#[gpui_kit::test]
fn enter_changes_nothing_while_the_thing_itself_may_still_be_found(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.open();
    let star = || SpotRow {
        spot: Spot::Act(ActSpot {
            chain: "a".into(),
            instance: 1,
            key: 1,
            name: "Star".into(),
            title: "Star · Chat".into(),
            inputs: Vec::new(),
            values: Vec::new(),
        }),
        title: Words::as_is("Star · Chat"),
        ..row("a")
    };
    let mut enter_runs = |rows: Vec<SpotRow>, unsettled: bool, goes_to_it: bool| {
        let ForTheView::Found(found) = found(rows) else {
            panic!("rows were found")
        };
        let mut found = (*found).clone();
        found.sources[0].unsettled = unsettled;
        let found = ForTheView::Found(Rc::new(found));
        (desk.view).update(&mut desk.native, |view, cx| view.feed(&found, cx));
        settle(&mut desk.native);
        let laid = desk.laid().expect("a list");
        let first = laid.order[0];
        laid.has_the_row_enter_runs(goes_to_it.then_some(first))
    };
    assert!(
        !enter_runs(vec![star()], true, false),
        "nothing answered yet"
    );
    assert!(
        enter_runs(vec![star()], true, true),
        "the person went to it"
    );
    assert!(enter_runs(vec![row("a"), star()], true, false), "it opens");
    assert!(enter_runs(vec![star()], false, false), "it is all there is");
}

#[gpui_kit::test]
fn a_row_says_how_often_and_how_lately_it_ran_on_its_own_network(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    let ran = RecentRow {
        chain: Some("a".into()),
        key: Spot::Open("chat").key(),
        count: 3,
    };
    let recent = SpotlightRecent { rows: vec![ran] };
    desk.app.prefs.update(&mut desk.native, |prefs, cx| {
        prefs.edit(|prefs| prefs.spotlight_recent = recent, cx)
    });
    let rows = numbered(vec![row("a"), row("b")], &desk);
    let used: Vec<_> = rows.iter().map(|row| (row.used, row.last_used)).collect();
    assert_eq!(used, [(3, Some(0)), (0, None)]);
}

#[gpui_kit::test]
fn a_row_says_its_network_only_beside_a_row_of_another(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.open();
    let mut said = |rows: Vec<SpotRow>| -> Vec<String> {
        let found = found(rows);
        (desk.view).update(&mut desk.native, |view, cx| view.feed(&found, cx));
        settle(&mut desk.native);
        let nodes = told(&mut desk.native);
        let rows = (nodes.iter()).filter(|node| word(node, "role") == "ListBoxOption");
        rows.map(|row| word(row, "description").to_owned())
            .collect()
    };
    assert_eq!(said(vec![row("a"), row("a")]), ["Program", "Program"]);
    let both = said(vec![row("a"), row("b")]);
    assert_eq!(both, ["Program, A", "Program, B"]);
    assert_eq!(said(vec![row("b")]), ["Program"]);
}

#[gpui_kit::test]
fn the_apps_own_runs_where_nothing_is_picked_and_the_picker_lists_only_what_may_be_one(
    cx: &mut TestAppContext,
) {
    let mut desk = Desk::new(cx);
    desk.open();
    assert!(desk.laid().is_some(), "the app's own laid the list out");
    desk.acme_lists_it(&[Capability::Op]);
    let own = (String::new(), true, true, None);
    let only = std::slice::from_ref(&own);
    assert_eq!(desk.choices(), only, "acme's asks to write");
    desk.acme_lists_it(&[]);
    assert_eq!(
        desk.choices(),
        [own, ("Compact".into(), false, false, None)]
    );
}

#[gpui_kit::test]
fn the_version_kept_here_goes_on_though_its_network_was_left(cx: &mut TestAppContext) {
    let kept = Version {
        code: BEFORE,
        bytes: spotlight_view::carried(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    let picked = ("Spotlight".into(), true, true, Some(Hindered::Elsewhere));
    assert_eq!(
        desk.choices(),
        [(String::new(), false, false, None), picked]
    );
    desk.open();
    assert!(desk.laid().is_some());
}

#[gpui_kit::test]
fn the_default_stands_in_until_the_picked_one_comes_and_then_gives_way(cx: &mut TestAppContext) {
    let mut desk = Desk::with_theirs_picked(None, cx);
    let own = |runs| (String::new(), false, runs, None);
    let picked = |name: &str, runs, why| (name.to_owned(), true, runs, why);
    assert_eq!(
        desk.choices(),
        [
            own(true),
            picked("Spotlight", false, Some(Hindered::Elsewhere))
        ]
    );
    desk.acme_lists_it(&[]);
    assert_eq!(
        desk.choices(),
        [own(true), picked("Compact", false, Some(Hindered::Coming))]
    );
    desk.open();
    assert!(desk.laid().is_some(), "the default lays out meanwhile");
    desk.its_code_came(spotlight_view::carried());
    assert_eq!(desk.choices(), [own(false), picked("Compact", true, None)]);
    assert!(desk.laid().is_some(), "acme's laid the open list out");
}

#[gpui_kit::test]
fn a_version_that_asks_for_more_is_not_taken_and_the_one_before_it_goes_on(
    cx: &mut TestAppContext,
) {
    let kept = Version {
        code: BEFORE,
        bytes: spotlight_view::carried(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    desk.acme_lists_it(&[Capability::Op]);
    let why = Some(Hindered::AsksFor(Capability::Op));
    assert_eq!(desk.choices()[1], ("Compact".into(), true, true, why));
    desk.view.read_with(&desk.native, |view, _| {
        assert_eq!(view.took, Some(BEFORE));
        assert!(view.reading.is_none(), "its code is not asked for");
    });
}

#[gpui_kit::test]
fn code_that_asks_for_more_than_its_network_still_says_never_runs(cx: &mut TestAppContext) {
    let mut desk = Desk::with_theirs_picked(None, cx);
    desk.acme_lists_it(&[]);
    for code in [asking("spotlight,op,"), asking("op,")] {
        desk.its_code_came(code);
        let own = desk.choices().remove(0);
        assert_eq!(own, (String::new(), false, true, None));
    }
    desk.open();
    assert!(desk.laid().is_some(), "the default lays out");
}

#[gpui_kit::test]
fn a_version_that_does_not_open_leaves_the_one_before_it_running_and_kept(cx: &mut TestAppContext) {
    let kept = Version {
        code: BEFORE,
        bytes: spotlight_view::carried(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    desk.open();
    desk.acme_lists_it(&[]);
    desk.its_code_came(broken());
    let why = Some(Hindered::DidNotOpen);
    assert_eq!(desk.choices()[1], ("Compact".into(), true, true, why));
    let kept = desk.view.read_with(&desk.native, |view, _| view.kept);
    assert_eq!(kept, Some(BEFORE), "a start later begins from what opens");
}

#[gpui_kit::test]
fn a_network_that_goes_back_to_the_version_before_is_followed(cx: &mut TestAppContext) {
    let kept = Version {
        code: BEFORE,
        bytes: spotlight_view::carried(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    desk.open();
    desk.acme_lists_it(&[]);
    desk.its_code_came(broken());
    assert_eq!(desk.choices()[1].3, Some(Hindered::DidNotOpen));
    desk.version_came(BEFORE, spotlight_view::carried());
    assert_eq!(
        desk.choices()[1],
        ("Compact".into(), true, true, None),
        "what it lists is what runs"
    );
}

#[gpui_kit::test]
fn a_view_the_person_left_for_another_networks_runs_no_longer(cx: &mut TestAppContext) {
    let kept = Version {
        code: BEFORE,
        bytes: spotlight_view::carried(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    desk.open();
    assert_eq!(desk.runs(), Some(theirs()));
    let another = SpotlightFrom {
        chain: "spotlight-another".into(),
        ..theirs()
    };
    let prefs = desk.app.prefs.clone();
    prefs.update(&mut desk.native, |prefs, cx| {
        prefs.set_spotlight(Some(another.clone()), cx)
    });
    desk.native.run_until_parked();
    assert_eq!(desk.runs(), None, "the default stands in at once");
    desk.view
        .clone()
        .update(&mut desk.native, |view, cx| view.kept_here(None, cx));
    settle(&mut desk.native);
    assert_eq!(desk.runs(), None);
    assert!(desk.laid().is_some(), "the default lays the open list out");
}

#[gpui_kit::test]
fn a_networks_view_that_stopped_says_whose_it_was_and_the_default_goes_on_with_what_was_typed(
    cx: &mut TestAppContext,
) {
    let kept = Version {
        code: BEFORE,
        bytes: broken(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    desk.open();
    desk.native.simulate_input("help");
    settle(&mut desk.native);
    assert!(desk.laid().is_none());
    let said = desk.native.update(draw).to_string();
    assert!(said.contains("acme\u{2019}s Spotlight stopped"), "{said}");
    desk.native.update(|window, cx| {
        let on = native(None, "spotlight/goes-on", window, cx);
        ducktape_host::ax::natives::press(&on, "click", window, cx)
            .unwrap_or_else(|(_, why)| panic!("{why}"));
    });
    settle(&mut desk.native);
    let picked = (desk.app.prefs).read_with(&desk.native, |prefs, _| prefs.get().spotlight.clone());
    assert_eq!(picked, None);
    let open = open_now(&desk.root, &mut desk.native);
    assert_eq!(open, Some(Overlay::Spotlight));
    let laid = desk.laid().expect("the default's list");
    assert_eq!(laid.of, ListFor::Text("help".into()));
    let first = laid.row(laid.order[0]).map(|row| row.spot.clone());
    assert_eq!(first, Some(Spot::Help));
}

#[gpui_kit::test]
fn the_apps_own_lays_out_what_was_found_and_whom_to_ask_in_one_seat(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    let _listens = desk.picks_an_agent("spotlight-own-asks");
    assert!(desk.lists_both_agents());
    let beside = |view: &SpotlightView, _: &App| view.for_ask.is_some();
    assert!(!desk.view.read_with(&desk.native, beside));
    desk.turns_to(SpotlightMode::Search);
    let laid = desk.laid().expect("what was found");
    assert_eq!(laid.of, ListFor::Text(String::new()));
}

#[gpui_kit::test]
fn a_picked_view_that_lays_no_asking_out_goes_on_laying_out_what_was_found(
    cx: &mut TestAppContext,
) {
    let kept = Version {
        code: BEFORE,
        bytes: lays_no_ask_out(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    let _listens = desk.picks_an_agent("spotlight-without-asks");
    assert!(desk.lists_both_agents());
    assert_eq!(desk.in_front(), None, "the app's own lists them");
    desk.turns_to(SpotlightMode::Search);
    assert_eq!(desk.in_front(), Some(theirs()));
    let laid = desk.laid().expect("what was found");
    assert_eq!(laid.of, ListFor::Text(String::new()));

    desk.turns_to(SpotlightMode::Ask);
    assert_eq!(desk.in_front(), None);
    let newer = Version {
        code: LISTED,
        bytes: spotlight_view::carried(),
    };
    (desk.view.clone()).update(&mut desk.native, |view, cx| view.run(newer, cx));
    settle(&mut desk.native);
    assert_eq!(desk.in_front(), Some(theirs()), "its new version asks too");
    assert!(desk.laid().is_some());
}

#[gpui_kit::test]
fn a_person_whose_picked_view_stopped_can_still_ask(cx: &mut TestAppContext) {
    let kept = Version {
        code: BEFORE,
        bytes: broken(),
    };
    let mut desk = Desk::with_theirs_picked(Some(kept), cx);
    let _listens = desk.picks_an_agent("spotlight-stopped-asks");
    assert!(desk.lists_both_agents());
    desk.turns_to(SpotlightMode::Search);
    let stopped = desk.view.read_with(&desk.native, |view, cx| {
        view.stopped(cx).map(|whose| whose.cloned())
    });
    assert_eq!(stopped, Some(Some(theirs())), "Search says whose stopped");
    let mode = |desk: &Desk| {
        let spotlight = desk.spotlight();
        spotlight.read_with(&desk.native, |spotlight, _| spotlight.get().mode)
    };

    press_by_key(&mut desk.native, "shell:spotlight/ask-mode");
    settle(&mut desk.native);
    assert_eq!(mode(&desk), SpotlightMode::Ask);
    desk.native.simulate_keystrokes("tab");
    settle(&mut desk.native);
    assert_eq!(mode(&desk), SpotlightMode::Search, "the view of Ask runs");

    press_by_key(&mut desk.native, "shell:spotlight/goes-on");
    settle(&mut desk.native);
    let picked = (desk.app.prefs).read_with(&desk.native, |prefs, _| prefs.get().spotlight.clone());
    assert_eq!(picked, None);
    desk.native.simulate_keystrokes("tab");
    settle(&mut desk.native);
    assert_eq!(mode(&desk), SpotlightMode::Ask, "the default's runs again");
}
