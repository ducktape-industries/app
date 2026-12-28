//! What a session outside the app finds by name through the gateway, and opens by the key it was given.
use super::gateway::answer;
use super::{Entities, SessionState};
use crate::gateway::{Acted, AppAnswer, AppVerb};
use crate::shell::layers::WindowRoot;
use crate::shell::panes_tests::{console, settle};
use ducktape_host::runtime::slot;
use futures::channel::oneshot;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use view_wire::methods::{SlotFound, SlotFoundRow};

/// A session outside an app on one network, whose finder answers only when the test says so.
struct Outside {
    on: &'static str,
    app: Entities,
    native: VisualTestContext,
    _root: Entity<WindowRoot>,
}

impl Outside {
    fn of_an_app_on(on: &'static str, cx: &mut TestAppContext) -> Self {
        slot::find_for_test(on, SlotFound::default());
        let (app, _, root, mut native) = console(cx);
        let session = SessionState {
            connected: true,
            chain: on.to_owned(),
            ..SessionState::default()
        };
        (app.session).update(&mut native, |held, cx| held.seed(session, cx));
        settle(&mut native);
        Self {
            on,
            app,
            native,
            _root: root,
        }
    }

    fn asks(&mut self, verb: AppVerb) -> oneshot::Receiver<AppAnswer> {
        let (answers, answered) = oneshot::channel();
        let app = &self.app;
        (self.native).update(|_, cx| answer(app, verb, answers, cx));
        settle(&mut self.native);
        answered
    }

    fn looks_for(&mut self, query: &str) -> oneshot::Receiver<AppAnswer> {
        let query = query.to_owned();
        self.asks(AppVerb::Actions { query })
    }

    fn network_answers(&mut self, text: &str, found: SlotFound) {
        let asks = slot::asks_for_test();
        let asked = asks.iter().find(|ask| ask.text == text).expect("asked");
        let answer = SlotFound {
            ask: Some(asked.id),
            text: text.to_owned(),
            ..found
        };
        slot::find_for_test(self.on, answer);
        settle(&mut self.native);
    }

    fn runs(&mut self, network: &Option<String>, key: &str, values: &[(&str, &str)]) -> AppAnswer {
        let values = values.iter().map(|(name, value)| (*name, *value));
        let run = AppVerb::Run {
            network: network.clone(),
            key: key.to_owned(),
            values: values.map(|(a, b)| (a.to_owned(), b.to_owned())).collect(),
        };
        let mut answered = self.asks(run);
        answered.try_recv().unwrap().expect("answered at once")
    }
}

#[gpui_kit::test]
fn a_session_hears_what_a_network_has_by_a_name_once_it_looked_and_opens_it(
    cx: &mut TestAppContext,
) {
    let mut outside = Outside::of_an_app_on("gateway#0a1b2c3e", cx);
    let link = "duck://gateway-0a1b2c3e/@acme/chat/general/plans";
    let row = |link: &str, by_name| SlotFoundRow {
        title: "Ship it".into(),
        link: link.to_owned(),
        program: "acme/chat".into(),
        by_name,
        ..SlotFoundRow::default()
    };

    let mut listed = outside.looks_for(" 2447 ");
    assert_eq!(listed.try_recv(), Ok(None), "the network still looks");
    let says = "duck://gateway-0a1b2c3e/@acme/chat/general/says";
    let rows = vec![row(link, true), row(says, false)];
    let found = SlotFound {
        rows,
        ..SlotFound::default()
    };
    outside.network_answers("2447", found);
    let Ok(Some(AppAnswer::Actions { rows, missed })) = listed.try_recv() else {
        panic!("it was looked through");
    };
    let [found] = &rows[..] else {
        panic!("what it says is no action: {rows:?}");
    };
    assert_eq!(
        (found.key.as_str(), found.title.as_str()),
        (link, "Ship it")
    );
    let network = found.network.clone();
    let on = network.clone().expect("the network it is on");
    assert!(!missed.contains(&on), "{missed:?}");
    let asks = slot::asks_for_test();
    assert!(
        asks.iter().all(|ask| ask.text != "2447"),
        "it stands no more"
    );

    assert_eq!(outside.runs(&network, link, &[]), AppAnswer::Ran);
    let refused = outside.runs(&network, link, &[("title", "Plans")]);
    assert!(matches!(refused, AppAnswer::Acted(Acted::Refused(_))));
    let elsewhere = "duck://elsewhere-0a1b2c3e/@acme/chat/general/plans";
    for (network, key) in [(&network, elsewhere), (&network, "plans"), (&None, link)] {
        assert_eq!(outside.runs(network, key, &[]), AppAnswer::NoSuchAction);
    }

    let mut listed = outside.looks_for("2448");
    let short = SlotFound {
        missed: true,
        ..SlotFound::default()
    };
    outside.network_answers("2448", short);
    let Ok(Some(AppAnswer::Actions { rows, missed })) = listed.try_recv() else {
        panic!("it was looked through as far as it could be");
    };
    assert_eq!(rows, []);
    assert!(missed.contains(&on), "{missed:?}");

    let mut listed = outside.looks_for(" ");
    let Ok(Some(AppAnswer::Actions { rows, missed })) = listed.try_recv() else {
        panic!("nothing is looked for");
    };
    assert!(!rows.is_empty(), "the app's own");
    assert_eq!(missed, Vec::<String>::new());
}

#[gpui_kit::test]
fn a_session_hears_of_a_network_whose_finder_is_on_its_way_once_it_came(cx: &mut TestAppContext) {
    const TEXT: &str = "asked before it came";
    let mut outside = Outside::of_an_app_on("gateway-to-come#0a1b2c3e", cx);
    let to_come = outside.app.net.network.finder_to_come_for_test();
    let mut listed = outside.looks_for(TEXT);
    let asks = slot::asks_for_test();
    assert!(
        asks.iter().all(|ask| ask.text != TEXT),
        "nobody listens yet"
    );
    assert_eq!(listed.try_recv(), Ok(None));
    drop(to_come);
    settle(&mut outside.native);
    outside.network_answers(TEXT, SlotFound::default());
    let answered = listed.try_recv();
    assert!(matches!(answered, Ok(Some(AppAnswer::Actions { .. }))));
}
