use super::super::*;
use super::*;
use gpui_kit::{
    IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, div,
    px, size,
};
use view_wire::methods::Method as _;

fn instance() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn opener() -> Opener {
    Rc::new(|link: &str, _: &App| {
        let rest = link.strip_prefix("test:")?;
        let (program, route) = rest.split_once('/').unwrap_or((rest, ""));
        let route = (!route.is_empty()).then(|| route.to_owned());
        Some((crate::runtime::intern(program), route))
    })
}

fn at(key: &str) -> AuthoredPath {
    vec![wire::ElementIdWire::Name(key.into())]
}

fn framing(links: &[&str]) -> wire::Node {
    let children = (links.iter().enumerate())
        .map(|(at, link)| wire::Node::Embed {
            shares_layer: false,
            id: wire::ElementIdWire::Name(format!("frame-{at}").into()),
            link: (*link).into(),
            style: crate::render::plain_style(),
            given: Vec::new(),
            on_ask: None,
            on_stopped: None,
            flows: false,
            retired_lend: false,
            fits: false,
            body: false,
        })
        .collect();
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("root".into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children,
    })
}

fn wanted_link(link: &str) -> Wanted {
    Wanted {
        link: link.into(),
        body: false,
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        layout: FrameLayout::Fill,
    }
}

fn seated(shown: &HashMap<AuthoredPath, Framed>, path: &AuthoredPath) -> Entity<Seat> {
    match shown.get(path) {
        Some(Framed::Seated(seat)) => seat.clone(),
        other => panic!("no seat at {path:?}: {other:?}"),
    }
}

fn reconcile(seat: &Entity<Seat>, wanted: &[(&str, &str)], cx: &mut TestAppContext) {
    let wanted = (wanted.iter())
        .map(|(key, link)| (at(key), wanted_link(link)))
        .collect();
    seat.update(cx, |seat, cx| seat.reconcile_frames(wanted, cx));
    in_sight(seat, cx);
}

fn in_sight(seat: &Entity<Seat>, cx: &mut TestAppContext) {
    seat.update(cx, |seat, cx| {
        let parent = seat.frame_parent();
        let asleep: Vec<AuthoredPath> = (seat.frames_shown().into_iter())
            .filter(|(_, framed)| matches!(framed, Framed::Asleep { .. }))
            .map(|(path, _)| path)
            .collect();
        for path in asleep {
            seat.frames.wake(&path, &parent, cx);
        }
    });
}

fn shown(seat: &Entity<Seat>, cx: &TestAppContext) -> HashMap<AuthoredPath, Framed> {
    seat.read_with(cx, |seat, _| seat.frames_shown())
}

#[gpui_kit::test]
fn a_frame_keeps_its_seat_by_path_routes_within_its_view_and_reseats_for_another(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), "frames-parent", instance(), cx));
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    parent.update(cx, |seat, cx| {
        seat.reconcile_frames(vec![(at("a"), wanted_link("test:frames-a"))], cx)
    });
    assert_eq!(
        shown(&parent, cx).get(&at("a")),
        Some(&Framed::Asleep { shows_load: false }),
        "a new frame runs no view until its box shows"
    );
    reconcile(&parent, &[("a", "test:frames-a")], cx);
    let first = seated(&shown(&parent, cx), &at("a"));
    assert_eq!(first.read_with(cx, |seat, _| seat.program()), "frames-a");
    reconcile(&parent, &[("a", "test:frames-a/elsewhere")], cx);
    assert_eq!(
        seated(&shown(&parent, cx), &at("a")),
        first,
        "a link to the same view is routed to the seat it has"
    );
    reconcile(&parent, &[("a", "test:frames-b")], cx);
    let other = seated(&shown(&parent, cx), &at("a"));
    assert_ne!(other, first, "a link to another view seats that view");
    assert_eq!(other.read_with(cx, |seat, _| seat.program()), "frames-b");
    reconcile(
        &parent,
        &[("a", "test:frames-b"), ("b", "test:frames-a")],
        cx,
    );
    assert_eq!(seated(&shown(&parent, cx), &at("a")), other);
    assert_eq!(shown(&parent, cx).len(), 2, "one seat per path");
    reconcile(&parent, &[], cx);
    assert!(
        shown(&parent, cx).is_empty(),
        "a node gone lets its seat go"
    );
}

#[gpui_kit::test]
fn a_seat_knows_its_own_view_and_the_ones_framed_in_it(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), "frames-knows", instance(), cx));
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    reconcile(&parent, &[("a", "test:frames-known")], cx);
    let framed = seated(&shown(&parent, cx), &at("a"));
    let seats = |instance: u64, cx: &TestAppContext| {
        parent.read_with(cx, |seat, cx| seat.seats_the_view(instance, cx))
    };
    let its_own = parent.read_with(cx, |seat, _| seat.instance());
    let framed = framed.read_with(cx, |seat, _| seat.instance());
    assert!(seats(its_own, cx) & seats(framed, cx));
    assert!(!seats(instance(), cx), "a view that stands elsewhere");
    reconcile(&parent, &[], cx);
    assert!(!seats(framed, cx), "a view no longer framed in it");
}

#[gpui_kit::test]
fn a_link_no_view_opens_and_a_frame_past_the_deepest_are_cards(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), "frames-cards", instance(), cx));
    reconcile(&parent, &[("a", "test:frames-a")], cx);
    assert_eq!(
        shown(&parent, cx).get(&at("a")),
        Some(&Framed::Card("test:frames-a".into())),
        "a seat with no opener frames nothing"
    );
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    reconcile(&parent, &[("a", "https://example.com/page")], cx);
    assert_eq!(
        shown(&parent, cx).get(&at("a")),
        Some(&Framed::Card("https://example.com/page".into()))
    );
    let deepest = cx.new(|cx| Seat::on(network.clone(), "frames-deepest", instance(), cx));
    deepest.update(cx, |seat, _| {
        seat.sit_in_a_frame(
            Some(opener()),
            Nesting {
                depth: MOST_NESTED,
                ..Nesting::default()
            },
        )
    });
    reconcile(&deepest, &[("a", "test:frames-a")], cx);
    assert_eq!(
        shown(&deepest, cx).get(&at("a")),
        Some(&Framed::Card("test:frames-a".into())),
        "no preview opens deeper than the deepest"
    );
    let nested = cx.new(|cx| Seat::on(network.clone(), "frames-nested", instance(), cx));
    nested.update(cx, |seat, _| {
        seat.sit_in_a_frame(
            Some(opener()),
            Nesting {
                depth: MOST_NESTED - 1,
                ..Nesting::default()
            },
        )
    });
    reconcile(&nested, &[("a", "test:frames-a")], cx);
    let inner = seated(&shown(&nested, cx), &at("a"));
    inner.update(cx, |seat, cx| {
        seat.reconcile_frames(vec![(at("b"), wanted_link("test:frames-b"))], cx)
    });
    assert_eq!(
        shown(&inner, cx).get(&at("b")),
        Some(&Framed::Card("test:frames-b".into())),
        "a frame's own frames count one deeper"
    );
}

fn place_body(parent: &Entity<Seat>, link: &str, cx: &mut TestAppContext) -> Framed {
    let node = wire::Node::Embed {
        id: wire::ElementIdWire::Name("part".into()),
        link: link.into(),
        style: crate::render::plain_style(),
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows: false,
        retired_lend: false,
        fits: false,
        shares_layer: false,
        body: true,
    };
    let wanted = wanted(&crate::render::ViewTree::new(node));
    parent.update(cx, |seat, cx| seat.reconcile_frames(wanted, cx));
    in_sight(parent, cx);
    shown(parent, cx)[&at("part")].clone()
}

#[gpui_kit::test]
fn a_preview_shows_its_own_body_but_cannot_unfold_more_links(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let root = cx.new(|cx| Seat::on(network.clone(), "frames-root", instance(), cx));
    root.update(cx, |seat, _| seat.set_opener(opener()));
    let Framed::Seated(feed) = place_body(&root, "test:frames-feed/home", cx) else {
        panic!("the standalone screen shows its body");
    };
    reconcile(&feed, &[("preview", "test:frames-detail/7")], cx);
    let detail = seated(&shown(&feed, cx), &at("preview"));
    let link = "test:frames-feed/7";
    let card = Framed::Card(link.into());
    reconcile(&detail, &[("part", link)], cx);
    assert_eq!(shown(&detail, cx)[&at("part")], card);
    let Framed::Seated(inner) = place_body(&detail, link, cx) else {
        panic!("the very same link as the preview's body must seat");
    };
    assert_ne!(inner, feed);
    assert_eq!(
        place_body(&detail, "test:frames-feed/8", cx),
        Framed::Seated(inner.clone())
    );
    reconcile(&inner, &[("link", "test:frames-more")], cx);
    assert!(matches!(shown(&inner, cx)[&at("link")], Framed::Card(_)));
    assert!(matches!(
        place_body(&inner, "test:frames-detail/9", cx),
        Framed::Card(_)
    ));
    assert!(matches!(
        place_body(&inner, "test:frames-feed/9", cx),
        Framed::Card(_)
    ));
    assert!(matches!(
        place_body(&inner, "https://example.com", cx),
        Framed::Card(_)
    ));
    reconcile(&detail, &[("part", link)], cx);
    assert_eq!(shown(&detail, cx)[&at("part")], card);
}

#[gpui_kit::test]
fn changing_the_role_at_one_path_replaces_its_composition_ancestry(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let root = cx.new(|cx| Seat::on(network.clone(), "frames-original", instance(), cx));
    root.update(cx, |seat, _| seat.set_opener(opener()));
    let link = "test:frames-part";
    let original = "test:frames-original";
    reconcile(&root, &[("part", link)], cx);
    let preview = seated(&shown(&root, cx), &at("part"));
    assert!(matches!(
        place_body(&preview, original, cx),
        Framed::Seated(_)
    ));
    let Framed::Seated(body) = place_body(&root, link, cx) else {
        panic!("expected the new part");
    };
    assert_ne!(preview, body);
    assert_eq!(
        place_body(&body, original, cx),
        Framed::Card(original.into())
    );
}

#[gpui_kit::test]
fn a_link_the_parents_own_program_opens_is_a_card(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let chat = cx.new(|cx| Seat::on(network.clone(), "frames-chat", instance(), cx));
    chat.update(cx, |seat, _| seat.set_opener(opener()));
    reconcile(
        &chat,
        &[
            ("a", "test:frames-chat/thread-7"),
            ("b", "test:frames-page"),
        ],
        cx,
    );
    let shown = shown(&chat, cx);
    assert_eq!(
        shown.get(&at("a")),
        Some(&Framed::Card("test:frames-chat/thread-7".into())),
        "a chat link inside chat is a card"
    );
    assert!(
        matches!(shown.get(&at("b")), Some(Framed::Seated(_))),
        "a link another program opens is framed"
    );
}

struct Root {
    seat: Entity<Seat>,
    _watch: gpui_kit::Subscription,
}

impl Render for Root {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let tree = self.seat.read(cx).tree();
        div()
            .size_full()
            .children(tree.map(gpui_kit::AnyView::from))
    }
}

fn draw_now(native: &mut VisualTestContext) {
    native.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    native.run_until_parked();
}

fn opened(
    cx: &mut TestAppContext,
    network: &Arc<Network>,
    parent: &'static str,
) -> (Entity<Seat>, VisualTestContext) {
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::on(network.clone(), parent, instance(), cx));
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.set_opener(opener());
            seat.place(handle, Some((400., 300.)), true, cx);
        });
        Root {
            seat: seat.clone(),
            _watch: cx.observe(&seat, |_, _, cx| cx.notify()),
        }
    });
    let root = window.root(cx).unwrap();
    let parent = root.read_with(cx, |root, _| root.seat.clone());
    let native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    (parent, native)
}

#[gpui_kit::test]
fn a_frame_out_of_sight_is_hidden_keeps_its_seat_and_shows_it_again_until_its_embedder_lets_go(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PARENT: &str = "frames-sight-parent";
    const CHILD: &str = "frames-sight-child";
    cx.update(gpui_kit::init);
    crate::runtime::seat_for_test(&network, CHILD, 320);
    let framing = framing(&["test:frames-sight-child"]);
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, framing);
    let (parent, mut native) = opened(cx, &network, PARENT);
    let path = vec![
        wire::ElementIdWire::Name("root".into()),
        wire::ElementIdWire::Name("frame-0".into()),
    ];
    draw_now(&mut native);
    let child = seated(&shown(&parent, &native), &path);
    let shows = |native: &VisualTestContext| child.read_with(native, |seat, _| seat.in_frame);
    draw_now(&mut native);
    let turned = child.read_with(&native, |seat, _| seat.turns);
    assert!(turned > 0, "a frame drawn in sight turns");
    assert_eq!(shows(&native), Some(true), "and shows");
    let placed = |visible| crate::render::FramePlaced {
        path: path.clone(),
        body: (400., 300.),
        visible,
    };
    parent.update(&mut native, |seat, cx| {
        seat.frame_placed(&placed(false), cx)
    });
    assert_eq!(
        seated(&shown(&parent, &native), &path),
        child,
        "out of sight, the frame keeps its seat"
    );
    assert_eq!(shows(&native), Some(false), "hidden, as a covered pane is");
    parent.update(&mut native, |seat, cx| seat.frame_placed(&placed(true), cx));
    assert_eq!(
        seated(&shown(&parent, &native), &path),
        child,
        "back in sight, the same seat shows what it loaded"
    );
    assert_eq!(shows(&native), Some(true), "and shows again");
    parent.update(&mut native, |seat, cx| {
        let _ = seat.hide(cx);
    });
    assert!(
        shown(&parent, &native).is_empty(),
        "its embedder's seat let go lets every frame go"
    );
}

/// A view starts over after a node was away for a minute, and as new code of it lands. This one
/// draws the frame only once it was told who reads here, and says nothing of that in its state.
#[gpui_kit::test]
fn a_frame_goes_on_as_the_view_that_embeds_it_starts_over(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PARENT: &str = "frames-start-over-parent";
    const CHILD: &str = "frames-start-over-child";
    cx.update(gpui_kit::init);
    crate::runtime::seat_for_test(&network, CHILD, 320);
    let asks_who_reads = wire::Frame {
        root: Some(framing(&[])),
        requests: vec![wire::Request {
            id: 1,
            kind: wire::methods::HostSession::KIND.into(),
            payload: wire::encode(&()),
        }],
        ..Default::default()
    };
    let was_told = wire::Frame {
        root: Some(framing(&["test:frames-start-over-child"])),
        ..Default::default()
    };
    let wat = super::super::first_frame_tests::frames_wat(&[asks_who_reads, was_told]);
    let reads_its_state = "(i32.load8_u (local.get 0))";
    assert!(wat.contains(reads_its_state));
    let code = wat.replace(reads_its_state, "(i32.const 0)");
    let code = crate::runtime::view::prepared_for_test(code);
    let declared = [wire::methods::Capability::Host];
    crate::runtime::seat_code_for_test(&network, PARENT, 320, code);
    crate::runtime::declare_for_test(&network, PARENT, &declared);
    let (parent, mut native) = opened(cx, &network, PARENT);
    let reader = crate::runtime::props(true, "dev", "aa", Some(Some(4)), "");
    native.update(|_, cx| parent.update(cx, |seat, cx| seat.set_props(reader, cx)));
    native.run_until_parked();
    draw_now(&mut native);
    let child = seated(&shown(&parent, &native), &the_first_frame());

    let pane = parent.read_with(&native, |seat, _| (seat.program(), seat.instance()));
    let mounted = network.seats.lock().unwrap()[&pane].clone();
    let alive = |mounted: &Mutex<Mounted>| match &lock(mounted).slot {
        Slot::Ready(view) => view.alive.clone(),
        _ => panic!("not seated"),
    };
    let old = alive(&mounted);
    let generation = lock(&mounted).start();
    let load = Load {
        program: PARENT,
        seat: mounted.clone(),
        generation,
        asked_of: network.connection.lock().unwrap().clone(),
        code: Some((::abi::BlobId::Sha256([7; 32]), false)),
    };
    load.land(|load, _| {
        let mut again = ViewCode::for_test("", "", 320);
        again.hash = code;
        again.listing.capabilities = declared.to_vec();
        Ok(Loaded::Swap {
            code: again,
            shown: load.program.into(),
        })
    });
    native.run_until_parked();
    draw_now(&mut native);
    assert!(
        !Arc::ptr_eq(&alive(&mounted), &old),
        "the view started over"
    );
    assert_eq!(
        seated(&shown(&parent, &native), &the_first_frame()),
        child,
        "its first tree holds the frame, which goes on with what it read"
    );
}

fn page(key: &str, depth: u32, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(key.to_owned().into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            page: Some(depth),
            ..Default::default()
        })),
        children,
    })
}

fn covered_by_the_page_on_top(page: wire::Node) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::test_style(div().hidden().style().clone()),
        interactivity: Default::default(),
        children: vec![page],
    })
}

#[gpui_kit::test]
fn a_frame_shows_and_turns_for_as_long_as_its_page_is_in_sight_beside_another(
    cx: &mut TestAppContext,
) {
    const PARENT: &str = "frames-paged-parent";
    const CHILD: &str = "frames-paged-child";
    crate::contract::testing::touch_first_for_test(true);
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_for_test(&network, CHILD, 320);
    let room = || {
        let framed = framing(&["test:frames-paged-child"]);
        page("room", 0, framed.children().to_vec())
    };
    let over_the_room = vec![
        page("details", 1, Vec::new()),
        covered_by_the_page_on_top(room()),
    ];
    crate::runtime::seat_drawn_once_for_test(&network, PARENT, 320, holding(vec![room()]));
    let (parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    let path = ["root", "room", "frame-0"].map(|name| wire::ElementIdWire::Name(name.into()));
    let child = seated(&shown(&parent, &native), &path.to_vec());
    draw_now(&mut native);
    let in_frame = |native: &VisualTestContext| child.read_with(native, |seat, _| seat.in_frame);
    let turns = |native: &VisualTestContext| child.read_with(native, |seat, _| seat.turns);
    assert_eq!(in_frame(&native), Some(true));
    let tree = (parent.read_with(&native, |seat, _| seat.tree())).expect("the page's tree");
    let lands = |native: &mut VisualTestContext| {
        let whole = crate::motion::idiom().push.duration;
        native.executor().advance_clock(whole);
        native.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        native.run_until_parked();
        draw_now(native);
        assert!(!tree.read_with(native, |tree, _| tree.page_moving()));
    };

    tree.update(&mut native, |tree, cx| {
        tree.replace(holding(over_the_room), &[], cx)
    });
    draw_now(&mut native);
    draw_now(&mut native);
    assert_eq!(in_frame(&native), Some(true), "as details open over it");
    lands(&mut native);
    assert_eq!(in_frame(&native), Some(false), "details cover it");

    let before = turns(&native);
    let is_held = tree.update(&mut native, |tree, cx| {
        tree.hold_page(crate::render::Uncovers::Parent, cx) & tree.drag_page(0.25, 0., cx)
    });
    assert!(is_held);
    draw_now(&mut native);
    draw_now(&mut native);
    assert_eq!(in_frame(&native), Some(true), "a finger uncovers it");
    assert!(turns(&native) > before, "what came meanwhile is drawn");

    tree.update(&mut native, |tree, cx| tree.drag_page_cancelled(cx));
    draw_now(&mut native);
    lands(&mut native);
    assert_eq!(in_frame(&native), Some(false), "covered again");
    crate::contract::testing::touch_first_for_test(false);
}

const PRESSED: u32 = 7;

fn as_tall_as_the_window() -> wire::StyleId {
    crate::render::test_style(div().w_full().h(px(300.)).style().clone())
}

fn takes_presses() -> wire::Node {
    let mut root = framing(&[]);
    let wire::Node::Container(view_wire::ContainerNode {
        style,
        interactivity,
        ..
    }) = &mut root
    else {
        unreachable!()
    };
    *style = as_tall_as_the_window();
    interactivity.get_or_insert_default().on_mouse_down = Some(PRESSED);
    root
}

fn filled_by(link: &str) -> wire::Node {
    let mut root = framing(&[link]);
    let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut root else {
        unreachable!()
    };
    let Some(wire::Node::Embed { style, .. }) = children.first_mut() else {
        unreachable!()
    };
    *style = as_tall_as_the_window();
    root
}

/// `framing` with its frames parts of its own screen, not links in its content.
fn composed_of(mut framing: wire::Node) -> wire::Node {
    let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut framing else {
        unreachable!()
    };
    for child in children {
        if let wire::Node::Embed { body, .. } = child {
            *body = true;
        }
    }
    framing
}

fn hears_a_press(child: &Entity<Seat>, native: &mut VisualTestContext) -> bool {
    let presses = |native: &mut VisualTestContext| {
        child.update(native, |seat, _| {
            seat.with_view_for_test(|view| {
                let told = view.ticked_with.iter().flatten().chain(&view.pending);
                told.filter(|event| {
                    matches!(
                        event,
                        wire::Event::MouseDown {
                            handler: PRESSED,
                            ..
                        }
                    )
                })
                .count()
            })
        })
    };
    let before = presses(native);
    let middle = gpui_kit::point(px(200.), px(150.));
    let held = gpui_kit::Modifiers::default();
    native.simulate_mouse_down(middle, gpui_kit::MouseButton::Left, held);
    native.simulate_mouse_up(middle, gpui_kit::MouseButton::Left, held);
    draw_now(native);
    presses(native) > before
}

#[gpui_kit::test]
fn a_frame_sent_to_another_place_draws_nothing_of_the_last_until_its_view_has_gone_there(
    cx: &mut TestAppContext,
) {
    const PARENT: &str = "frames-going-parent";
    const CHILD: &str = "frames-going-child";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_drawing_for_test(&network, CHILD, 320, takes_presses());
    let framing = filled_by("test:frames-going-child/room/one");
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, framing);
    let (parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    draw_now(&mut native);
    let path = vec![
        wire::ElementIdWire::Name("root".into()),
        wire::ElementIdWire::Name("frame-0".into()),
    ];
    let child = seated(&shown(&parent, &native), &path);
    assert!(hears_a_press(&child, &mut native), "the room it opened at");
    let sent_to = |place: &str, native: &mut VisualTestContext| {
        let link = format!("test:{CHILD}/room/{place}");
        parent.update(native, |seat, cx| {
            seat.reconcile_frames(vec![(path.clone(), wanted_link(&link))], cx)
        });
        native.update(|window, cx| window.draw(cx).clear(cx));
    };

    sent_to("two", &mut native);
    assert!(
        !hears_a_press(&child, &mut native),
        "a press before the view went there reaches nothing of the room left"
    );
    assert!(
        hears_a_press(&child, &mut native),
        "a view that hears no route is not waited for"
    );

    child.update(&mut native, |seat, _| {
        seat.with_view_for_test(|view| {
            view.subscribers.add(crate::runtime::Topic::Route, 99);
        })
    });
    native.run_until_parked();
    sent_to("three", &mut native);
    assert!(!hears_a_press(&child, &mut native), "on its way again");
    assert!(hears_a_press(&child, &mut native), "its view drew it there");

    sent_to("three/5", &mut native);
    assert!(
        hears_a_press(&child, &mut native),
        "a message of the room it shows leaves the room drawn"
    );
}

#[gpui_kit::test]
fn a_frame_whose_key_went_starts_again_where_its_link_leads(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    const CHILD: &str = "frames-rekeyed";
    let still = wire::Node::empty();
    let signed_by = |signer| crate::runtime::props(true, "frames-net", signer, None, "");
    let parent = ("frames-rekeyed-parent", Some(signed_by("aa")));
    let (parent, frame) = framed_as(cx, parent, CHILD, still);
    let network = parent.read_with(cx, |seat, _| seat.frame_parent().network);
    let instance = frame.read_with(cx, |seat, _| seat.instance());
    let sent_to = || crate::runtime::take_route(&network, CHILD, instance);
    reconcile(&parent, &[("a", "test:frames-rekeyed/room/one")], cx);
    assert_eq!(sent_to().as_deref(), Some("room/one"));
    let again = parent.update(cx, |seat, cx| {
        seat.set_props(signed_by(""), cx);
        sent_to()
    });
    assert_eq!(again.as_deref(), Some("room/one"), "it starts nowhere");
}

struct Sign(crate::motion::Wait);

impl Render for Sign {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let sign = div().size_full().bg(gpui_kit::red());
        crate::motion::once_it_is_a_wait(sign, Some(&self.0))
    }
}

fn is_seen_after(millis: &[u64], wait: &crate::motion::Wait, cx: &mut TestAppContext) -> bool {
    how_much_is_seen_after(millis, wait, cx) > 0.
}

fn how_much_is_seen_after(
    millis: &[u64],
    wait: &crate::motion::Wait,
    cx: &mut TestAppContext,
) -> f32 {
    let wait = wait.clone();
    let window = cx.open_window(size(px(10.), px(10.)), |_, _| Sign(wait));
    let mut native = VisualTestContext::from_window(window.into(), cx);
    for millis in millis {
        let clock = native.executor();
        clock.advance_clock(std::time::Duration::from_millis(*millis));
        native.update(crate::render::refresh_and_draw);
    }
    native.update(|window, _| {
        let quads = window.painted_quads().into_iter();
        let fills = quads.filter_map(|quad| quad.background.as_solid());
        fills.map(|fill| fill.a).fold(0., f32::max)
    })
}

#[gpui_kit::test]
fn a_screens_load_is_seen_whole_as_what_stood_there_goes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let wait = crate::motion::Wait::default();
    let until_a_wait = crate::motion::UNTIL_A_WAIT.duration.as_millis() as u64;
    assert_eq!(how_much_is_seen_after(&[until_a_wait - 1], &wait, cx), 0.);
    assert_eq!(how_much_is_seen_after(&[1], &wait, cx), 1.);
}

#[gpui_kit::test]
fn a_part_sent_to_another_place_goes_on_with_the_wait_of_its_screen(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-waiting-parent";
    const CHILD: &str = "frames-waiting-child";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_drawing_for_test(&network, CHILD, 320, takes_presses());
    let screen = composed_of(filled_by("test:frames-waiting-child/room/one"));
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, screen);
    let (parent, mut native) = opened(cx, &network, PARENT);
    (0..4).for_each(|_| draw_now(&mut native));
    let child = seated(&shown(&parent, &native), &the_first_frame());
    let its_wait_there =
        |room: &str, screen: Option<&crate::motion::Wait>, cx: &mut TestAppContext| {
            parent.update(cx, |seat, cx| {
                if let Some(screen) = screen {
                    seat.waits_anew(screen.clone(), cx);
                }
                let wanted = Wanted {
                    body: true,
                    ..wanted_link(&format!("test:{CHILD}/room/{room}"))
                };
                seat.reconcile_frames(vec![(the_first_frame(), wanted)], cx);
            });
            child.read_with(cx, |seat, _| seat.waits().clone())
        };
    assert!(parent.read_with(&native, |seat, _| seat.has_come()));
    let of_its_own = its_wait_there("two", None, &mut native.cx);
    assert!(!is_seen_after(&[0], &of_its_own, &mut native));
    let screens = crate::motion::Wait::default();
    assert!(!is_seen_after(&[0], &screens, &mut native));
    assert!(is_seen_after(&[210, 100], &screens, &mut native));
    let shared = its_wait_there("three", Some(&screens), &mut native.cx);
    assert!(is_seen_after(&[0], &shared, &mut native), "one wait");
}

#[gpui_kit::test]
fn a_part_whose_view_is_on_its_way_to_a_place_says_so(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-on-their-way-parent";
    const CHILD: &str = "frames-on-their-way-child";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_drawing_for_test(&network, CHILD, 320, takes_presses());
    let screen = composed_of(filled_by("test:frames-on-their-way-child"));
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, screen);
    let (parent, mut native) = opened(cx, &network, PARENT);
    (0..4).for_each(|_| draw_now(&mut native));
    let child = seated(&shown(&parent, &native), &the_first_frame());
    child.update(&mut native, |seat, cx| {
        assert!(seat.loads_in_its_frame().is_none(), "its view is drawn");
        seat.goes_elsewhere(Until::ItHeardWhere, cx);
        assert!(seat.tree_in_its_frame().is_none());
        assert!(seat.loads_in_its_frame().is_some(), "or the frame is empty");
    });
}

#[gpui_kit::test]
fn a_screen_has_come_with_each_view_framed_as_a_part_of_it(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-coming-parent";
    const CHILD: &str = "frames-coming-child";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let screen = composed_of(filled_by("test:frames-coming-child"));
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, screen);
    let (parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    draw_now(&mut native);
    let has_come = |native: &VisualTestContext| parent.read_with(native, |seat, _| seat.has_come());
    assert!(!has_come(&native), "the part of it that loads is white");
    crate::runtime::seat_drawing_for_test(&network, CHILD, 320, takes_presses());
    native.run_until_parked();
    draw_now(&mut native);
    assert!(has_come(&native));
}

#[gpui_kit::test]
fn a_screen_has_come_whatever_a_link_in_it_still_loads(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-coming-with-a-link";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let screen = framing(&["test:frames-linked-never-comes"]);
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, screen);
    let (parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    draw_now(&mut native);
    assert!(parent.read_with(&native, |seat, _| seat.has_come()));
}

#[gpui_kit::test]
fn a_screen_has_come_though_a_part_of_it_is_out_of_sight(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-coming-below";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), PARENT, instance(), cx));
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| gpui_kit::Empty);
    let part = Wanted {
        body: true,
        ..wanted_link("test:frames-below-the-fold")
    };
    parent.update(cx, |seat, cx| {
        seat.set_opener(opener());
        seat.place(window.into(), Some((400., 300.)), true, cx);
        seat.reconcile_frames(vec![(at("a"), part.clone())], cx);
        assert!(!seat.frames.have_come(cx), "nobody knows yet where it is");
        let below = crate::render::FramePlaced {
            path: at("a"),
            body: (400., 300.),
            visible: false,
        };
        seat.frame_placed(&below, cx);
        assert!(seat.frames.have_come(cx));
        seat.reconcile_frames(vec![(at("a"), part)], cx);
        assert!(seat.frames.have_come(cx), "its box is where it was");
    });
}

#[test]
fn a_place_within_the_one_shown_or_around_it_is_no_other_place() {
    let room = "duck://net-1/@org/talk/room/1";
    let message = "duck://net-1/@org/talk/room/1/9";
    let next = "duck://net-1/@org/talk/room/12";
    assert!(!leaves(room, room));
    assert!(!leaves(room, message));
    assert!(!leaves(message, room));
    assert!(leaves(room, next));
    assert!(leaves(next, message));
}

#[gpui_kit::test]
fn what_a_framed_view_offers_search_goes_with_its_frame(cx: &mut TestAppContext) {
    use crate::runtime::acts;
    const CHAIN: &str = "frames-offers-net";
    let network = crate::runtime::Network::new();
    network.bind_for_test(CHAIN);
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), "frames-offers-parent", instance(), cx));
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    reconcile(&parent, &[("a", "test:frames-offers")], cx);
    let framed = seated(&shown(&parent, cx), &at("a")).read_with(cx, |seat, _| seat.instance());
    let star = view_wire::methods::ActOffer {
        key: 1,
        name: "Star".into(),
        ..Default::default()
    };
    acts::offer_for_test(CHAIN, framed, "frames-offers", vec![star]);
    assert_eq!(acts::offered(CHAIN).len(), 1);
    reconcile(&parent, &[], cx);
    assert!(
        acts::offered(CHAIN).is_empty(),
        "an act of a view no pane shows any more was still offered"
    );
}

fn hears_back(mut root: wire::Node, handler: Option<u32>) -> wire::Node {
    if let wire::Node::Container(node) = &mut root {
        node.interactivity = Some(Box::new(wire::Interactivity {
            on_back: handler,
            ..Default::default()
        }));
    }
    root
}

fn as_a_body(mut root: wire::Node) -> wire::Node {
    if let wire::Node::Container(node) = &mut root {
        for child in &mut node.children {
            if let wire::Node::Embed { body, .. } = child {
                *body = true;
            }
        }
    }
    root
}

fn sheet(child: wire::Node) -> wire::Node {
    wire::Node::Sheet {
        id: wire::ElementIdWire::Name("sheet".into()),
        label: Some("Discussion".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: Some(8),
        child: Box::new(child),
        docks_below: None,
    }
}

fn holding(children: Vec<wire::Node>) -> wire::Node {
    let mut root = framing(&[]);
    if let wire::Node::Container(node) = &mut root {
        node.children = children;
    }
    root
}

#[gpui_kit::test]
fn back_goes_to_the_body_in_sight_that_hears_it_and_then_to_its_embedder(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-back-parent";
    const CHILD: &str = "frames-back-child";
    cx.update(gpui_kit::init);
    let preview = framing(&["test:frames-back-child"]);
    let body = as_a_body(preview.clone());
    let under_a_sheet = holding(vec![body.clone(), sheet(framing(&[]))]);
    let in_a_sheet = holding(vec![sheet(body.clone())]);
    let (part, whole) = (Some(2), Some(1));
    let cases = [
        ("both hear it", &body, part, whole, Some(CHILD)),
        ("the body alone does", &body, part, None, Some(CHILD)),
        ("the embedder alone does", &body, None, whole, Some(PARENT)),
        ("neither does", &body, None, None, None),
        (
            "a sheet is over the body",
            &under_a_sheet,
            part,
            whole,
            Some(PARENT),
        ),
        (
            "the body is in the sheet",
            &in_a_sheet,
            part,
            whole,
            Some(CHILD),
        ),
        ("it is a preview", &preview, part, whole, Some(PARENT)),
    ];
    for (case, page, part, whole, lands) in cases {
        let network = crate::runtime::Network::new();
        let part = hears_back(framing(&[]), part);
        let page = hears_back(page.clone(), whole);
        crate::runtime::seat_drawing_for_test(&network, CHILD, 320, part);
        crate::runtime::seat_drawing_for_test(&network, PARENT, 320, page);
        let (parent, mut native) = opened(cx, &network, PARENT);
        draw_now(&mut native);
        let frame = shown(&parent, &native).into_keys().next().expect("a frame");
        let place = |visible: bool, native: &mut VisualTestContext| {
            let placed = crate::render::FramePlaced {
                path: frame.clone(),
                body: (400., 300.),
                visible,
            };
            parent.update(native, |seat, cx| seat.frame_placed(&placed, cx));
        };
        let goes_to = |native: &VisualTestContext| {
            native.read(|cx| {
                let seat = Seat::back_goes_to(&parent, cx)?;
                Some(seat.read(cx).program())
            })
        };
        place(true, &mut native);
        draw_now(&mut native);
        place(true, &mut native);
        assert_eq!(goes_to(&native), lands, "{case}");
        place(false, &mut native);
        let left = whole.map(|_| PARENT);
        assert_eq!(
            goes_to(&native),
            left,
            "{case}, and the body is out of sight"
        );
    }
}

fn framed(
    cx: &mut TestAppContext,
    parent: &'static str,
    child: &'static str,
    root: wire::Node,
) -> (Entity<Seat>, Entity<Seat>) {
    framed_as(cx, (parent, None), child, root)
}

fn framed_as(
    cx: &mut TestAppContext,
    (parent, session): (&'static str, Option<Props>),
    child: &'static str,
    root: wire::Node,
) -> (Entity<Seat>, Entity<Seat>) {
    let network = crate::runtime::Network::new();
    crate::runtime::seat_drawing_for_test(&network, child, 320, root);
    crate::runtime::declare_for_test(&network, child, &[wire::methods::Capability::Live]);
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| gpui_kit::Empty);
    let parent = cx.new(|cx| Seat::on(network.clone(), parent, instance(), cx));
    parent.update(cx, |seat, cx| {
        seat.set_opener(opener());
        if let Some(session) = session {
            seat.set_props(session, cx);
        }
        seat.place(window.into(), Some((400., 300.)), true, cx);
    });
    reconcile(&parent, &[("a", &format!("test:{child}"))], cx);
    in_sight(&parent, cx);
    let frame = seated(&shown(&parent, cx), &at("a"));
    frame.update(cx, |seat, cx| {
        seat.place(window.into(), Some((400., 300.)), true, cx);
        seat.show_in_its_frame(true, cx);
    });
    cx.run_until_parked();
    assert!(frame.read_with(cx, |seat, _| seat.tree().is_some()));
    (parent, frame)
}

fn turns_taken_out_of_sight(cx: &mut TestAppContext, frame: &Entity<Seat>) -> u64 {
    frame.update(cx, |seat, cx| seat.show_in_its_frame(false, cx));
    cx.run_until_parked();
    let before = frame.read_with(cx, |seat, _| seat.turns);
    frame.update(cx, |seat, cx| seat.turn(cx));
    frame.read_with(cx, |seat, _| seat.turns) - before
}

#[gpui_kit::test]
fn a_frame_out_of_sight_takes_no_turn_unless_someone_hears_it(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let silent = wire::Node::empty();
    let (_parent, frame) = framed(cx, "frames-silent-parent", "frames-silent", silent);
    let still = turns_taken_out_of_sight(cx, &frame);
    assert_eq!(still, 0, "nothing in it is seen or heard");
    let voice = wire::Node::Remote {
        id: wire::ElementIdWire::Name("voice".into()),
        style: crate::render::plain_style(),
        track: wire::methods::LiveTrack {
            room: "lobby".into(),
            name: "voice/1".into(),
        },
        media: wire::RemoteMedia::Audio { output: None },
        on_state: None,
    };
    let (_parent, frame) = framed(cx, "frames-heard-parent", "frames-heard", voice);
    let heard = turns_taken_out_of_sight(cx, &frame);
    assert!(heard > 0, "the call in it goes on");
}

#[cfg(all(feature = "call", not(feature = "browser")))]
#[gpui_kit::test]
fn a_frame_in_a_voice_call_goes_on_out_of_sight_and_its_embedder_takes_its_trees_in(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let nothing_placed = wire::Node::empty();
    let (parent, frame) = framed(cx, "frames-call-parent", "frames-call", nothing_placed);
    let follows = |cx: &TestAppContext| parent.read_with(cx, |seat, cx| seat.holds_a_device(cx));
    assert!(!follows(cx));
    let _told = frame.read_with(cx, |seat, _| {
        seat.with_view_for_test(crate::runtime::kernel::voice::call_for_test)
    });
    assert!(follows(cx), "a tree that drops the frame ends its call");
    assert!(turns_taken_out_of_sight(cx, &frame) > 0);
}

#[cfg(all(feature = "call", not(feature = "browser")))]
#[gpui_kit::test]
fn what_goes_on_in_a_frame_goes_on_in_its_embedder_which_tells_each_change_once(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let nothing_placed = wire::Node::empty();
    let (parent, frame) = framed(cx, "frames-on-parent", "frames-on", nothing_placed);
    let told = Rc::new(std::cell::Cell::new(0));
    let counts = told.clone();
    cx.update(|cx| {
        let hears = cx.subscribe(&parent, move |_, turn: &Turn, _| {
            let tells = |intent: &&Intent| matches!(intent, Intent::GoesOn);
            counts.set(counts.get() + turn.0.iter().filter(tells).count());
        });
        hears.detach();
    });
    let goes_on = |cx: &TestAppContext| parent.read_with(cx, |seat, _| seat.goes_on());
    assert_eq!(goes_on(cx), None);
    let (_told, hears) = frame.read_with(cx, |seat, _| {
        seat.with_view_for_test(crate::runtime::kernel::voice::call_that_hears_for_test)
    });
    for (tells, microphone) in [(1, true), (2, false), (3, true)] {
        hears.is(microphone);
        cx.run_until_parked();
        let on = OnNow {
            microphone,
            ..Default::default()
        };
        assert_eq!(goes_on(cx), Some(on));
        assert_eq!(told.get(), tells);
    }
}

#[gpui_kit::test]
fn a_frame_with_a_voice_open_goes_as_its_embedder_drops_it_out_of_sight(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.executor().allow_parking();
    const PARENT: &str = "frames-voice-parent";
    const CHILD: &str = "frames-voice-child";
    cx.update(gpui_kit::init);
    let voice = wire::Node::Remote {
        id: wire::ElementIdWire::Name("voice".into()),
        style: crate::render::plain_style(),
        track: wire::methods::LiveTrack {
            room: "lobby".into(),
            name: "18".into(),
        },
        media: wire::RemoteMedia::Audio { output: None },
        on_state: None,
    };
    crate::runtime::seat_drawing_for_test(&network, CHILD, 320, voice);
    let live = [wire::methods::Capability::Live];
    crate::runtime::declare_for_test(&network, CHILD, &live);
    let trees = [framing(&["test:frames-voice-child"]), framing(&[])];
    let frames = trees.map(|root| wire::Frame {
        root: Some(root),
        ..Default::default()
    });
    crate::runtime::seat_ticking_for_test(&network, PARENT, 320, &frames);
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::on(network.clone(), PARENT, instance(), cx));
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.set_opener(opener());
            seat.place(handle, Some((400., 300.)), true, cx);
        });
        Root {
            seat: seat.clone(),
            _watch: cx.observe(&seat, |_, _, cx| cx.notify()),
        }
    });
    let root = window.root(cx).unwrap();
    let parent = root.read_with(cx, |root, _| root.seat.clone());
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    draw_now(&mut native);
    draw_now(&mut native);
    let holds =
        |native: &VisualTestContext| parent.read_with(native, |seat, cx| seat.holds_a_device(cx));
    assert!(holds(&native), "the frame's voice is open");
    parent.update(&mut native, |seat, cx| {
        let hidden = super::super::Placed {
            hidden: true,
            ..seat.placed()
        };
        seat.set_placed(hidden, cx);
    });
    native.run_until_parked();
    parent.update(&mut native, |seat, cx| {
        seat.with_view_for_test(|view| view.pending.push(wire::Event::Message(1)));
        seat.turn(cx);
    });
    native.run_until_parked();
    assert!(
        shown(&parent, &native).is_empty(),
        "the frame its view dropped was kept"
    );
    assert!(!holds(&native), "and its voice with it");
}

#[test]
fn only_links_notices_failures_and_host_places_pass_up_from_a_frame() {
    let passes = [
        Intent::OpenLink("l".into()),
        Intent::OpenWindow("l".into()),
        Intent::OpenPane("l".into()),
        Intent::OpenCard("c".into()),
        Intent::OpenAside("l".into()),
        Intent::Notified,
        Intent::Failed(ducktape_locale::Phrase::as_is("f")),
    ];
    let stays = [
        Intent::Badge(1),
        Intent::Title("t".into()),
        Intent::Seated,
        Intent::Came,
        Intent::Unfloat,
        Intent::Left(Default::default()),
        Intent::Showing("s".into()),
        Intent::Item(1, "i".into()),
        Intent::OpenHeld(Default::default(), view_wire::methods::LinkPlace::Window),
        Intent::MeasureText(1, Vec::new()),
        Intent::Stopped("s".into()),
    ];
    assert!(passes.iter().all(passes_up_from_a_frame));
    assert!(!stays.iter().any(passes_up_from_a_frame));
}

#[test]
fn a_haptic_passes_up_from_a_frame() {
    let tap = Intent::Haptic(view_wire::methods::Haptic::Tap);
    assert!(passes_up_from_a_frame(&tap));
}

#[gpui_kit::test]
fn a_frame_narrower_than_its_views_window_minimum_tells_the_view_the_frames_width(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    const PARENT: &str = "frames-width-parent";
    const CHILD: &str = "frames-width-child";
    cx.update(gpui_kit::init);
    crate::runtime::seat_for_test(&network, CHILD, 560);
    crate::runtime::seat_drawing_for_test(
        &network,
        PARENT,
        320,
        framing(&["test:frames-width-child"]),
    );
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::on(network.clone(), PARENT, instance(), cx));
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.set_opener(opener());
            seat.place(handle, Some((400., 300.)), true, cx);
        });
        Root {
            seat: seat.clone(),
            _watch: cx.observe(&seat, |_, _, cx| cx.notify()),
        }
    });
    let root = window.root(cx).unwrap();
    let parent = root.read_with(cx, |root, _| root.seat.clone());
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    let path = vec![
        wire::ElementIdWire::Name("root".into()),
        wire::ElementIdWire::Name("frame-0".into()),
    ];
    draw_now(&mut native);
    let child = seated(&shown(&parent, &native), &path);
    draw_now(&mut native);
    let tree = parent
        .read_with(&native, |seat, _| seat.tree())
        .expect("mounted");
    let body = (300., 120.);
    tree.update(&mut native, |_, cx| {
        cx.emit(crate::render::FramePlaced {
            path: path.clone(),
            body,
            visible: true,
        })
    });
    native.run_until_parked();
    let key = child.read_with(&native, |seat, _| (seat.program(), seat.instance()));
    let mounted = network.seats.lock().unwrap()[&key].clone();
    let told = match &mounted.lock().unwrap().slot {
        Slot::Ready(view) => view.viewport_sent,
        _ => None,
    };
    let scale = native.update(|_, cx| crate::session::text_scale(None, cx));
    let frames_width = crate::render::zoom::viewport_in_view_pixels(body.0, body.1, scale);
    assert_eq!(
        told,
        Some(frames_width),
        "a framed view is told its frame's width, not its window minimum"
    );
}

#[gpui_kit::test]
fn a_frame_is_handed_its_given_and_heard_only_through_on_ask(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), "frames-asks", instance(), cx));
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    let heard = Wanted {
        link: "test:frames-a".into(),
        body: false,
        given: b"room".to_vec(),
        on_ask: Some(3),
        on_stopped: None,
        layout: FrameLayout::Flow,
    };
    parent.update(cx, |seat, cx| {
        seat.reconcile_frames(vec![(at("a"), heard)], cx)
    });
    in_sight(&parent, cx);
    let child = seated(&shown(&parent, cx), &at("a"));
    let given = Framing {
        given: b"room".to_vec(),
        hears: true,
        layout: FrameLayout::Flow,
    };
    assert_eq!(child.read_with(cx, |seat, _| seat.framed().clone()), given);
    let of = child.read_with(cx, |seat, _| seat.instance());
    let asked = parent.update(cx, |seat, cx| seat.frames.asked(&at("a"), of, Some(5), cx));
    assert!(
        matches!(asked, Some((3, Some(_)))),
        "an ask of a heard frame reaches its on_ask: {asked:?}"
    );
    reconcile(&parent, &[("a", "test:frames-a")], cx);
    assert_eq!(
        seated(&shown(&parent, cx), &at("a")),
        child,
        "the same link keeps its seat"
    );
    assert!(!child.read_with(cx, |seat, _| seat.framed().hears));
    let asked = parent.update(cx, |seat, cx| seat.frames.asked(&at("a"), of, Some(6), cx));
    assert_eq!(asked, None, "a frame with no on_ask hears no ask");
}

fn ready(seat: &Entity<Seat>, cx: &mut TestAppContext) {
    let view = crate::runtime::kernel::tests::view();
    seat.update(cx, |seat, _| seat.seat_a_view_for_test(view));
}

fn kernel(
    seat: &Entity<Seat>,
    operation: &str,
    id: u64,
    payload: Vec<u8>,
    cx: &mut TestAppContext,
) {
    seat.update(cx, |seat, cx| {
        seat.with_view_for_test(|view| {
            let host = wire::methods::Capability::Host;
            let routed = crate::runtime::kernel::answer(view, host, operation, id, &payload, &None);
            assert!(routed, "{operation} is the kernel's");
        });
        seat.finish_intents_for_test(cx);
    });
}

fn heard_frame(
    network: &std::sync::Arc<crate::runtime::Network>,
    name: &str,
    cx: &mut TestAppContext,
) -> (Entity<Seat>, Entity<Seat>) {
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| {
        Seat::on(
            network.clone(),
            crate::runtime::intern(name),
            instance(),
            cx,
        )
    });
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    let heard = Wanted {
        link: "test:frames-a".into(),
        body: false,
        given: Vec::new(),
        on_ask: Some(3),
        on_stopped: None,
        layout: FrameLayout::Fill,
    };
    parent.update(cx, |seat, cx| {
        seat.reconcile_frames(vec![(at("a"), heard)], cx)
    });
    in_sight(&parent, cx);
    let child = seated(&shown(&parent, cx), &at("a"));
    ready(&child, cx);
    let framing = Framing {
        given: Vec::new(),
        hears: true,
        layout: FrameLayout::Fill,
    };
    child.update(cx, |seat, _| {
        seat.with_view_for_test(|view| view.sync_framed(&framing))
    });
    (parent, child)
}

fn asking() -> Vec<u8> {
    wire::methods::FrameAsk::encode_request(&wire::methods::FrameAsking {
        kind: "thread".into(),
        body: vec![1],
    })
}

fn asked_of(seat: &Entity<Seat>, cx: &mut TestAppContext) -> Vec<Option<u64>> {
    seat.update(cx, |seat, _| {
        seat.with_view_for_test(|view| {
            let told = view.ticked_with.iter().flatten().chain(&view.pending);
            told.filter_map(|event| match event {
                wire::Event::FrameAsked {
                    handler: 3, ask, ..
                } => Some(*ask),
                _ => None,
            })
            .collect()
        })
    })
}

fn reply_of(
    seat: &Entity<Seat>,
    id: u64,
    cx: &mut TestAppContext,
) -> Option<Result<Vec<u8>, String>> {
    seat.update(cx, |seat, _| {
        seat.with_view_for_test(|view| {
            let mut told = view.ticked_with.iter().flatten().chain(&view.pending);
            told.find_map(|event| match event {
                wire::Event::Response { id: at, result, .. } if *at == id => Some(match result {
                    Ok(reply) => Ok(reply.clone()),
                    Err(refusal) => Err(refusal.code.to_string()),
                }),
                _ => None,
            })
        })
    })
}

#[gpui_kit::test]
fn an_ask_crosses_to_the_embedder_and_its_answer_comes_back(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (parent, child) = heard_frame(&network, "frames-cross", cx);
    ready(&parent, cx);
    kernel(&child, "frame_ask", 9, asking(), cx);
    let [Some(asked)] = asked_of(&parent, cx)[..] else {
        panic!("the child's ask reaches its embedder's view under a number");
    };
    let told = wire::methods::FrameTell::encode_request(&wire::methods::FrameAsking {
        kind: "shown".into(),
        body: vec![3],
    });
    kernel(&child, "frame_tell", 10, told, cx);
    assert_eq!(
        asked_of(&parent, cx),
        [Some(asked), None],
        "a notice comes unnumbered"
    );
    let answering = wire::methods::FrameAnswer::encode_request(&wire::methods::FrameAnswering {
        ask: asked,
        body: vec![2],
    });
    kernel(&parent, "frame_answer", 20, answering, cx);
    let answer = reply_of(&child, 9, cx)
        .map(|reply| reply.map(|bytes| wire::methods::FrameAsk::decode_reply(&bytes).unwrap()));
    assert_eq!(
        answer,
        Some(Ok(vec![2])),
        "the embedder's answer is the child's reply"
    );
}

#[gpui_kit::test]
fn an_ask_no_embedder_view_hears_is_refused_unheard(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let (parent, child) = heard_frame(&network, "frames-unheard", cx);
    kernel(&child, "frame_ask", 9, asking(), cx);
    let unheard = Some(Err(wire::methods::refusal::UNHEARD.to_owned()));
    assert_eq!(
        reply_of(&child, 9, cx),
        unheard,
        "an embedder with no view refuses at once"
    );
    ready(&parent, cx);
    kernel(&child, "frame_ask", 10, asking(), cx);
    assert_eq!(
        reply_of(&child, 10, cx),
        None,
        "a seated embedder holds the ask"
    );
    ready(&parent, cx);
    parent.update(cx, |seat, cx| seat.finish_intents_for_test(cx));
    assert_eq!(
        reply_of(&child, 10, cx),
        unheard,
        "an embedder whose view went before answering refuses the ask"
    );
}

fn blank() -> wire::Frame {
    wire::Frame {
        root: Some(wire::Node::empty()),
        ..Default::default()
    }
}

/// `parent` draws `child` in a frame it hears, and `after` once it ticks again.
fn drawn_in_a_frame_it_hears(
    cx: &mut TestAppContext,
    [parent, child]: [&'static str; 2],
    after: Option<wire::Frame>,
) -> (Entity<Seat>, Entity<Seat>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let network = crate::runtime::Network::new();
    crate::runtime::seat_ticking_for_test(&network, child, 320, &[blank()]);
    let mut page = framing(&[&format!("test:{child}")]);
    if let wire::Node::Container(page) = &mut page {
        for frame in &mut page.children {
            if let wire::Node::Embed { on_ask, .. } = frame {
                *on_ask = Some(3);
            }
        }
    }
    let page = wire::Frame {
        root: Some(page),
        ..Default::default()
    };
    let frames: Vec<wire::Frame> = std::iter::once(page).chain(after).collect();
    crate::runtime::seat_ticking_for_test(&network, parent, 320, &frames);
    let (parent, mut native) = opened(cx, &network, parent);
    draw_now(&mut native);
    let path = ["root", "frame-0"].map(|key| wire::ElementIdWire::Name(key.into()));
    let child = seated(&shown(&parent, &native), &path.to_vec());
    draw_now(&mut native);
    (parent, child, native)
}

fn waits_for_an_answer(
    seat: &Entity<Seat>,
    cx: &mut TestAppContext,
) -> impl FnOnce(Result<Vec<u8>, wire::Error>) + use<> {
    seat.update(cx, |seat, _| {
        seat.with_view_for_test(|view| crate::runtime::kernel::asked_for_test(view, 90))
    })
}

#[gpui_kit::test]
fn a_closed_embedder_goes_on_with_its_frame_until_what_that_asked_is_done(cx: &mut TestAppContext) {
    let programs = ["frames-closed-parent", "frames-closed"];
    let (parent, child, mut native) = drawn_in_a_frame_it_hears(cx, programs, None);
    kernel(&child, "frame_ask", 9, asking(), &mut native);
    let [Some(asked)] = asked_of(&parent, &mut native)[..] else {
        panic!("the ask reaches the embedder");
    };
    let sent = waits_for_an_answer(&parent, &mut native);
    parent.update(&mut native, |seat, cx| {
        let _ = seat.hide(cx);
    });
    native.run_until_parked();
    let over = |cx: &TestAppContext| {
        [&parent, &child].map(|seat| seat.read_with(cx, |seat, _| seat.is_over()))
    };
    assert_eq!(
        over(&native),
        [false; 2],
        "the embedder waits for an answer"
    );
    let answering = wire::methods::FrameAnswer::encode_request(&wire::methods::FrameAnswering {
        ask: asked,
        body: vec![2],
    });
    kernel(&parent, "frame_answer", 20, answering, &mut native);
    let answer = reply_of(&child, 9, &mut native)
        .map(|reply| reply.map(|bytes| wire::methods::FrameAsk::decode_reply(&bytes).unwrap()));
    assert_eq!(answer, Some(Ok(vec![2])), "the frame hears its answer");
    native.run_until_parked();
    assert_eq!(
        over(&native),
        [false; 2],
        "the frame ends with its embedder"
    );
    sent(Ok(Vec::new()));
    native.run_until_parked();
    assert_eq!(
        over(&native),
        [true; 2],
        "with nothing left to do, both end"
    );
}

#[gpui_kit::test]
fn a_frame_whose_node_goes_ends_once_its_post_went(cx: &mut TestAppContext) {
    let programs = ["frames-gone-parent", "frames-gone"];
    let (parent, child, mut native) = drawn_in_a_frame_it_hears(cx, programs, Some(blank()));
    let sent = waits_for_an_answer(&child, &mut native);
    parent.update(&mut native, |seat, cx| {
        seat.with_view_for_test(|view| view.pending.push(wire::Event::Message(1)));
        seat.turn(cx);
    });
    draw_now(&mut native);
    assert!(shown(&parent, &native).is_empty(), "it is drawn no more");
    let held = child.downgrade();
    drop(child);
    native.run_until_parked();
    assert!(held.upgrade().is_some(), "its post was let go of");
    sent(Ok(Vec::new()));
    native.run_until_parked();
    assert!(held.upgrade().is_none(), "it is held with nothing to do");
}

fn stopping_frame(
    name: &'static str,
    on_stopped: Option<u32>,
    cx: &mut TestAppContext,
) -> (Entity<Seat>, Entity<Seat>) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), name, instance(), cx));
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    ready(&parent, cx);
    let stops = Wanted {
        body: false,
        link: "test:frames-a".into(),
        given: Vec::new(),
        on_ask: None,
        on_stopped,
        layout: FrameLayout::Fill,
    };
    parent.update(cx, |seat, cx| {
        seat.reconcile_frames(vec![(at("a"), stops)], cx)
    });
    in_sight(&parent, cx);
    let child = seated(&shown(&parent, cx), &at("a"));
    (parent, child)
}

fn stand_in(
    child: &Entity<Seat>,
    standin: super::super::standin::Standin,
    cx: &mut TestAppContext,
) {
    child.update(cx, |seat, cx| seat.show_standin(standin, cx));
    cx.run_until_parked();
}

fn stops_told(parent: &Entity<Seat>, cx: &mut TestAppContext) -> Vec<(u32, String)> {
    parent.update(cx, |seat, _| {
        seat.with_view_for_test(|view| {
            (view.pending.iter())
                .filter_map(|event| match event {
                    wire::Event::FrameStopped { handler, fault } => Some((*handler, fault.clone())),
                    _ => None,
                })
                .collect()
        })
    })
}

#[gpui_kit::test]
fn a_frame_that_stops_tells_its_embedders_on_stopped_once(cx: &mut TestAppContext) {
    use super::super::standin::Standin;
    let (parent, child) = stopping_frame("frames-stops", Some(4), cx);
    let loading = Standin {
        loading: Some(super::super::standin::Step::Opening),
        ..Standin::from(ducktape_locale::Phrase::as_is("loading"))
    };
    stand_in(&child, loading, cx);
    assert!(stops_told(&parent, cx).is_empty(), "a load is no stop");
    stand_in(
        &child,
        Standin::from(ducktape_locale::Phrase::as_is("out of fuel")),
        cx,
    );
    stand_in(
        &child,
        Standin::from(ducktape_locale::Phrase::as_is("trapped")),
        cx,
    );
    assert_eq!(stops_told(&parent, cx), vec![(4, "out of fuel".to_owned())]);
}

#[gpui_kit::test]
fn a_frame_with_no_on_stopped_stops_unheard(cx: &mut TestAppContext) {
    use super::super::standin::Standin;
    let (parent, child) = stopping_frame("frames-stops-unheard", None, cx);
    stand_in(
        &child,
        Standin::from(ducktape_locale::Phrase::as_is("out of fuel")),
        cx,
    );
    assert!(stops_told(&parent, cx).is_empty());
}

/// What the frame in `native` says of its view's load, once that is a wait.
fn load_said(native: &mut VisualTestContext) -> Option<String> {
    use gpui_kit::test::TestWindowExt as _;
    native.run_until_parked();
    native
        .executor()
        .advance_clock(std::time::Duration::from_millis(400));
    native.update(crate::render::refresh_and_draw);
    native.update(|window, _| {
        let stage = window.try_find("view-loading-stage")?;
        stage.label().map(str::to_owned)
    })
}

#[gpui_kit::test]
fn a_frame_says_how_far_its_views_load_has_come(cx: &mut TestAppContext) {
    use super::super::standin::Standin;
    const PARENT: &str = "frames-loads-parent";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let framing = composed_of(filled_by("test:frames-loads-child"));
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, framing);
    let (parent, mut native) = opened(cx, &network, PARENT);
    assert_eq!(
        load_said(&mut native).as_deref(),
        Some("Opening the screen…")
    );
    let child = seated(&shown(&parent, &native), &the_first_frame());
    let half = Slot::Fetching {
        received: 2,
        total: Some(4),
    };
    stand_in(&child, Standin::from(&half), &mut native);
    assert_eq!(
        load_said(&mut native).as_deref(),
        Some("Downloading the screen…")
    );
    stand_in(&child, Standin::from(&Slot::Compiling), &mut native);
    assert_eq!(
        load_said(&mut native).as_deref(),
        Some("Opening the screen…")
    );
    let failed = Standin::from(ducktape_locale::Phrase::as_is("out of fuel"));
    stand_in(&child, failed, &mut native);
    assert_eq!(load_said(&mut native), None, "the load is over");
}

/// A frame that fills its box is full of rows while its view is on its way, as a pane is; one as tall
/// as its view is a line.
#[gpui_kit::test]
fn a_frame_that_fills_its_box_stands_as_rows_while_its_view_loads(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-rows-parent";
    cx.update(gpui_kit::init);
    let shapes = |lays_out: (bool, bool), cx: &mut TestAppContext| {
        let network = crate::runtime::Network::new();
        let mut framing = composed_of(filled_by("test:frames-rows-child"));
        let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut framing else {
            unreachable!()
        };
        let Some(wire::Node::Embed { flows, fits, .. }) = children.first_mut() else {
            unreachable!()
        };
        (*flows, *fits) = lays_out;
        crate::runtime::seat_drawing_for_test(&network, PARENT, 320, framing);
        let (_parent, mut native) = opened(cx, &network, PARENT);
        assert!(load_said(&mut native).is_some(), "{lays_out:?}");
        native.update(|window, _| {
            let words = window
                .painted_words()
                .any(|(words, _)| **words == *"Opening the screen…");
            assert_eq!(words, lays_out == (false, false));
            let quads = window.painted_quads().into_iter();
            let fills = quads.filter_map(|quad| quad.background.as_solid());
            fills.filter(|fill| fill.a > 0.).count()
        })
    };
    let (flows, fits, fills) = ((true, false), (false, true), (false, false));
    assert_eq!(shapes(flows, cx), 1);
    assert_eq!(shapes(fits, cx), 1);
    let rows_in_the_window = (300 - 48) / 40;
    assert!(shapes(fills, cx) >= 2 * rows_in_the_window);
}

fn the_first_frame() -> AuthoredPath {
    vec![
        wire::ElementIdWire::Name("root".into()),
        wire::ElementIdWire::Name("frame-0".into()),
    ]
}

fn page_framing_over_a_row(child: &str) -> wire::Node {
    let mut page = page_framing(child, false);
    let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut page else {
        unreachable!()
    };
    children.push(wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("under".into())),
        style: crate::render::test_style(div().w_full().flex_none().h(px(20.)).style().clone()),
        interactivity: Default::default(),
        children: vec![],
    }));
    page
}

#[gpui_kit::test]
fn a_link_in_the_content_takes_no_height_while_its_view_loads(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    const PARENT: &str = "frames-unfolds-parent";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let page = page_framing_over_a_row("frames-unfolds-child");
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, page);
    let (_parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    assert_eq!(load_said(&mut native), None);
    let bounds = |native: &mut VisualTestContext, name: &str| {
        native.update(|window, _| window.find(crate::render::view_id(name)).bounds())
    };
    let above = bounds(&mut native, "above");
    let under = bounds(&mut native, "under");
    assert!(
        under.top() - above.bottom() <= px(1.),
        "{above:?} {under:?}"
    );
}

/// A chat message a request links is a preview of the chat, whose own screen the messages are.
#[gpui_kit::test]
fn a_frame_within_a_link_in_the_content_says_no_load(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let within = |cx: &mut TestAppContext, framing: wire::Node| {
        const PARENT: &str = "frames-links-parent";
        const CHILD: &str = "frames-links-child";
        let network = crate::runtime::Network::new();
        let its_screen = composed_of(filled_by("test:frames-links-body"));
        crate::runtime::seat_drawing_for_test(&network, CHILD, 320, its_screen);
        crate::runtime::seat_drawing_for_test(&network, PARENT, 320, framing);
        let (_parent, mut native) = opened(cx, &network, PARENT);
        (0..4).for_each(|_| draw_now(&mut native));
        load_said(&mut native)
    };
    let links = || filled_by("test:frames-links-child");
    let said = within(cx, composed_of(links()));
    assert_eq!(said.as_deref(), Some("Opening the screen…"));
    assert_eq!(within(cx, links()), None);
}

#[gpui_kit::test]
fn opening_a_link_moves_the_row_below_only_when_the_message_appears(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for touch in [true, false] {
        crate::contract::testing::touch_first_for_test(touch);
        for layout in [FrameLayout::Flow, FrameLayout::Fit] {
            for route_first in [true, false] {
                for ready in [true, false] {
                    open_message(cx, layout, route_first, ready);
                }
            }
        }
    }
    crate::contract::testing::touch_first_for_test(false);
}

fn open_message(cx: &mut TestAppContext, layout: FrameLayout, route_first: bool, ready: bool) {
    use super::super::first_frame_tests::frames_in_order;
    use crate::render::view_id;
    use gpui_kit::test::TestWindowExt as _;
    const REQUEST: &str = "frames-height-request";
    const CHAT: &str = "frames-height-chat";
    const WORDS: &str = "joined the channel";
    let network = crate::runtime::Network::new();
    let message = || {
        wire::Node::Text(wire::TextNode {
            id: None,
            style: crate::render::plain_style(),
            content: WORDS.into(),
            transform: None,
        })
    };
    let first = if ready {
        message()
    } else {
        wire::Node::empty()
    };
    crate::runtime::seat_drawn_once_for_test(&network, "frames-height-messages", 320, first);
    let full = |root| wire::Frame {
        root: Some(root),
        ..Default::default()
    };
    let ask = |id, kind: &str| wire::Request {
        id,
        kind: kind.into(),
        payload: wire::encode(&()),
    };
    let mut start = full(wire::Node::empty());
    start.requests = vec![ask(1, "host.route"), ask(2, "host.framing")];
    if !route_first {
        start.requests.reverse();
    }
    let mut chat = composed_of(framing(&["test:frames-height-messages"]));
    let wire::Node::Container(node) = &mut chat else {
        unreachable!()
    };
    node.style = crate::render::test_style(div().w_full().flex().flex_col().style().clone());
    let wire::Node::Embed {
        style, flows, fits, ..
    } = &mut node.children[0]
    else {
        unreachable!()
    };
    *style = crate::render::test_style(div().w_full().max_h(px(281.)).style().clone());
    *flows = layout == FrameLayout::Flow;
    *fits = layout == FrameLayout::Fit;
    frames_in_order(&network, CHAT, 320, &[start, full(chat)]);
    crate::runtime::declare_for_test(&network, CHAT, &[wire::methods::Capability::Host]);
    let page = page_framing_over_a_row("frames-height-chat/general/150");
    frames_in_order(&network, REQUEST, 320, &[full(takes_presses()), full(page)]);
    let (parent, mut native) = opened(cx, &network, REQUEST);
    let draws = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = draws.clone();
    let _watch = native.update(|window, cx| {
        parent.update(cx, |_, cx| {
            cx.observe_window_draws(window, move |_, window, _| {
                let Some(above) = window.try_find(view_id("above")) else {
                    return;
                };
                let below = window.find(view_id("under")).bounds().top();
                let height = below - above.bounds().bottom();
                let painted = window.painted_words().any(|(words, _)| **words == *WORDS);
                seen.borrow_mut().push((height, painted));
            })
        })
    });
    assert!(hears_a_press(&parent, &mut native));
    let chat = seated(&shown(&parent, &native), &the_first_frame());
    chat.update(&mut native, |seat, _| {
        seat.with_view_for_test(|view| {
            let heard = |wanted| {
                view.ticked_with[1].iter().any(|event| {
                    matches!(event, wire::Event::Response { id, result: Ok(_), .. } if *id == wanted)
                })
            };
            assert!(heard(1) && heard(2), "the route and framing arrive together");
        });
    });
    if !ready {
        let messages = seated(&shown(&chat, &native), &the_first_frame());
        let tree = messages.read_with(&native, |seat, _| seat.tree()).unwrap();
        tree.update(&mut native, |tree, cx| tree.replace(message(), &[], cx));
    }
    draw_now(&mut native);
    let mut draws = draws.borrow_mut();
    draws.dedup();
    let [(empty, false), (shown, true)] = draws.as_slice() else {
        panic!("{layout:?} route first {route_first} ready {ready}: {draws:?}");
    };
    assert!(*empty <= px(1.) && shown > empty, "{draws:?}");
}

fn stop_said(native: &mut VisualTestContext) -> Option<String> {
    use gpui_kit::test::TestWindowExt as _;
    native.run_until_parked();
    native.update(crate::render::refresh_and_draw);
    native.update(|window, _| {
        let why = window.try_find("view-unavailable")?;
        why.label().map(str::to_owned)
    })
}

#[derive(Debug, PartialEq)]
enum Press {
    On,
    Off,
}

fn retry_drawn(native: &mut VisualTestContext) -> Option<(String, Press)> {
    use gpui_kit::test::TestWindowExt as _;
    native.update(|window, _| {
        let button = window.try_find("view-retry")?;
        let press = match button.disabled() {
            Some(true) => Press::Off,
            Some(false) | None => Press::On,
        };
        Some((button.label()?.to_owned(), press))
    })
}

fn reads(words: &str, press: Press) -> Option<(String, Press)> {
    Some((words.to_owned(), press))
}

#[gpui_kit::test]
fn a_frame_says_why_its_view_stopped_and_stands_still_while_it_is_asked_for_again(
    cx: &mut TestAppContext,
) {
    use super::super::standin::Standin;
    use gpui_kit::test::TestWindowExt as _;
    const PARENT: &str = "frames-stop-parent";
    const WHY: &str = "The computer does not have this screen yet: Try again in a moment.";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let page = page_framing_over_a_row("frames-stop-child");
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, page);
    let (parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    let under = |native: &mut VisualTestContext| {
        native.update(|window, _| window.find(crate::render::view_id("under")).bounds().top())
    };
    assert_eq!(stop_said(&mut native), None, "its view is on its way");
    let on_its_way = under(&mut native);

    let child = seated(&shown(&parent, &native), &the_first_frame());
    let not_held = || Standin::from(&Failure::NotHeld);
    stand_in(&child, not_held(), &mut native);
    assert_eq!(stop_said(&mut native).as_deref(), Some(WHY));
    let stopped = under(&mut native);
    assert!(stopped > on_its_way, "it takes the room its words need");
    assert_eq!(retry_drawn(&mut native), reads("Try again", Press::On));

    stand_in(&child, Standin::from(&Slot::Compiling), &mut native);
    assert_eq!(stop_said(&mut native).as_deref(), Some(WHY));
    assert_eq!(retry_drawn(&mut native), reads("Trying again…", Press::Off));
    assert_eq!(under(&mut native), stopped);
    stand_in(&child, not_held(), &mut native);
    assert_eq!(stop_said(&mut native).as_deref(), Some(WHY));
    assert_eq!(retry_drawn(&mut native), reads("Try again", Press::On));
    assert_eq!(under(&mut native), stopped);

    let key = child.read_with(&native, |seat, _| (seat.program(), seat.instance()));
    let mounted = network.seats.lock().unwrap()[&key].clone();
    native.update(|window, cx| window.click("view-retry", cx));
    super::super::tests::wait_for_seat(&mounted, |seat| matches!(seat.slot, Slot::Failed(..)));
    assert_eq!(
        stop_said(&mut native).as_deref(),
        Some("Couldn't open this yet: It opens by itself once the workspace connects."),
        "the press asked for the view, and here no node answers"
    );
    assert_eq!(retry_drawn(&mut native), None, "nobody has to ask again");
}

#[gpui_kit::test]
fn a_view_that_stops_in_its_frame_is_drawn_no_more_and_its_report_is_read_there(
    cx: &mut TestAppContext,
) {
    use super::super::standin::Standin;
    use gpui_kit::test::TestWindowExt as _;
    const PARENT: &str = "frames-fault-parent";
    const CHILD: &str = "frames-fault-child";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_drawing_for_test(&network, CHILD, 320, takes_presses());
    let framing = filled_by("test:frames-fault-child");
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, framing);
    let (parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    draw_now(&mut native);
    let child = seated(&shown(&parent, &native), &the_first_frame());
    let draws_its_view = |native: &VisualTestContext| {
        child.read_with(native, |seat, _| seat.tree_in_its_frame().is_some())
    };
    assert!(draws_its_view(&native));
    assert_eq!(stop_said(&mut native), None);

    let instance = child.read_with(&native, |seat, _| seat.instance());
    crate::runtime::fault_for_test(&network, CHILD, instance);
    assert_eq!(
        stop_said(&mut native).as_deref(),
        Some("This screen stopped: trapped for the test")
    );
    assert!(!draws_its_view(&native), "what it drew last is dead");

    let offers = |button: &'static str, native: &mut VisualTestContext| {
        native.update(|window, _| window.try_find(button).is_some())
    };
    assert!(offers("view-retry", &mut native));
    assert!(offers("view-report-copy", &mut native));
    assert!(
        !offers("view-report", &mut native),
        "its code says no commit"
    );
    let asking = child.read_with(&native, |seat, _| seat.asking().cloned().unwrap());
    asking.update(&mut native, |asking, cx| asking.may_send("{}".into(), cx));
    draw_now(&mut native);
    native.update(|window, cx| window.click("view-report", cx));
    draw_now(&mut native);
    assert!(
        offers("view-report-cancel", &mut native),
        "the report is read through before it is sent"
    );
    stand_in(&child, Standin::from(&Slot::Loading), &mut native);
    draw_now(&mut native);
    assert_eq!(retry_drawn(&mut native), reads("Trying again…", Press::Off));
    assert!(
        offers("view-report-cancel", &mut native),
        "a load takes no report away"
    );
}

#[gpui_kit::test]
fn a_frame_with_a_view_to_draw_says_no_load(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-loaded-parent";
    const CHILD: &str = "frames-loaded-child";
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_drawing_for_test(&network, CHILD, 320, takes_presses());
    let framing = composed_of(filled_by("test:frames-loaded-child"));
    crate::runtime::seat_drawing_for_test(&network, PARENT, 320, framing);
    let (_parent, mut native) = opened(cx, &network, PARENT);
    draw_now(&mut native);
    assert_eq!(load_said(&mut native), None);
}

fn whole_list_asking_its_end(follows_tail: bool) -> wire::Node {
    let rows: Vec<wire::Node> = (0..20u64)
        .map(|key| {
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(wire::ElementIdWire::Integer(key)),
                style: crate::render::test_style(div().w_full().h(px(40.)).style().clone()),
                interactivity: Default::default(),
                children: vec![],
            })
        })
        .collect();
    let list = wire::Node::List {
        id: wire::ElementIdWire::Name("messages".into()),
        path: vec![
            wire::ElementIdWire::Name("pane".into()),
            wire::ElementIdWire::Name("messages".into()),
        ],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Top,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Infer,
        following_tail: follows_tail,
        revision: 1,
        commands: vec![wire::ListCommand::ScrollToEnd],
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().w_full().style().clone()),
        interactivity: Default::default(),
        children: rows,
    };
    let composer = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("composer".into())),
        style: crate::render::test_style(div().w_full().flex_none().h(px(60.)).style().clone()),
        interactivity: Default::default(),
        children: vec![],
    });
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("pane".into())),
        style: crate::render::test_style(div().w_full().flex().flex_col().style().clone()),
        interactivity: Default::default(),
        children: vec![list, composer],
    })
}

fn page_framing(child: &str, flows: bool) -> wire::Node {
    let mut page = div().size_full().flex().flex_col();
    page.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let above = div().w_full().flex_none().h(px(100.)).style().clone();
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("root".into())),
        style: crate::render::test_style(page.style().clone()),
        interactivity: Default::default(),
        children: vec![
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(wire::ElementIdWire::Name("above".into())),
                style: crate::render::test_style(above),
                interactivity: Default::default(),
                children: vec![],
            }),
            wire::Node::Embed {
                id: wire::ElementIdWire::Name("frame-0".into()),
                link: format!("test:{child}"),
                shares_layer: false,
                style: crate::render::test_style(div().w_full().style().clone()),
                given: Vec::new(),
                on_ask: None,
                on_stopped: None,
                flows,
                retired_lend: false,
                fits: false,
                body: false,
            },
        ],
    })
}

fn page_scrolled_once_its_frame_asks_its_end(
    cx: &mut TestAppContext,
    (parent, child): (&'static str, &'static str),
    (flows, follows_tail): (bool, bool),
) -> Option<f32> {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    crate::runtime::seat_drawing_for_test(
        &network,
        child,
        320,
        whole_list_asking_its_end(follows_tail),
    );
    crate::runtime::seat_drawing_for_test(&network, parent, 320, page_framing(child, flows));
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::on(network.clone(), parent, instance(), cx));
        let handle = window.window_handle();
        seat.update(cx, |seat, cx| {
            seat.set_opener(opener());
            seat.place(handle, Some((400., 300.)), true, cx);
        });
        Root {
            seat: seat.clone(),
            _watch: cx.observe(&seat, |_, _, cx| cx.notify()),
        }
    });
    let root = window.root(cx).unwrap();
    let page = root.read_with(cx, |root, _| root.seat.clone());
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    let frame = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        native.run_until_parked();
    };
    frame(&mut native);
    frame(&mut native);
    frame(&mut native);
    frame(&mut native);
    let tree = page
        .read_with(&native, |seat, _| seat.tree())
        .expect("the page's tree");
    tree.read_with(&native, |tree, _| tree.scrolled_for_test(&at("root")))
}

#[gpui_kit::test]
fn a_post_in_a_flowing_frame_takes_the_page_to_its_end_past_the_composer(cx: &mut TestAppContext) {
    let pair = ("frames-page-flowing", "frames-talk-flowing");
    assert_eq!(
        page_scrolled_once_its_frame_asks_its_end(cx, pair, (true, true)),
        Some(-660.),
        "the page owns the scroll and goes to its end, under the composer that follows the list"
    );
}

#[gpui_kit::test]
fn a_flowing_frame_list_that_follows_no_tail_shows_its_last_row_by_the_least_move(
    cx: &mut TestAppContext,
) {
    let pair = ("frames-page-row", "frames-talk-row");
    assert_eq!(
        page_scrolled_once_its_frame_asks_its_end(cx, pair, (true, false)),
        Some(-600.),
        "the last row comes into sight and what follows it stays below"
    );
}

#[gpui_kit::test]
fn a_pane_frame_keeps_its_reveals_to_itself(cx: &mut TestAppContext) {
    let pair = ("frames-page-pane", "frames-talk-pane");
    assert_eq!(
        page_scrolled_once_its_frame_asks_its_end(cx, pair, (false, true)),
        Some(0.),
        "a frame that is a pane owns its scroll: the page around it stays"
    );
}

#[gpui_kit::test]
fn a_frame_hides_its_web_while_its_embedder_is_covered_or_not_drawn_and_one_seated_then_starts_hidden(
    cx: &mut TestAppContext,
) {
    let network = crate::runtime::Network::new();
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::on(network.clone(), "frames-web-parent", instance(), cx));
    parent.update(cx, |seat, _| seat.set_opener(opener()));
    reconcile(&parent, &[("a", "test:frames-web-a")], cx);
    let first = seated(&shown(&parent, cx), &at("a"));
    assert!(
        !covered(&first, cx),
        "a frame of a pane in sight shows its web"
    );
    parent.update(cx, |seat, cx| seat.set_web_covered(true, cx));
    assert!(
        covered(&first, cx),
        "its embedder covered, the frame's web hides"
    );
    parent.update(cx, |seat, cx| seat.set_web_covered(false, cx));
    assert!(
        !covered(&first, cx),
        "its embedder uncovered, it shows again"
    );
    let not_drawn = super::super::Placed {
        hidden: true,
        ..Default::default()
    };
    parent.update(cx, |seat, cx| seat.set_placed(not_drawn, cx));
    assert!(
        covered(&first, cx),
        "its embedder not drawn, the frame's web hides"
    );
    reconcile(
        &parent,
        &[("a", "test:frames-web-a"), ("b", "test:frames-web-b")],
        cx,
    );
    let late = seated(&shown(&parent, cx), &at("b"));
    assert!(
        covered(&late, cx),
        "a frame seated while its embedder is not drawn starts hidden"
    );
    parent.update(cx, |seat, cx| seat.set_placed(Default::default(), cx));
    assert!(
        !covered(&first, cx),
        "drawn again, every frame shows its web"
    );
    assert!(!covered(&late, cx), "the late one too");
}

fn covered(seat: &Entity<Seat>, cx: &TestAppContext) -> bool {
    seat.read_with(cx, |seat, _| seat.web_covered())
}

#[test]
fn an_embed_that_fits_is_laid_out_to_fit_and_one_that_also_flows_flows() {
    let embed = |flows: bool, fits: bool| wire::Node::Embed {
        shares_layer: false,
        id: wire::ElementIdWire::Name("frame".into()),
        link: "test:frames-a".into(),
        style: crate::render::plain_style(),
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows,
        retired_lend: false,
        fits,
        body: false,
    };
    let laid_out = |flows: bool, fits: bool| -> Vec<FrameLayout> {
        (wanted(&crate::render::ViewTree::new(embed(flows, fits))).into_iter())
            .map(|(_, wanted)| wanted.framing().layout)
            .collect()
    };
    assert_eq!(laid_out(false, true), [FrameLayout::Fit]);
    assert_eq!(laid_out(true, true), [FrameLayout::Flow]);
    assert_eq!(laid_out(true, false), [FrameLayout::Flow]);
    assert_eq!(laid_out(false, false), [FrameLayout::Fill]);
}
