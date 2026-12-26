//! What a text draws in place of some of its words stands on the line, and the words are still the
//! text's: for a press, a selection, a copy and a reader.
use super::heard::told_to_a_reader;
use super::links::links_told;
use super::selection::{Window2, paragraph};
use super::*;
use gpui_kit::VisualTestContext;

const TALL: Pixels = px(12.);

fn said(widths: [f32; 2]) -> wire::Node {
    let named = [3..7, 12..17];
    let mut said = paragraph("said", "hi @ada and @eddy!");
    let wire::Node::RichText {
        style,
        clickable_ranges,
        on_click,
        drawn_ranges,
        children,
        ..
    } = &mut said
    else {
        unreachable!()
    };
    let pill = |(name, width): (&str, f32)| {
        let style = div().w(px(width)).h(TALL).style().clone();
        container_with_style(name, style, [text("name", name)])
    };
    *style = crate::render::plain_style();
    *clickable_ranges = named.to_vec();
    *on_click = Some(9);
    *drawn_ranges = named.into();
    *children = ["ada", "eddy"].into_iter().zip(widths).map(pill).collect();
    container_with_style("pane", div().size_full().style().clone(), [said])
}

fn shown(
    root: wire::Node,
    width: f32,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(width), px(200.)), |_, cx| Window2 {
        tree: cx.new(|_| ViewTree::new(root)),
    });
    let window_root = window.root(cx).unwrap();
    let tree = window_root.read_with(cx, |window, _| window.tree.clone());
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

fn pills(native: &mut VisualTestContext) -> [Bounds<Pixels>; 2] {
    let at = |name: &'static str| crate::render::view_id(name);
    native.update(|window, _| ["ada", "eddy"].map(|name| window.find(at(name)).bounds()))
}

fn copied(native: &mut VisualTestContext) -> String {
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::pointer::selected_text(window, cx)
    })
}

fn drags(native: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) -> String {
    native.simulate_mouse_move(from, None, Default::default());
    native.simulate_mouse_down(from, MouseButton::Left, Default::default());
    native.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    native.update(crate::render::draw_frame);
    native.simulate_mouse_up(to, MouseButton::Left, Default::default());
    copied(native)
}

fn double_clicks(native: &mut VisualTestContext, at: Point<Pixels>) -> String {
    for click_count in [1, 2] {
        native.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Default::default(),
            click_count,
            first_mouse: false,
        });
        native.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Default::default(),
            click_count,
        });
    }
    copied(native)
}

fn halves(pill: Bounds<Pixels>) -> [Point<Pixels>; 2] {
    let middle = pill.center().y;
    [pill.left() + px(2.), pill.right() - px(2.)].map(|x| point(x, middle))
}

#[gpui_kit::test]
fn what_is_drawn_takes_its_own_room_and_the_words_after_it_go_along(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = shown(said([64., 40.]), 400., cx);
    let [ada, eddy] = pills(&mut native);
    assert_eq!(ada.size, size(px(64.), TALL));
    assert_eq!(eddy.size, size(px(40.), TALL));
    let letter = ada.left() / 3.;
    let between = eddy.left() - ada.right();
    assert!((between - letter * 5.).abs() < px(1.), "{between:?}");

    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(said([90., 40.]), &[], cx));
        crate::render::draw_frame(window, cx);
    });
    let [wider, after] = pills(&mut native);
    assert_eq!(wider.size.width, px(90.));
    let went = after.left() - eddy.left();
    assert!((went - px(26.)).abs() < px(1.), "{went:?}");
}

#[gpui_kit::test]
fn a_press_on_what_is_drawn_presses_the_words(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = shown(said([64., 40.]), 400., cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    let [_, eddy] = pills(&mut native);
    for at in halves(eddy) {
        native.simulate_mouse_move(at, None, Default::default());
        native.simulate_click(at, Default::default());
        native.update(crate::render::draw_frame);
        let pressed = wire::Event::Select {
            handler: 9,
            index: 1,
        };
        assert_eq!(events.take(), [pressed]);
    }
}

#[gpui_kit::test]
fn a_selection_takes_the_words_under_what_is_drawn_whole_or_not_at_all(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_tree, mut native) = shown(said([64., 40.]), 400., cx);
    let [ada, eddy] = pills(&mut native);
    let [left, right] = halves(ada);
    let end = point(px(390.), ada.center().y);
    assert_eq!(drags(&mut native, left, end), "@ada and @eddy!");
    assert_eq!(drags(&mut native, right, end), " and @eddy!");
    let [_, inside] = halves(eddy);
    assert_eq!(drags(&mut native, left, inside), "@ada and @eddy");
    for at in [left, right] {
        assert_eq!(double_clicks(&mut native, at), "@ada");
    }
    let beside = ada.right() + (eddy.left() - ada.right()) / 2.;
    assert_eq!(double_clicks(&mut native, point(beside, end.y)), "and");
}

#[gpui_kit::test]
fn a_selection_begins_with_what_is_drawn_first_on_a_row(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native) = shown(said([64., 120.]), 200., cx);
    let [ada, eddy] = pills(&mut native);
    assert!(eddy.top() > ada.bottom() && eddy.left() < px(1.));
    let [left, _] = halves(eddy);
    let end = point(px(195.), left.y);
    assert_eq!(drags(&mut native, left, end), "@eddy!");
}

#[gpui_kit::test]
fn a_reader_hears_the_words_and_nothing_of_what_is_drawn(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native) = shown(said([64., 40.]), 400., cx);
    native.update(|window, _| window.simulate_a11y());
    let read = told_to_a_reader(&mut native).read_aloud();
    let names: Vec<_> = read.iter().filter(|line| line.contains("ada")).collect();
    assert_eq!(names, ["Group hi @ada and @eddy!", "Link @ada"]);
}

#[gpui_kit::test]
fn a_reader_is_told_that_a_name_stands_where_it_is_drawn(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native) = shown(said([64., 40.]), 400., cx);
    native.update(|window, _| window.simulate_a11y());
    let drawn = pills(&mut native);
    let links = links_told(&mut native);
    assert_eq!(links.len(), drawn.len());
    for (link, pill) in links.iter().zip(drawn) {
        for apart in [
            link.stands.left() - pill.left(),
            link.stands.right() - pill.right(),
        ] {
            assert!(apart.abs() < px(1.), "{link:?} {pill:?}");
        }
    }
}
