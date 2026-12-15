//! A block's comments drawn from the trees pages-view and conversations-view send (`view_wire::trees`):
//! the frame shows in its bubble before anything is seated in it, and seated it stands at what it holds.
//! Each view draws its kept tree once and has nothing new for any input after, as a view holding no more does.
use super::*;
use crate::runtime::{Framed, Network, Seat, seat_drawn_once_for_test};
use gpui_kit::{AnyView, TestAppContext, VisualTestContext};

const BUBBLE: &str = "pages-bubble-5-drawn";
const BUBBLE_MOST: f32 = 440.;

fn kept(name: &str) -> wire::Node {
    let mut frame = view_wire::trees::tree(name).unwrap_or_else(|error| panic!("{error}"));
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
    native.update(crate::render::draw_frame);
    native.run_until_parked();
}

fn drawn_height(tree: &Entity<ViewTree>, sensor: &str, native: &mut VisualTestContext) -> f32 {
    let told = tree.read_with(native, |tree, _| {
        (tree.sensors.iter())
            .find(|(path, _)| path.last().and_then(|id| id.name()) == Some(sensor))
            .and_then(|(_, sensed)| sensed.told)
    });
    f32::from(
        told.unwrap_or_else(|| panic!("{sensor} is drawn"))
            .size
            .height,
    )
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
        tree.set_frames(HashMap::from([(frame, Framed::Asleep)]), cx)
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    draw(&mut native);
    let height = drawn_height(&tree, BUBBLE, &mut native);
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

fn bubble_seating(conversation: &'static str, cx: &mut TestAppContext) -> (Framed, f32) {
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
    (framed, drawn_height(&tree, BUBBLE, &mut native))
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
    let (framed, bubble) = bubble_seating("conversation-fitting", cx);
    assert!(
        matches!(framed, Framed::Seated(_)),
        "the comments are seated: {framed:?}"
    );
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
    let (framed, bubble) = bubble_seating("conversation-fitting-long", cx);
    assert!(
        matches!(framed, Framed::Seated(_)),
        "the comments are seated: {framed:?}"
    );
    assert_eq!(
        bubble, BUBBLE_MOST,
        "thirty comments hold more than the bubble's most, which it stands at"
    );
}
