use super::{Opens, Page as ItsPage, section};
use crate::runtime::menus::{ProgramRow, Row};
use crate::shell::entities::{Entities, NetworksShown};
use crate::shell::halo_log::tests::click;
use crate::shell::ink::Ink;
use crate::shell::layers::tests::{Seed, drawn, open_console};
use ducktape_host::contract::HaloStop;
use ducktape_host::locale::{Phrase, Tongue};
use ducktape_host::session::{Halo, HaloRefused, HaloRun, HaloState, HaloWaitsFor, NodeHalo};
use gpui_kit::{
    App, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, WindowHandle, div, px, size,
};
use std::collections::BTreeSet;
use view_wire::menus::Menu;

struct Page {
    halo: Entity<Halo>,
    states: NetworksShown,
    opened: Vec<&'static str>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = cx.entity();
        let opens = |what: &'static str| {
            let page = page.clone();
            move |cx: &mut App| page.update(cx, |page, _| page.opened.push(what))
        };
        let t = Tongue::ENGLISH;
        let its_page = |its: &ProgramRow| ItsPage {
            id: its.id(),
            name: its.row.name.said(t),
            about: its.row.about.as_ref().map(|about| about.said(t)),
            open: Box::new(opens("its page")),
        };
        let pages = (self.states.computer.as_ref()).map(|rows| rows.iter().map(its_page).collect());
        let opens = Opens {
            log: opens("its log"),
            pages,
        };
        let ink = Ink::of(design::Look::default(), false);
        let section = section(&self.halo, &self.states, opens, &ink, t);
        div().w(px(638.)).child(section)
    }
}

fn what_runs_here() -> ProgramRow {
    let [name, about, _] = PAGE;
    let row = Row {
        menu: Menu::Computer,
        card: false,
        route: Some("this-computer".to_owned()),
        icon: String::new(),
        name: Phrase::as_is(name),
        about: Some(Phrase::as_is(about)),
    };
    ProgramRow {
        program: "owner/computers",
        row,
    }
}

fn on(halo: HaloState) -> NetworksShown {
    NetworksShown {
        networks: Vec::new(),
        name: "testpond".to_owned(),
        rows: Vec::new(),
        computer: Some(vec![what_runs_here()]),
        teardown: Default::default(),
        halo,
        halo_on: true,
        nodes: Default::default(),
        network: None,
    }
}

fn runs() -> HaloState {
    HaloState {
        run: HaloRun::Listed,
        key: Some("ab".repeat(32)),
        mine: Some(Ok(())),
        ..HaloState::default()
    }
}

struct Shown {
    window: WindowHandle<Page>,
    native: VisualTestContext,
    _app: Entities,
}

impl Shown {
    fn new(cx: &mut TestAppContext) -> Self {
        let (app, _, _, _) = open_console(Seed::boot(), cx);
        let halo = app.net.halo.clone();
        let window = cx.open_window(size(px(700.), px(600.)), move |_, _| Page {
            halo,
            states: on(runs()),
            opened: Vec::new(),
        });
        cx.run_until_parked();
        Self {
            window,
            native: VisualTestContext::from_window(window.into(), cx),
            _app: app,
        }
    }

    fn says(&mut self, states: NetworksShown) -> BTreeSet<String> {
        let drawn_anew = self.window.update(&mut *self.native, |page, _, cx| {
            page.states = states;
            cx.notify();
        });
        drawn_anew.expect("the window");
        self.native.run_until_parked();
        let names = drawn(&mut self.native).into_iter().map(|(_, name, _)| name);
        names.filter(|name| !name.is_empty()).collect()
    }
}

fn all(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

const TITLE: &str = "This computer's halo";
const SWITCH: [&str; 2] = [
    "Run a halo here",
    "Lets testpond use this computer for what you allow, while the app is open.",
];
const LOG: &str = "Open the halo log";
const PAGE: [&str; 3] = [
    "What runs here",
    "Choose it on this computer's page. Your other devices open it too.",
    "Open What runs here",
];

#[gpui_kit::test]
fn a_halo_that_runs_shows_its_switch_that_it_runs_and_the_way_to_its_page_and_no_more(
    cx: &mut TestAppContext,
) {
    let mut shown = Shown::new(cx);
    let three = [&[TITLE][..], &SWITCH, &["Running", LOG], &PAGE].concat();
    assert_eq!(shown.says(on(runs())), all(&three));
    let off = NetworksShown {
        halo_on: false,
        ..on(HaloState::default())
    };
    let one = [&[TITLE][..], &SWITCH].concat();
    assert_eq!(shown.says(off), all(&one));
}

#[gpui_kit::test]
fn its_log_and_its_page_open_at_a_press(cx: &mut TestAppContext) {
    let mut shown = Shown::new(cx);
    click(&mut shown.native, LOG);
    click(&mut shown.native, PAGE[2]);
    let opened = shown
        .window
        .read_with(&shown.native, |page, _| page.opened.clone());
    assert_eq!(opened.expect("the window"), ["its log", "its page"]);
}

#[gpui_kit::test]
fn what_keeps_it_from_running_stands_in_the_one_row_with_what_mends_it(cx: &mut TestAppContext) {
    let mut shown = Shown::new(cx);
    let away = "Can't connect to testpond right now";
    let out_of_reach = HaloState {
        away: true,
        ..runs()
    };
    let starts = HaloState {
        run: HaloRun::Starting,
        away: true,
        ..HaloState::default()
    };
    let stopped = |stop| HaloState {
        run: HaloRun::Stopped(stop),
        ..HaloState::default()
    };
    let somebody_elses = HaloState {
        mine: Some(Err(HaloRefused::Said(Phrase::as_is(
            "Another account has it.",
        )))),
        ..runs()
    };
    let not_mine = [
        "Not confirmed as yours on testpond",
        "Another account has it.",
        "Try again",
        LOG,
    ];
    let waits = |what| HaloState {
        run: HaloRun::Waits(what),
        ..HaloState::default()
    };
    let signs_in = "Starts once you sign in to testpond";
    let connects = "Starts once it can connect to testpond";
    let makes_one = "Starts once you have an account on testpond";
    let cases: [(HaloState, &[&str], &[&str]); 6] = [
        (waits(HaloWaitsFor::SignIn), &[signs_in], &[]),
        (waits(HaloWaitsFor::Account), &[makes_one], &[]),
        (out_of_reach, &["Running", away, LOG], &PAGE),
        (starts, &[connects, LOG], &[]),
        (
            stopped(HaloStop::Failed("no route".to_owned())),
            &["Stopped on an error", "no route", LOG, "Start the halo"],
            &[],
        ),
        (somebody_elses, &not_mine, &PAGE),
    ];
    for (halo, row, page) in cases {
        let whole = [&[TITLE][..], &SWITCH, row, page].concat();
        assert_eq!(shown.says(on(halo)), all(&whole));
    }
    let taken_out = shown.says(on(stopped(HaloStop::TakenOut)));
    assert!(
        taken_out.contains("Add this computer again"),
        "{taken_out:?}"
    );
}

#[gpui_kit::test]
fn a_halo_the_computers_own_node_runs_has_no_switch_and_no_log_here(cx: &mut TestAppContext) {
    let mut shown = Shown::new(cx);
    let by_node = |stands| HaloState {
        by_node: Some(stands),
        run: HaloRun::Off,
        ..runs()
    };
    let runs_it = "It runs with testpond on this computer, even when the app is closed.";
    let whole = [&[TITLE, "Running", runs_it][..], &PAGE].concat();
    assert_eq!(shown.says(on(by_node(NodeHalo::Runs))), all(&whole));
    let unlisted = HaloState {
        mine: None,
        ..by_node(NodeHalo::Unlisted("no room".to_owned()))
    };
    let whole = [
        TITLE,
        "testpond doesn't list it now",
        "no room",
        "Try again",
    ];
    assert_eq!(shown.says(on(unlisted)), all(&whole));
}

#[gpui_kit::test]
fn a_network_without_such_a_page_says_whom_to_ask(cx: &mut TestAppContext) {
    let mut shown = Shown::new(cx);
    let nowhere = NetworksShown {
        computer: Some(Vec::new()),
        ..on(runs())
    };
    let said = shown.says(nowhere);
    assert!(!said.contains(PAGE[2]), "{said:?}");
    let asks = |line: &String| line.contains("Ask one of your agents");
    assert!(said.iter().any(asks), "{said:?}");
    let unread = NetworksShown {
        computer: None,
        ..on(runs())
    };
    let whole = [&[TITLE][..], &SWITCH, &["Running", LOG]].concat();
    assert_eq!(
        shown.says(unread),
        all(&whole),
        "before its programs were read"
    );
}
