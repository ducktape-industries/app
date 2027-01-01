//! The main view's title goes up into the shell's header: the network's name gives way to it and
//! stands under it with who reads. The header opens the networks from its mark to the row's own
//! controls, which are pressed up there as they were below.
use super::networks::bar;
use super::told::{said, told};
use super::*;
use ducktape_host::contract::testing::touch_first_for_test;
use ducktape_host::render::{draw_frame, test_style, view_id};
use ducktape_host::session::{Link, SessionState, Silence};
use gpui_kit::size;
use view_wire as wire;

const ADDS: u32 = 9;
const GOES_BACK: u32 = 10;

fn node(
    key: &str,
    mut style: gpui_kit::Div,
    interactivity: wire::Interactivity,
    children: Vec<wire::Node>,
) -> wire::Node {
    wire::Node::Container(wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(key.into())),
        style: test_style(style.style().clone()),
        interactivity: Some(Box::new(interactivity)),
        children,
    })
}

fn view(goes_back: bool) -> wire::Node {
    let mut heading = wire::Interactivity {
        role: Some(gpui_kit::Role::Heading),
        ..Default::default()
    };
    heading.aria.label = Some("Rooms".into());
    heading.aria.level = Some(1);
    let words = div().w(px(90.)).h(px(41.)).text_size(px(34.));
    let words = node("words", words, heading, Vec::new());
    let presses = |key: &str, side: f32, handler: u32| {
        let hears = wire::Interactivity {
            on_click: Some(handler),
            ..Default::default()
        };
        node(key, div().size(px(side)).flex_none(), hears, Vec::new())
    };
    let back = goes_back.then(|| presses("back", 44., GOES_BACK));
    let lead = div().flex().items_center().flex_1();
    let leads = back.into_iter().chain([words]).collect();
    let lead = node("lead", lead, Default::default(), leads);
    let add = presses("add", 36., ADDS);
    let rises = wire::Interactivity {
        title_row: Some(wire::TitleRow {
            back: false,
            rises: true,
        }),
        ..Default::default()
    };
    let row = div().flex().flex_none().items_center().w_full();
    let row = row.h(px(look::HEADER)).pl(px(16.)).pr(px(16.));
    let row = node("row", row, rises, vec![lead, add]);
    let below = div().w_full().flex_none().h(px(1000.));
    let below = node("below", below, Default::default(), Vec::new());
    let mut page = div().size_full().flex().flex_col();
    page.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let page = node("page", page, Default::default(), vec![row, below]);
    node("view", div().size_full(), Default::default(), vec![page])
}

fn bounds(key: &str, cx: &mut VisualTestContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, cx| {
        draw_frame(window, cx);
        window.find(view_id(key)).bounds()
    })
}

fn scroll(by: f32, cx: &mut VisualTestContext) {
    use gpui_kit::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
    let steps = [
        (0., TouchPhase::Started),
        (by, TouchPhase::Moved),
        (0., TouchPhase::Ended),
    ];
    for (by, touch_phase) in steps {
        cx.simulate_event(ScrollEvent {
            position: point(px(160.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            touch_phase,
            source: ScrollSource::Touch,
            ..Default::default()
        });
    }
    run_out(cx);
}

struct Shown<'a> {
    root: Entity<Root>,
    shared: Shared,
    main: &'static str,
    cx: &'a mut VisualTestContext,
}

fn shown<'a>(main: &'static str, goes_back: bool, cx: &'a mut TestAppContext) -> Shown<'a> {
    touch_first_for_test(true);
    let (root, stack, cx) = phone(cx);
    cx.simulate_resize(size(px(320.), px(640.)));
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let network = &shared.net.network;
    let frame = wire::Frame {
        root: Some(view(goes_back)),
        ..Default::default()
    };
    ducktape_host::runtime::seat_ticking_for_test(network, main, 320, &[frame]);
    let desk = ducktape_host::runtime::Place {
        route: "desk".into(),
        icon: "icons/house.svg".into(),
        name: Phrase::as_is("Desk"),
    };
    ducktape_host::runtime::name_places_for_test(network, main, &[desk]);
    sidebar_role(&shared, main, cx);
    seed_found(&shared, None, false, cx);
    for _ in 0..4 {
        run_out(cx);
    }
    assert_eq!(stack.read_with(cx, |stack, _| stack.tab()), Tab::Main);
    Shown {
        root,
        shared,
        main,
        cx,
    }
}

impl Shown<'_> {
    fn on_a_network_called(&mut self, name: &str) {
        self.shared.session.update(self.cx, |session, cx| {
            let on_it = SessionState {
                network: name.into(),
                ..session.get().clone()
            };
            session.seed(on_it, cx);
        });
        run_out(self.cx);
    }

    fn drawn(&mut self, what: &'static str) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
        self.cx.update(draw_frame);
        self.cx.debug_bounds(what)
    }

    fn networks(&mut self) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        self.drawn("home/networks")
            .expect("the way to the networks")
    }

    fn heard_by_the_view_and_opens_networks(
        &mut self,
        at: gpui_kit::Point<gpui_kit::Pixels>,
    ) -> (Vec<u32>, bool) {
        let network = self.shared.net.network.clone();
        let main = self.main;
        let heard = || -> Vec<u32> {
            (ducktape_host::runtime::ticks_for_test(&network, main).iter())
                .flatten()
                .filter_map(|event| match event {
                    wire::Event::Click { handler, .. } => Some(*handler),
                    _ => None,
                })
                .collect()
        };
        let before = heard().len();
        self.cx.simulate_click(at, gpui_kit::Modifiers::none());
        for _ in 0..2 {
            run_out(self.cx);
        }
        let opens = self.drawn("networks").is_some();
        self.root.update(self.cx, |root, cx| root.shut_networks(cx));
        for _ in 0..2 {
            run_out(self.cx);
        }
        assert_eq!(self.drawn("networks"), None);
        (heard().split_off(before), opens)
    }
}

const OPENS_THE_NETWORKS: (Vec<u32>, bool) = (Vec::new(), true);

#[gpui_kit::test]
fn the_main_views_title_takes_the_networks_names_place(cx: &mut TestAppContext) {
    let mut shown = shown("phone-rising-title", false, cx);
    let mark = px(look::gap::SM + look::SMALL_BUTTON);
    let resting = shown.networks();
    let add = bounds("add", shown.cx);
    let edge = bounds("view", shown.cx).right() - px(look::gap::SM);
    assert_eq!(resting.right(), edge, "nothing stands beside it yet");
    assert_eq!(shown.drawn("home/networks/title"), None);
    assert_eq!(bounds("view", shown.cx).top(), resting.top());
    assert_eq!(bounds("row", shown.cx).top(), resting.bottom());

    scroll(-8., shown.cx);
    let giving_way = shown.networks().right();
    assert!(
        add.left() < giving_way && giving_way < edge,
        "it makes room as it goes: {giving_way:?}"
    );

    scroll(8. - look::HEADER, shown.cx);
    let row = bounds("row", shown.cx);
    assert_eq!(row.top(), resting.top(), "the title is in the header");
    let risen = shown.networks();
    assert_eq!(risen.size.width, mark, "the name gave way");
    let words = bounds("words", shown.cx);
    assert_eq!(words.left(), risen.right() + px(look::gap::LG));

    shown.cx.simulate_resize(size(px(320.), px(2000.)));
    for _ in 0..2 {
        run_out(shown.cx);
    }
    assert_eq!(bounds("row", shown.cx).top(), resting.bottom());
    assert_eq!(shown.networks(), resting, "it fits again: the name is back");
    assert_eq!(shown.drawn("home/networks/title"), None);
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn the_header_opens_the_networks_up_to_the_rows_own_button(cx: &mut TestAppContext) {
    let mut shown = shown("phone-rising-press", false, cx);
    scroll(-300., shown.cx);
    let mark = shown.networks();
    let title = shown
        .drawn("home/networks/title")
        .expect("the title's part");
    let words = bounds("words", shown.cx);
    let add = bounds("add", shown.cx);
    assert_eq!(title.left(), mark.right(), "no gap after the mark");
    assert_eq!(title.right(), add.left());
    assert_eq!((title.top(), title.bottom()), (mark.top(), mark.bottom()));

    assert_eq!(
        shown.heard_by_the_view_and_opens_networks(mark.center()),
        OPENS_THE_NETWORKS
    );
    let on_the_words = point(words.left() + px(10.), title.center().y);
    assert_eq!(
        shown.heard_by_the_view_and_opens_networks(on_the_words),
        OPENS_THE_NETWORKS
    );
    let far_end = point(title.right() - px(1.), title.bottom() - px(1.));
    assert_eq!(
        shown.heard_by_the_view_and_opens_networks(far_end),
        OPENS_THE_NETWORKS
    );
    assert_eq!(
        shown.heard_by_the_view_and_opens_networks(add.center()),
        (vec![ADDS], false)
    );
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn what_stands_before_the_title_in_its_row_stays_the_views(cx: &mut TestAppContext) {
    let mut shown = shown("phone-rising-back", true, cx);
    scroll(-300., shown.cx);
    let back = bounds("back", shown.cx);
    let title = shown
        .drawn("home/networks/title")
        .expect("the title's part");
    assert_eq!(title.left(), bounds("words", shown.cx).left());
    assert_eq!(
        shown.heard_by_the_view_and_opens_networks(back.center()),
        (vec![GOES_BACK], false)
    );
    assert_eq!(
        shown.heard_by_the_view_and_opens_networks(title.center()),
        OPENS_THE_NETWORKS
    );
    let mark = shown.networks();
    assert_eq!(
        shown.heard_by_the_view_and_opens_networks(mark.center()),
        OPENS_THE_NETWORKS
    );
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_title_in_the_header_stands_over_the_network_and_who_reads(cx: &mut TestAppContext) {
    let mut shown = shown("phone-rising-names", false, cx);
    shown.on_a_network_called("lab");
    scroll(-300., shown.cx);
    let said = |shown: &mut Shown<'_>| {
        let network = shown.drawn("home/networks/title/network").expect("a name");
        let reader = shown.drawn("home/networks/title/reader").expect("a reader");
        (network, reader)
    };
    let (network, reader) = said(&mut shown);
    let words = bounds("words", shown.cx);
    assert_eq!(network.left(), words.left(), "under the title's own start");
    let header = shown.networks();
    let middle = header.top() + bar().middle_of_the_words;
    assert!(network.top() + px(1.) >= middle + px(look::TITLE.line() / 2.));
    assert!(network.bottom() < header.bottom());

    shown.on_a_network_called(&"ducktape-industries-".repeat(6));
    let (cut, whole) = said(&mut shown);
    let add = bounds("add", shown.cx);
    let same = |a: gpui_kit::Pixels, b: gpui_kit::Pixels| (a - b).abs() < px(1.);
    assert!(
        same(whole.size.width, reader.size.width),
        "who reads is said whole"
    );
    assert!(cut.size.width > network.size.width);
    let down = px(look::gap::XXS + look::SECONDARY.line());
    assert!(
        same(whole.right() + down, add.left()),
        "the name has the rest"
    );
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_networks_name_stands_beside_its_mark_where_nobody_reads(cx: &mut TestAppContext) {
    let mut shown = shown("phone-name-alone", false, cx);
    shown.on_a_network_called("fieldwork");
    let over_the_middle = |shown: &mut Shown<'_>| {
        let name = shown.drawn("home/networks/name").expect("the name");
        shown.networks().center().y - name.center().y
    };
    let over_a_reader = over_the_middle(&mut shown);
    assert!(over_a_reader > px(4.), "{over_a_reader:?}");
    let nobody = AccountState {
        account: Some(None),
        ..Default::default()
    };
    let account = shown.shared.account.clone();
    account.update(shown.cx, |it, cx| it.seed(nobody, None, None, cx));
    run_out(shown.cx);
    let alone = over_the_middle(&mut shown);
    assert!(alone.abs() < px(1.), "{alone:?}");
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn the_header_over_a_view_says_the_last_reply_and_moves_nothing(cx: &mut TestAppContext) {
    let mut shown = shown("phone-last-reply", false, cx);
    shown.on_a_network_called("lab");
    let before = shown.networks();
    (shown.shared.chain).update(shown.cx, |chain, _| chain.heard = 1_750_000_000);
    shown.shared.session.update(shown.cx, |session, cx| {
        let on_it = SessionState {
            connected: true,
            link: Link::Connected,
            ..session.get().clone()
        };
        session.seed(on_it, cx);
        for _ in 0..2 {
            let lost = noded_client::Error::Unreachable(noded_client::words::own("lost"));
            session.status_answered(Err(lost), cx);
        }
    });
    run_out(shown.cx);
    let nodes = told(shown.cx);
    let header = nodes.iter().map(said).find(|it| it.contains(", lab"));
    let header = header.expect("nothing opens the networks");
    assert!(header.contains("No reply since "), "{header}");
    assert!(header.ends_with(" from lab"), "{header}");
    assert_eq!(shown.networks(), before);
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn the_header_over_a_view_says_why_the_network_does_not_answer(cx: &mut TestAppContext) {
    let mut shown = shown("phone-silent-header", false, cx);
    shown.on_a_network_called("lab");
    let mut under = |link: Link| {
        shown.shared.session.update(shown.cx, |session, cx| {
            let on_it = SessionState {
                connected: true,
                link,
                ..session.get().clone()
            };
            session.seed(on_it, cx);
        });
        run_out(shown.cx);
        let nodes = told(shown.cx);
        let header = nodes.iter().map(said).find(|it| it.contains(", lab"));
        header.expect("nothing opens the networks")
    };
    let reads = "Button Switch workspace, lab, ada";
    assert_eq!(under(Link::Connected), reads);
    assert_eq!(under(Link::Away(Silence::Unexplained)), reads);
    for silence in [
        Silence::Absent { answered: None },
        Silence::Barred,
        Silence::Unlisted,
        Silence::Offline,
    ] {
        let why = silence.caption("lab", Tongue::ENGLISH).expect("a reason");
        let said = format!("Button Switch workspace, lab, {why}");
        assert_eq!(under(Link::Away(silence)), said);
    }
    assert_eq!(under(Link::Connected), reads, "it answers again");
    touch_first_for_test(false);
}
