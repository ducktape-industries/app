//! A node that heard a key go down hears it come up, once, whatever takes
//! the keyboard from it first: the window going to the back, or focus
//! moving to another element or another pane.

use super::*;
use gpui_kit::{KeyUpEvent, PlatformInput, VisualTestContext};

const DOWN: u32 = 1;
const UP: u32 = 2;

fn board(up: u32) -> wire::Node {
    let mut node = container_with_style("board", div().w(px(60.)).h(px(40.)).style().clone(), []);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_key_down = Some(DOWN);
        interactivity.on_key_up = Some(up);
    }
    node
}

fn screen(up: u32) -> wire::Node {
    container_with_style(
        "screen",
        div().size_full().flex().style().clone(),
        [board(up), button("other", "Other")],
    )
}

fn came_up(events: &RefCell<Vec<wire::Event>>, handler: u32) -> Vec<String> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::KeyUp {
                handler: heard,
                event,
                ..
            } if *heard == handler => Some(event.clone().into_gpui().keystroke.key),
            _ => None,
        })
        .collect()
}

fn focus(tree: &Entity<ViewTree>, target: &[&str], native: &mut VisualTestContext) {
    let target = target.iter().map(|key| named_id(key)).collect();
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
        })
        .unwrap();
        crate::render::draw_frame(window, cx);
    });
}

fn activate(native: &mut VisualTestContext) {
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    native.update(|window, cx| {
        assert!(window.is_window_active());
        crate::render::draw_frame(window, cx);
    });
}

fn press(native: &mut VisualTestContext, key: &'static str) {
    native.update(|window, cx| {
        window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
    });
}

fn release(native: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    native.update(|window, cx| {
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    });
}

#[gpui_kit::test]
fn a_held_key_comes_up_when_the_window_goes_to_the_back(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(board(UP)));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    activate(&mut native);
    focus(&tree, &["board"], &mut native);
    press(&mut native, "a");
    release(&mut native, "a");
    press(&mut native, "left");
    assert_eq!(came_up(&events, UP), ["a"], "a key let go comes up once");
    native.deactivate_window();
    native.update(crate::render::draw_frame);
    assert_eq!(
        came_up(&events, UP),
        ["a", "left"],
        "the held key comes up as the window goes to the back"
    );
    activate(&mut native);
    native.deactivate_window();
    native.update(crate::render::draw_frame);
    assert_eq!(came_up(&events, UP), ["a", "left"], "and only once");
}

#[gpui_kit::test]
fn a_held_key_comes_up_once_when_its_tree_is_let_go(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(board(UP)));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    activate(&mut native);
    focus(&tree, &["board"], &mut native);
    press(&mut native, "left");
    let released = native.update(|_, cx| tree.update(cx, |tree, _| tree.release_held_keys()));
    assert_eq!(
        came_up(&RefCell::new(released), UP),
        ["left"],
        "the tree let go hands back the held key's KeyUp"
    );
    native.deactivate_window();
    native.update(crate::render::draw_frame);
    assert_eq!(
        came_up(&events, UP),
        Vec::<String>::new(),
        "and owes it no more"
    );
}

#[gpui_kit::test]
fn keys_held_together_come_up_at_one_moment_when_the_window_goes_to_the_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(board(UP)));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    activate(&mut native);
    focus(&tree, &["board"], &mut native);
    press(&mut native, "left");
    press(&mut native, "up");
    let before = crate::render::host_clock_micros(rt::time::Instant::now());
    native.deactivate_window();
    native.update(crate::render::draw_frame);
    let after = crate::render::host_clock_micros(rt::time::Instant::now());
    let lifted: Vec<(String, u64)> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::KeyUp {
                handler: UP, event, ..
            } => Some((event.clone().into_gpui().keystroke.key, event.at_micros)),
            _ => None,
        })
        .collect();
    let [(first, at), (second, also_at)] = lifted.as_slice() else {
        panic!("both held keys come up: {lifted:?}")
    };
    let mut keys = [first.as_str(), second.as_str()];
    keys.sort();
    assert_eq!(keys, ["left", "up"]);
    assert_eq!(at, also_at, "one moment for every key the window let go");
    assert!((before..=after).contains(at), "{before} <= {at} <= {after}");
}

struct Watch {
    _to_back: Subscription,
}

#[gpui_kit::test]
fn a_held_key_comes_up_as_the_window_goes_to_the_back_not_at_a_frame(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(board(UP)));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    activate(&mut native);
    focus(&tree, &["board"], &mut native);
    press(&mut native, "left");
    let held = Rc::new(std::cell::Cell::new(None));
    let _watch = native.update(|window, cx| {
        let (tree, held) = (tree.clone(), held.clone());
        cx.new(|cx| {
            let to_back = cx.observe_window_activation(window, move |_, window, cx| {
                if !window.is_window_active() {
                    held.set(Some(tree.read(cx).held_keys.len()));
                }
            });
            Watch { _to_back: to_back }
        })
    });
    native.deactivate_window();
    assert_eq!(
        held.get(),
        Some(0),
        "nothing is held as the window goes to the back"
    );
    assert_eq!(came_up(&events, UP), ["left"], "the board heard it once");
}

#[gpui_kit::test]
fn a_held_key_comes_up_when_focus_moves_to_another_element(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(200.), px(80.)), |_, _| ViewTree::new(screen(UP)));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    activate(&mut native);
    focus(&tree, &["screen", "board"], &mut native);
    press(&mut native, "left");
    focus(&tree, &["screen", "other"], &mut native);
    assert_eq!(came_up(&events, UP), ["left"], "focus left the board");
    release(&mut native, "left");
    assert_eq!(came_up(&events, UP), ["left"], "and only once");
}

#[gpui_kit::test]
fn a_held_key_comes_up_on_the_handler_the_node_has_now(cx: &mut gpui_kit::TestAppContext) {
    const RENUMBERED: u32 = 7;
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(200.), px(80.)), |_, _| ViewTree::new(screen(UP)));
    let tree = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    activate(&mut native);
    focus(&tree, &["screen", "board"], &mut native);
    press(&mut native, "left");
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(screen(RENUMBERED), &[], cx));
        crate::render::draw_frame(window, cx);
    });
    focus(&tree, &["screen", "other"], &mut native);
    assert_eq!(came_up(&events, UP), Vec::<String>::new());
    assert_eq!(came_up(&events, RENUMBERED), ["left"]);
}

struct Panes {
    left: Entity<ViewTree>,
    right: Entity<ViewTree>,
}

impl Render for Panes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .child(self.left.clone())
            .child(self.right.clone())
    }
}

#[gpui_kit::test]
fn a_held_key_comes_up_when_focus_moves_to_another_pane(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(240.), px(80.)), |_, cx| Panes {
        left: cx.new(|_| ViewTree::new(board(UP))),
        right: cx.new(|_| ViewTree::new(button("other", "Other"))),
    });
    let (left, right) = window
        .root(cx)
        .unwrap()
        .read_with(cx, |panes, _| (panes.left.clone(), panes.right.clone()));
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&left, &mut native);
    activate(&mut native);
    focus(&left, &["board"], &mut native);
    press(&mut native, "left");
    focus(&right, &["other"], &mut native);
    assert_eq!(came_up(&events, UP), ["left"], "focus left the pane");
    release(&mut native, "left");
    assert_eq!(came_up(&events, UP), ["left"], "and only once");
}
