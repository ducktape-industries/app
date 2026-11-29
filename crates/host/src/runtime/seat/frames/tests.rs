use super::super::*;
use super::*;
use gpui_kit::{
    IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, div,
    px, size,
};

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
            id: wire::ElementIdWire::Name(format!("frame-{at}").into()),
            link: (*link).into(),
            style: crate::render::plain_style(),
        })
        .collect();
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("root".into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children,
    })
}

fn seated(shown: &HashMap<AuthoredPath, Framed>, path: &AuthoredPath) -> Entity<Seat> {
    match shown.get(path) {
        Some(Framed::Seated(seat)) => seat.clone(),
        other => panic!("no seat at {path:?}: {other:?}"),
    }
}

fn reconcile(seat: &Entity<Seat>, wanted: &[(&str, &str)], cx: &mut TestAppContext) {
    let wanted = (wanted.iter())
        .map(|(key, link)| (at(key), (*link).to_owned()))
        .collect();
    seat.update(cx, |seat, cx| seat.reconcile_frames(wanted, cx));
}

fn shown(seat: &Entity<Seat>, cx: &TestAppContext) -> HashMap<AuthoredPath, Framed> {
    seat.read_with(cx, |seat, _| seat.frames_shown())
}

#[gpui_kit::test]
fn a_frame_keeps_its_seat_by_path_routes_within_its_view_and_reseats_for_another(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::new("frames-parent", instance(), cx));
    parent.update(cx, |seat, _| seat.set_opener(opener()));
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
fn a_link_no_view_opens_and_a_frame_past_the_deepest_are_cards(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let parent = cx.new(|cx| Seat::new("frames-cards", instance(), cx));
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
    let deepest = cx.new(|cx| Seat::new("frames-deepest", instance(), cx));
    deepest.update(cx, |seat, _| {
        seat.sit_in_a_frame(Some(opener()), MOST_NESTED)
    });
    reconcile(&deepest, &[("a", "test:frames-a")], cx);
    assert_eq!(
        shown(&deepest, cx).get(&at("a")),
        Some(&Framed::Card("test:frames-a".into())),
        "no frame opens deeper than the deepest"
    );
    let nested = cx.new(|cx| Seat::new("frames-nested", instance(), cx));
    nested.update(cx, |seat, _| {
        seat.sit_in_a_frame(Some(opener()), MOST_NESTED - 1)
    });
    reconcile(&nested, &[("a", "test:frames-a")], cx);
    let inner = seated(&shown(&nested, cx), &at("a"));
    inner.update(cx, |seat, cx| {
        seat.reconcile_frames(vec![(at("b"), "test:frames-b".into())], cx)
    });
    assert_eq!(
        shown(&inner, cx).get(&at("b")),
        Some(&Framed::Card("test:frames-b".into())),
        "a frame's own frames count one deeper"
    );
}

struct Blank;

impl Render for Blank {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div()
    }
}

#[gpui_kit::test]
fn a_frame_inside_a_frame_out_of_sight_is_out_of_sight_with_it(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let window: gpui_kit::AnyWindowHandle = cx
        .open_window(size(px(400.), px(300.)), |_, _| Blank)
        .into();
    let top = cx.new(|cx| Seat::new("frames-nest-top", instance(), cx));
    top.update(cx, |seat, cx| {
        seat.set_opener(opener());
        seat.place(window, Some((400., 300.)), true, cx);
    });
    reconcile(&top, &[("a", "test:frames-nest-middle")], cx);
    let middle = seated(&shown(&top, cx), &at("a"));
    middle.update(cx, |seat, cx| {
        seat.reconcile_frames(vec![(at("b"), "test:frames-nest-leaf".into())], cx)
    });
    let leaf = seated(&shown(&middle, cx), &at("b"));
    let place = |seat: &Entity<Seat>, key: &str, visible: bool, cx: &mut TestAppContext| {
        let placed = crate::render::FramePlaced {
            path: at(key),
            body: (400., 120.),
            visible,
        };
        seat.update(cx, |seat, cx| {
            let in_sight = seat.in_frame != Some(false);
            seat.frames.place(&placed, window, true, in_sight, cx)
        });
    };
    let in_frame =
        |seat: &Entity<Seat>, cx: &TestAppContext| seat.read_with(cx, |seat, _| seat.in_frame);
    place(&top, "a", true, cx);
    place(&middle, "b", true, cx);
    assert_eq!(in_frame(&leaf, cx), Some(true));
    place(&top, "a", false, cx);
    assert_eq!(in_frame(&middle, cx), Some(false));
    assert_eq!(
        in_frame(&leaf, cx),
        Some(false),
        "a frame inside a frame out of sight is out of sight"
    );
    place(&top, "a", true, cx);
    assert_eq!(in_frame(&leaf, cx), Some(true), "and back in sight with it");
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

#[gpui_kit::test]
fn a_frame_out_of_sight_keeps_its_seat_and_turns_only_once_it_shows(cx: &mut TestAppContext) {
    const PARENT: &str = "frames-sight-parent";
    const CHILD: &str = "frames-sight-child";
    cx.update(gpui_kit::init);
    crate::runtime::seat_for_test(CHILD, 320);
    crate::runtime::seat_drawing_for_test(PARENT, 320, framing(&["test:frames-sight-child"]));
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seat = cx.new(|cx| Seat::new(PARENT, instance(), cx));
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
    let child = seated(&shown(&parent, &native), &path);
    let turns = |native: &VisualTestContext| child.read_with(native, |seat, _| seat.turns);
    draw_now(&mut native);
    let shown_at = turns(&native);
    assert!(shown_at > 0, "a frame drawn in sight turns");
    let tree = parent
        .read_with(&native, |seat, _| seat.tree())
        .expect("mounted");
    let placed = |visible| crate::render::FramePlaced {
        path: path.clone(),
        body: (400., 300.),
        visible,
    };
    tree.update(&mut native, |_, cx| cx.emit(placed(false)));
    native.run_until_parked();
    child.update(&mut native, |seat, cx| seat.set_props(vec![7], cx));
    native.run_until_parked();
    assert_eq!(turns(&native), shown_at, "out of sight, the frame waits");
    assert_eq!(
        seated(&shown(&parent, &native), &path),
        child,
        "and keeps its seat"
    );
    tree.update(&mut native, |_, cx| cx.emit(placed(true)));
    native.run_until_parked();
    assert!(turns(&native) > shown_at, "back in sight, it turns");
}

#[test]
fn only_links_notices_and_host_places_pass_up_from_a_frame() {
    let passes = [
        Intent::OpenLink("l".into()),
        Intent::OpenWindow("l".into()),
        Intent::OpenPaneBehind("l".into()),
        Intent::OpenPaneInFront("l".into()),
        Intent::OpenArtifact("l".into()),
        Intent::Notified,
    ];
    let stays = [
        Intent::Badge(1),
        Intent::Title("t".into()),
        Intent::Seated,
        Intent::Unfloat,
        Intent::Showing("s".into()),
        Intent::Item(1, "i".into()),
    ];
    assert!(passes.iter().all(passes_up_from_a_frame));
    assert!(!stays.iter().any(passes_up_from_a_frame));
}
