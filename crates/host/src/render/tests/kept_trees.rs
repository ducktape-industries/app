//! A block's comments drawn from trees pages-view and conversations-view send, kept in `trees/`:
//! the frame shows in its bubble before anything is seated in it, and seated it stands at what it holds.
//! Each view draws its kept tree once and has nothing new for any input after, as a view holding no more does.
use super::*;
use crate::runtime::{Framed, Network, Seat, seat_drawn_once_for_test};
use gpui_kit::{AnyView, TestAppContext, VisualTestContext};

const BUBBLE: &str = "pages-bubble-5-drawn";
const FRAME_MOST: f32 = 440.;
const BUBBLE_BORDER: f32 = 1.;
const BUBBLE_MOST: f32 = FRAME_MOST + 2. * BUBBLE_BORDER;

const KEPT: [(&str, &str); 3] = [
    (
        "pages-comments-open",
        include_str!("trees/pages-comments-open.json"),
    ),
    (
        "conversation-fitting",
        include_str!("trees/conversation-fitting.json"),
    ),
    (
        "conversation-fitting-long",
        include_str!("trees/conversation-fitting-long.json"),
    ),
];

fn kept(name: &str) -> wire::Node {
    let (_, json) = KEPT
        .iter()
        .find(|(kept, _)| *kept == name)
        .expect("a tree kept beside this file");
    let mut frame: wire::Frame = serde_json::from_str(json).expect("a kept frame");
    let mut styles = wire::Styles::default();
    wire::sanitize(&mut frame, &mut styles).expect("the host takes a kept tree");
    let mut root = frame.root.expect("a kept tree holds a root");
    root.for_each_mut(&mut |node| {
        node.styles_mut(&mut |id| *id = crate::render::test_style(&styles[*id]))
    });
    root
}

fn comments_frame(page: &wire::Node) -> AuthoredPath {
    let mut frames = Vec::new();
    crate::render::walk_authored_paths(page, None, &mut Vec::new(), &mut |node, path| {
        if matches!(node, wire::Node::Embed { .. }) {
            frames.push(path.clone());
        }
    });
    let [frame] =
        <[AuthoredPath; 1]>::try_from(frames).expect("the page frames its comments alone");
    frame
}

fn draw(native: &mut VisualTestContext) {
    native.run_until_parked();
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        window.simulate_next_frame(cx);
    });
    native.run_until_parked();
}

fn bubble_bounds(tree: &Entity<ViewTree>, native: &VisualTestContext) -> Bounds<Pixels> {
    let told = tree.read_with(native, |tree, _| {
        (tree.sensors.iter())
            .find(|(path, _)| path.last().and_then(|id| id.name()) == Some(BUBBLE))
            .and_then(|(_, sensed)| sensed.told)
    });
    told.expect("the bubble is drawn")
}

fn bubble_holding_nothing_yet(cx: &mut TestAppContext) -> (Option<bool>, f32) {
    let page = kept("pages-comments-open");
    let frame = comments_frame(&page);
    let window = cx.open_window(size(px(2000.), px(1000.)), |_, _| ViewTree::new(page));
    let tree = window.root(cx).unwrap();
    let shows = Rc::new(RefCell::new(None));
    let told = shows.clone();
    let _placed = cx.update(|cx| {
        cx.subscribe(&tree, move |_, placed: &FramePlaced, _| {
            *told.borrow_mut() = Some(placed.visible)
        })
    });
    tree.update(cx, |tree, cx| {
        tree.set_frames(
            HashMap::from([(frame, Framed::Asleep { shows_load: false })]),
            cx,
        )
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    draw(&mut native);
    let height = f32::from(bubble_bounds(&tree, &native).size.height);
    let shows = *shows.borrow();
    (shows, height)
}

struct Desk {
    page: Entity<Seat>,
    _watch: Subscription,
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.page.read(cx).tree().map(|tree| {
                AnyView::from(tree).cached(gpui_kit::StyleRefinement::default().size_full())
            }))
    }
}

fn bubble_seating(
    conversation: &'static str,
    cx: &mut TestAppContext,
) -> (Entity<ViewTree>, Entity<ViewTree>, VisualTestContext) {
    let network = Network::new();
    let program: &'static str = match conversation {
        "conversation-fitting" => "kept-conversation",
        _ => "kept-conversation-long",
    };
    seat_drawn_once_for_test(&network, program, 0, kept(conversation));
    seat_drawn_once_for_test(&network, "kept-pages", 0, kept("pages-comments-open"));
    let window = cx.open_window(size(px(2000.), px(1000.)), |window, cx| {
        let page = cx.new(|cx| Seat::on(network, "kept-pages", 1 << 46, cx));
        page.update(cx, |page, cx| {
            page.set_opener(Rc::new(move |_, _| Some((program, None))));
            page.place(window.window_handle(), Some((2000., 1000.)), true, cx);
        });
        Desk {
            _watch: cx.observe(&page, |_, _, cx| cx.notify()),
            page,
        }
    });
    let page = window.read_with(cx, |desk, _| desk.page.clone()).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    draw(&mut native);
    draw(&mut native);
    draw(&mut native);
    let (framed, tree) = native.update(|_, cx| {
        let page = page.read(cx);
        let framed = page.frames_shown().into_values().next();
        (framed.expect("the page frames its comments"), page.tree())
    });
    let tree = tree.expect("the page is drawn");
    let Framed::Seated(seat) = framed else {
        panic!("the comments are not seated: {framed:?}")
    };
    let inner = seat.read_with(&native, |seat, _| seat.tree().unwrap());
    (tree, inner, native)
}

#[gpui_kit::test]
fn scrolling_to_the_composer_keeps_the_visible_conversation_active(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, inner, mut native) = bubble_seating("conversation-fitting-long", cx);
    let bounds = bubble_bounds(&tree, &native);
    let (placed, _sub) = super::embedded::told(&tree, &mut native.cx);
    let field_center = |native: &VisualTestContext| {
        inner.read_with(native, |tree, cx| {
            let field = tree.fields.values().next().unwrap();
            let crate::render::inputs::Engine::Area(state) = &field.engine else {
                panic!()
            };
            state.read(cx).input_bounds().center()
        })
    };
    let shift = bounds.center().y - field_center(&native).y;
    super::embedded::wheel(&mut native, bounds.center(), f32::from(shift));
    draw(&mut native);
    assert_eq!(bounds, bubble_bounds(&tree, &native));
    let at = field_center(&native);
    assert!(
        bounds.contains(&at),
        "{bounds:?} field at {at:?} after {shift:?}"
    );
    native.simulate_click(at, gpui_kit::Modifiers::none());
    draw(&mut native);
    native.simulate_input("ㅁㄴㄷㄹㅁㅈㄹ");
    draw(&mut native);
    assert_eq!(
        super::embedded::typed_in(&inner, &mut native),
        "ㅁㄴㄷㄹㅁㅈㄹ"
    );
    assert!(
        placed.borrow().iter().all(|event| event.visible),
        "typing into a visible field must not wait on its frame coming back into sight"
    );
}

#[gpui_kit::test]
fn a_blocks_comments_frame_holding_nothing_yet_shows_inside_its_bubble(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (shows, _) = bubble_holding_nothing_yet(cx);
    assert_eq!(
        shows,
        Some(true),
        "the frame is told it shows, though its bubble clips at its border and the view's style lets it shrink to nothing, so it is seated"
    );
}

#[gpui_kit::test]
fn a_blocks_short_comments_seat_their_conversation_and_stand_at_what_it_holds(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (_, head_alone) = bubble_holding_nothing_yet(cx);
    let (tree, _, native) = bubble_seating("conversation-fitting", cx);
    let bubble = f32::from(bubble_bounds(&tree, &native).size.height);
    assert!(
        bubble > head_alone,
        "the conversation stands under the head: {bubble} over {head_alone}"
    );
    assert!(
        bubble < BUBBLE_MOST,
        "three comments and the composer stand at what they hold, short of the most: {bubble}"
    );
}

#[gpui_kit::test]
fn a_blocks_long_comments_stand_at_their_bubbles_most(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, _, native) = bubble_seating("conversation-fitting-long", cx);
    let bubble = f32::from(bubble_bounds(&tree, &native).size.height);
    assert_eq!(
        bubble, BUBBLE_MOST,
        "thirty comments hold more than the bubble's most, which it stands at"
    );
}
