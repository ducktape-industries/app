//! What Enter runs in Search, whom the arrows and Enter pick in Ask, and what a row shows, over the
//! app's own view.
use super::{Enter, META_SHOWS, OverlayLayer, ROW, enters, shows};
use crate::shell::entities::{
    ActSpot, Entities, ListFor, Overlay, SessionState, Spot, SpotRow, SpotlightMode,
};
use crate::shell::layers::WindowRoot;
use crate::shell::layers::tests::{CONSOLES_VIEW, is_in_sight, open_now, show};
use crate::shell::panes_tests::{console, pressed_aside, programs, settle};
use crate::shell::screens_tests::told::{told, word};
use ducktape_host::runtime::slot;
use ducktape_host::runtime::slot::errands::Notifier;
use gpui_kit::{Bounds, Entity, TestAppContext, VisualTestContext, accesskit, point, px, size};
use std::sync::atomic::{AtomicU32, Ordering};
use view_wire::methods::{SlotAskable, SlotAskee, SlotFound, SlotFoundRow};

fn searching(cx: &mut TestAppContext) -> (Entities, Entity<WindowRoot>, VisualTestContext) {
    let (app, _, root, mut native) = console(cx);
    show(&root, Some(Overlay::Spotlight), &mut native);
    settle(&mut native);
    (app, root, native)
}

fn layer(root: &Entity<WindowRoot>, native: &VisualTestContext) -> Entity<OverlayLayer> {
    root.read_with(native, |root, _| {
        root.overlay_layer.clone().expect("its dialogs")
    })
}

fn ran_last(app: &Entities, native: &VisualTestContext) -> Option<String> {
    app.prefs.read_with(native, |prefs, _| {
        let ran = prefs.get().spotlight_recent.rows.first();
        ran.map(|row| row.key.clone())
    })
}

#[gpui_kit::test]
fn enter_runs_the_first_row_of_what_was_typed_and_never_one_of_the_list_before_it(
    cx: &mut TestAppContext,
) {
    let (app, root, mut native) = searching(cx);
    let layer = layer(&root, &native);
    let before = native.update(|_, cx| layer.read(cx).rows(cx));
    assert_ne!(before[0].spot, Spot::Settings);
    layer.update(&mut native, |layer, cx| {
        let typed = "ducktape settings".to_owned();
        (layer.spotlight).update(cx, |spotlight, cx| spotlight.set_query(typed, cx));
        layer.enter(false, cx);
        assert!(!layer.lists_what_enter_waits_for(cx), "not laid out yet");
    });
    settle(&mut native);
    assert_eq!(ran_last(&app, &native), Some(Spot::Settings.key()));
}

/// Search open on a network that answers only when the test says so.
struct Typing {
    on: String,
    app: Entities,
    root: Entity<WindowRoot>,
    layer: Entity<OverlayLayer>,
    native: VisualTestContext,
}

impl Typing {
    fn open(cx: &mut TestAppContext) -> Self {
        static OPENED: AtomicU32 = AtomicU32::new(0);
        let on = format!("spotlight-typed-{}", OPENED.fetch_add(1, Ordering::Relaxed));
        slot::find_for_test(&on, SlotFound::default());
        Self::on(on, cx)
    }

    fn on(on: String, cx: &mut TestAppContext) -> Self {
        let (app, _, root, mut native) = console(cx);
        let on_a_network = SessionState {
            connected: true,
            chain: on.clone(),
            ..SessionState::default()
        };
        (app.session).update(&mut native, |session, cx| session.seed(on_a_network, cx));
        show(&root, Some(Overlay::Spotlight), &mut native);
        settle(&mut native);
        let layer = layer(&root, &native);
        Self {
            on,
            app,
            root,
            layer,
            native,
        }
    }

    fn link(&self, said: &str) -> String {
        format!("duck://{}/@acme/chat/general/{said}", self.on)
    }

    fn types(&mut self, text: &str) {
        let spotlight = (self.layer).read_with(&self.native, |layer, _| layer.spotlight.clone());
        let typed = text.to_owned();
        spotlight.update(&mut self.native, |spotlight, cx| {
            spotlight.set_query(typed.clone(), cx)
        });
        settle(&mut self.native);
    }

    /// A letter comes into the syllable at the caret, which now reads so.
    fn composes(&mut self, syllable: &str) {
        let composed = (self.native)
            .with_input_handler(|field| field.replace_and_mark_text_in_range(None, syllable, None));
        composed.expect("the field has the keys");
        settle(&mut self.native);
    }

    fn syllable_is_done(&mut self) {
        let done = (self.native).with_input_handler(|field| field.unmark_text());
        done.expect("the field has the keys");
        settle(&mut self.native);
    }

    fn answers(&mut self, text: &str, found: &[&str]) {
        let message = |said: &&str| SlotFoundRow {
            title: said.to_string(),
            link: self.link(said),
            program: "acme/chat".into(),
            ..SlotFoundRow::default()
        };
        self.finds(text, found.iter().map(message).collect());
    }

    fn finds(&mut self, text: &str, rows: Vec<SlotFoundRow>) {
        let found = SlotFound {
            text: text.to_owned(),
            rows,
            ..SlotFound::default()
        };
        slot::find_for_test(&self.on, found);
        settle(&mut self.native);
    }

    fn presses(&mut self, keys: &str) {
        self.native.simulate_keystrokes(keys);
        settle(&mut self.native);
    }

    fn ran(&self) -> Option<String> {
        ran_last(&self.app, &self.native)
    }

    fn says(&mut self, line: &str) -> bool {
        (told(&mut self.native).iter()).any(|node| node.to_string().contains(line))
    }

    fn is_open(&mut self) -> bool {
        open_now(&self.root, &mut self.native) == Some(Overlay::Spotlight)
    }

    /// The network takes questions for `agents`, and Spotlight is turned to Ask.
    fn asks(&mut self, agents: &[(u64, &str)]) -> Notifier {
        let askee = |(account, name): &(u64, &str)| SlotAskee {
            account: *account,
            name: name.to_string(),
        };
        let askable = SlotAskable::These(agents.iter().map(askee).collect());
        let notifier = Notifier::listening(&self.on, askable);
        let spotlight = (self.layer).read_with(&self.native, |layer, _| layer.spotlight.clone());
        spotlight.update(&mut self.native, |spotlight, cx| {
            spotlight.set_mode(SpotlightMode::Ask, cx)
        });
        settle(&mut self.native);
        notifier
    }

    fn listed(&mut self) -> Vec<String> {
        let rows = (self.native).update(|_, cx| self.layer.read(cx).rows(cx));
        rows.iter().map(|row| row.title.to_string()).collect()
    }
}

#[gpui_kit::test]
fn the_arrows_and_enter_pick_the_agent_a_question_then_goes_to(cx: &mut TestAppContext) {
    let mut typing = Typing::open(cx);
    let notifier = typing.asks(&[(21, "tech"), (17, "chief")]);
    assert_eq!(typing.listed(), [""; 0], "nobody is picking");
    assert!(typing.says("Agent: tech"));
    typing.presses("down");
    assert_eq!(typing.listed(), ["tech", "chief"]);
    assert!(typing.says("Ask sends here"));
    typing.presses("down");
    typing.presses("enter");
    assert!(typing.is_open(), "picking one asks nothing yet");
    assert_eq!(typing.listed(), [""; 0]);
    assert!(typing.says("Agent: chief"));
    assert!(notifier.questions().is_empty());
    typing.native.simulate_input("what is next?");
    typing.presses("enter");
    let asked = notifier.questions();
    let asked: Vec<_> = (asked.iter())
        .map(|asked| (asked.account, asked.text.as_str()))
        .collect();
    assert_eq!(asked, [(17, "what is next?")]);
    assert!(typing.says("Sending\u{2026}"));
}

#[gpui_kit::test]
fn an_enter_let_go_with_the_agents_picks_nobody_later(cx: &mut TestAppContext) {
    let mut typing = Typing::open(cx);
    let _listens = typing.asks(&[(21, "tech"), (17, "chief")]);
    typing.layer.update(&mut typing.native, |layer, cx| {
        layer.step(true, cx);
        layer.enter(false, cx);
        assert!(layer.enters.is_some());
        (layer.spotlight.clone()).update(cx, |spotlight, cx| spotlight.choose(false, cx));
    });
    settle(&mut typing.native);
    typing.presses("down");
    assert_eq!(
        typing.listed(),
        ["tech", "chief"],
        "the agents went by themselves"
    );
}

#[gpui_kit::test]
fn the_agent_picked_is_in_sight_as_the_agents_come_up_and_as_the_arrows_move(
    cx: &mut TestAppContext,
) {
    let mut typing = Typing::open(cx);
    let names: Vec<_> = (0..30).map(|nth| format!("agent {nth}")).collect();
    let agents: Vec<_> = (0..).zip(names.iter().map(String::as_str)).collect();
    let _listens = typing.asks(&agents);
    let chain = typing.on.clone();
    let spotlight = (typing.layer).read_with(&typing.native, |layer, _| layer.spotlight.clone());
    spotlight.update(&mut typing.native, |spotlight, cx| {
        spotlight.chose_agent(chain, 29, cx)
    });
    typing.presses("down");
    let native = &mut typing.native;
    native.update(|window, cx| window.simulate_next_frame(cx));
    settle(native);
    assert!(
        is_in_sight("spotlight/29", native),
        "it opened out of sight"
    );
    for nth in (3..29).rev() {
        typing.presses("up");
        let native = &mut typing.native;
        assert!(
            is_in_sight(&format!("spotlight/{nth}"), native),
            "up to {nth}"
        );
    }
}

fn enter_waits_for_what_was_typed(earlier: &[&str], cx: &mut TestAppContext) {
    let mut search = Typing::open(cx);
    search.types("zebr");
    search.answers("zebr", earlier);
    search.types("zebra");
    search.presses("enter");
    assert_eq!(search.ran(), None, "nothing answered \"zebra\" yet");
    assert!(search.is_open());
    search.answers("zebra", &["stripes"]);
    assert_eq!(search.ran(), Some(search.link("stripes")));
}

#[gpui_kit::test]
fn enter_never_runs_a_row_only_an_earlier_text_found(cx: &mut TestAppContext) {
    enter_waits_for_what_was_typed(&["zebrawood"], cx);
}

#[gpui_kit::test]
fn enter_waits_where_the_earlier_text_found_nothing(cx: &mut TestAppContext) {
    enter_waits_for_what_was_typed(&[], cx);
}

#[gpui_kit::test]
fn a_row_the_person_walks_to_runs_though_an_earlier_text_found_it(cx: &mut TestAppContext) {
    let mut search = Typing::open(cx);
    search.types("zebr");
    search.answers("zebr", &["zebrawood", "zebrafish"]);
    search.types("zebra");
    search.presses("down");
    assert_eq!(search.ran(), None);
    search.presses("enter");
    assert_eq!(search.ran(), Some(search.link("zebrafish")));
}

#[gpui_kit::test]
fn walking_on_lets_an_enter_that_waits_go(cx: &mut TestAppContext) {
    let mut search = Typing::open(cx);
    search.types("zebr");
    search.answers("zebr", &["zebrawood", "zebrafish"]);
    search.types("zebra");
    search.presses("enter");
    search.presses("down");
    assert_eq!(search.ran(), None, "the row walked to ran by itself");
    search.answers("zebra", &["stripes"]);
    assert_eq!(search.ran(), None);
    assert!(search.is_open());
}

#[gpui_kit::test]
fn nothing_matches_is_said_only_of_a_text_that_was_answered(cx: &mut TestAppContext) {
    let mut search = Typing::open(cx);
    search.types("zebrax");
    search.answers("zebrax", &[]);
    assert!(search.says("Nothing matches “zebrax”"));
    search.types("zebra");
    assert!(!search.says("“zebra”"), "nothing answered \"zebra\" yet");
    assert!(search.says("Nothing matches “zebrax”"), "it went out");
    search.answers("zebra", &[]);
    assert!(search.says("Nothing matches “zebra”"));
}

/// The first letter of a syllable finds no word it is in, and neither does one that lacks its last.
#[gpui_kit::test]
fn a_list_stays_until_the_syllable_being_written_finds_something_or_is_done(
    cx: &mut TestAppContext,
) {
    let mut search = Typing::open(cx);
    search.composes("정");
    search.answers("정", &["정리할 일"]);
    search.syllable_is_done();
    search.composes("ㄹ");
    assert_eq!(search.listed(), ["정리할 일"], "nothing answered it yet");
    search.answers("정ㄹ", &[]);
    assert_eq!(
        search.listed(),
        ["정리할 일"],
        "it went between two syllables"
    );
    search.composes("리");
    search.answers("정리", &["정리"]);
    assert_eq!(search.listed(), ["정리"], "found as it is written");
    search.composes("맂");
    search.answers("정맂", &[]);
    assert_eq!(search.listed(), ["정리"]);
    search.syllable_is_done();
    assert_eq!(search.listed(), [""; 0]);
    assert!(
        search.says("Nothing matches “정맂”"),
        "the syllable is done"
    );
}

#[gpui_kit::test]
fn nothing_matches_is_not_said_while_the_one_that_finds_is_on_its_way(cx: &mut TestAppContext) {
    let mut search = Typing::on("spotlight-to-come".into(), cx);
    let to_come = search.app.net.network.finder_to_come_for_test();
    search.types("zebra");
    assert!(!search.says("Nothing matches"), "nobody looked yet");
    drop(to_come);
    settle(&mut search.native);
    assert!(search.says("Nothing matches “zebra”"));
}

#[gpui_kit::test]
fn typing_on_after_enter_lets_what_it_waited_for_go(cx: &mut TestAppContext) {
    let (_, root, mut native) = searching(cx);
    let layer = layer(&root, &native);
    layer.update(&mut native, |layer, _| {
        layer.enters = Some(Enter {
            on: ListFor::Text("ducktape".into()),
            another: false,
        });
    });
    native.simulate_input("ducktape");
    settle(&mut native);
    let open = open_now(&root, &mut native);
    assert_eq!(open, Some(Overlay::Spotlight), "a row ran by itself");
}

#[gpui_kit::test]
fn the_picked_row_stays_picked_as_more_is_found(cx: &mut TestAppContext) {
    const LATE: &str = "spotlight-late-view";
    let (app, _, root, mut native) = console(cx);
    let on_a_network = SessionState {
        connected: true,
        chain: "spotlight-late".into(),
        ..SessionState::default()
    };
    (app.session).update(&mut native, |session, cx| session.seed(on_a_network, cx));
    show(&root, Some(Overlay::Spotlight), &mut native);
    settle(&mut native);
    native.simulate_input("a");
    native.simulate_keystrokes("down");
    settle(&mut native);
    let layer = layer(&root, &native);
    let picked = |native: &VisualTestContext| {
        layer.read_with(native, |layer, cx| {
            let laid = layer.spotlight_view.read(cx).laid().expect("a list");
            let picked = laid.picked(layer.spotlight.read(cx).get().pick);
            let number = picked.expect("a row");
            let row = laid.row(number).expect("its row");
            (laid.at(number), row.spot.clone(), laid.order.len())
        })
    };
    let (at, before, listed) = picked(&native);
    assert_eq!(at, Some(1));
    crate::runtime::seat_compiled_for_test(&app.net.network, LATE, "a late view", "");
    let roster = crate::runtime::Roster::listing(&[LATE]);
    (app.rail).update(&mut native, |rail, cx| rail.read_off(roster, cx));
    settle(&mut native);
    let (at, after, more) = picked(&native);
    assert_eq!(more, listed + 1, "the app that came is listed");
    assert_eq!(
        (at, after),
        (Some(2), before),
        "it stands above the picked row"
    );
}

#[gpui_kit::test]
fn where_a_message_was_said_shows_beside_words_longer_than_the_row(cx: &mut TestAppContext) {
    const TEXT: &str = "launchlist";
    let mut typing = Typing::open(cx);
    let mut shown = |title: String| {
        typing.types(TEXT);
        let message = SlotFoundRow {
            title,
            meta: "#design \u{b7} Mina".into(),
            link: typing.link("7"),
            program: "acme/chat".into(),
            by_name: false,
        };
        typing.finds(TEXT, vec![message]);
        let row = typing.native.debug_bounds("spotlight-row").expect("a row");
        let meta = typing.native.debug_bounds("spotlight-meta").expect("where");
        (row, meta)
    };
    let (row, meta) = shown(format!("{TEXT} {}", "goes out today ".repeat(30)));
    assert_eq!(meta.size.width, px(META_SHOWS));
    assert!(meta.right() < row.right());
    let (_, beside) = shown(TEXT.to_owned());
    assert!(beside.left() < meta.left(), "it follows a short one");
}

#[gpui_kit::test]
fn a_row_pressed_with_the_key_held_opens_to_the_right_of_what_is_read(cx: &mut TestAppContext) {
    const TEXT: &str = "launchlist";
    const ROOMS: &str = "acme/chat";
    let on = ducklink::ChainId::of("spotlight-aside", &[0; 32]).expect("a name and a genesis");
    let on = on.to_string();
    slot::find_for_test(&on, SlotFound::default());
    let link = ducklink::mint(&on, ROOMS, &["general", TEXT]).expect("a link");
    let message = SlotFoundRow {
        title: TEXT.into(),
        link: link.clone(),
        program: ROOMS.into(),
        ..SlotFoundRow::default()
    };
    let mut typing = Typing::on(on, cx);
    let roster = crate::runtime::Roster::listing(&[CONSOLES_VIEW, ROOMS]);
    (typing.app.rail).update(&mut typing.native, |rail, cx| rail.read_off(roster, cx));
    typing.types(TEXT);
    typing.finds(TEXT, vec![message]);
    let row = typing.native.debug_bounds("spotlight-row").expect("a row");
    let row = (row.center().x.into(), row.center().y.into());
    pressed_aside(&mut typing.native, row);
    assert!(!typing.is_open());
    assert_eq!(typing.ran(), Some(link));
    let shown = programs(&mut typing.native, &typing.root);
    assert_eq!(shown, [CONSOLES_VIEW, ROOMS]);
}

#[gpui_kit::test]
fn a_screen_reader_is_told_every_row_in_its_order_and_runs_one(cx: &mut TestAppContext) {
    let (app, _, root, mut native) = console(cx);
    // `told` leaves out what lies past the window's edge
    native.simulate_resize(size(px(1280.), px(2000.)));
    let on_a_network = SessionState {
        connected: true,
        chain: "spotlight-told".into(),
        ..SessionState::default()
    };
    (app.session).update(&mut native, |session, cx| session.seed(on_a_network, cx));
    let programs: Vec<_> = (10..40)
        .map(|nth| format!("spotlight-told-{nth}"))
        .collect();
    let programs: Vec<_> = programs.iter().map(String::as_str).collect();
    let roster = crate::runtime::Roster::listing(&programs);
    (app.rail).update(&mut native, |rail, cx| rail.read_off(roster, cx));
    show(&root, Some(Overlay::Spotlight), &mut native);
    settle(&mut native);
    native.simulate_keystrokes("down");
    settle(&mut native);
    let layer = layer(&root, &native);
    let nodes = told(&mut native);
    let rows = nodes
        .iter()
        .filter(|node| word(node, "role") == "ListBoxOption");
    let rows: Vec<_> = rows.map(|row| word(row, "name").to_owned()).collect();
    layer.read_with(&native, |layer, cx| {
        let laid = layer.spotlight_view.read(cx).laid().expect("a list");
        let in_sight = f32::from(layer.spotlight_rows.bounds().size.height) / ROW;
        assert!(laid.order.len() as f32 > in_sight, "some are out of sight");
        let title = |row: &u64| laid.row(*row).expect("its row").title.to_string();
        assert_eq!(rows, laid.order.iter().map(title).collect::<Vec<_>>());
        let places = laid.places.borrow();
        assert!(laid.order.iter().all(|row| places.contains_key(row)));
    });
    let settings = native.update(|window, _| {
        let tree = window.sent_a11y_tree().expect("a tree");
        let is_settings = |node: &accesskit::Node| node.label() == Some("Ducktape settings");
        let mut nodes = tree.nodes.iter();
        let found = nodes
            .find(|(_, node)| (node.role() == accesskit::Role::ListBoxOption) & is_settings(node));
        found.map(|(id, _)| *id).expect("its row")
    });
    native.update(|window, cx| {
        let press = accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: settings,
            data: None,
        };
        window.simulate_a11y_action(press, cx);
    });
    settle(&mut native);
    let open = open_now(&root, &mut native);
    assert_ne!(open, Some(Overlay::Spotlight), "the row did not run");
}

#[test]
fn enter_runs_no_row_the_view_squeezed_or_put_where_nobody_sees_it() {
    let place = |left: f32, top: f32, wide: f32| {
        Bounds::new(point(px(left), px(top)), size(px(wide), px(ROW)))
    };
    let shows = |place| shows(place, size(px(596.), px(380.)), px(900.));
    assert!(shows(place(0., 0., 596.)));
    assert!(shows(place(0., 860., 596.)), "a scroll away");
    assert!(!shows(place(0., 0., 40.)), "too narrow to say what it is");
    assert!(!shows(place(500., 0., 596.)), "most of it past the edge");
    assert!(!shows(place(-500., 0., 596.)));
    assert!(!shows(place(0., -40., 596.)), "above the first line");
    assert!(!shows(place(0., 900., 596.)), "below the last");
}

#[test]
fn enter_is_named_for_what_it_does_and_an_act_by_its_own_name() {
    use ducktape_host::locale::{Phrase, Tongue, Words};
    use ducktape_host::session::NetworkAction;
    let row = |spot, held| SpotRow {
        kind: Phrase::default(),
        title: Words::default(),
        also: Words::default(),
        meta: Words::default(),
        spot,
        held,
        network: None,
    };
    let remove = Spot::Act(ActSpot {
        chain: "spotlight-acts".into(),
        instance: 1,
        key: 1,
        name: "Remove".into(),
        title: "Remove · Plans".into(),
        inputs: Vec::new(),
        values: Vec::new(),
    });
    let switch = Spot::Network(NetworkAction::Switch("http://a".into()));
    let rows = [
        row(remove, false),
        row(switch, false),
        row(Spot::Open("ducktape-industries/chat"), true),
        row(Spot::Settings, false),
    ];
    let said = rows.map(|row| enters(Some(&row), Tongue::ENGLISH).to_string());
    assert_eq!(said, ["Remove", "Switch", "Switch", "Open"]);
}
