//! Files the OS drags onto the view: a node that listens for a drop hears
//! it with its paths, which the seat opens for the view.
use std::path::PathBuf;

use super::*;

const FILE: &str = "/tmp/a.txt";

type Heard = Rc<RefCell<Vec<(u32, Vec<PathBuf>)>>>;

fn listening(cx: &mut gpui_kit::TestAppContext) -> (gpui_kit::VisualTestContext, Heard) {
    cx.update(gpui_kit::init);
    let mut root = sized(
        "drop",
        text("hint", "Drop files"),
        Some(fill()),
        Some(fill()),
    );
    if let wire::Node::Container(node) = &mut root {
        node.interactivity = Some(Box::new(wire::Interactivity {
            on_file_drop: Some(3),
            ..Default::default()
        }));
    }
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let heard = Heard::default();
    native.update(|window, cx| {
        let heard = heard.clone();
        cx.subscribe(&tree, move |_, event: &crate::render::Dropped, _| {
            heard
                .borrow_mut()
                .push((event.handler, event.paths.clone()));
        })
        .detach();
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    (native, heard)
}

fn drags_in(native: &mut gpui_kit::VisualTestContext) {
    let position = gpui_kit::point(px(200.), px(150.));
    let paths = gpui_kit::ExternalPaths(vec![PathBuf::from(FILE)].into());
    native.simulate_event(gpui_kit::FileDropEvent::Entered { position, paths });
    native.simulate_event(gpui_kit::FileDropEvent::Submit { position });
}

#[gpui_kit::test]
fn files_dropped_on_a_listening_node_reach_the_seat_with_its_route(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (mut native, heard) = listening(cx);
    drags_in(&mut native);
    assert_eq!(*heard.borrow(), [(3, vec![PathBuf::from(FILE)])]);
}

#[gpui_kit::test]
fn files_dropped_after_a_key_reach_the_node_they_are_let_go_over(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (mut native, heard) = listening(cx);
    native.simulate_keystrokes("a");
    drags_in(&mut native);
    assert_eq!(*heard.borrow(), [(3, vec![PathBuf::from(FILE)])]);
}
