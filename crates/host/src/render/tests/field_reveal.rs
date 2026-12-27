use super::*;
use crate::runtime::{Framed, Network, Reveal, Seat as ProgramSeat, seat_drawing_for_test};
use gpui_kit::{AnyView, TestAppContext, VisualTestContext};

fn page(content: wire::Node) -> wire::Node {
    let mut body = div().size_full().flex().flex_col();
    body.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let spacer = |key, height| {
        container_with_style(
            key,
            div().w_full().flex_none().h(px(height)).style().clone(),
            [],
        )
    };
    container_with_style(
        "body",
        body.style().clone(),
        [spacer("above", 300.), content, spacer("below", 100.)],
    )
}

struct Phone {
    page: Entity<ProgramSeat>,
    _watch: Subscription,
}

impl Render for Phone {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bottom = window.viewport_size().height - window.fully_visible_bounds().bottom();
        div()
            .size_full()
            .pb(bottom)
            .children(self.page.read(cx).tree().map(|tree| {
                AnyView::from(tree).cached(gpui_kit::StyleRefinement::default().size_full())
            }))
    }
}

/// A page that scrolls, with `talk` in a flowing frame 300 down it.
pub(super) struct Talking {
    pub(super) window: gpui_kit::AnyWindowHandle,
    pub(super) native: VisualTestContext,
    pub(super) page: ScrollHandle,
    pub(super) talk: Entity<ViewTree>,
}

impl Talking {
    pub(super) fn of(talk: wire::Node, cx: &mut TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let network = Network::new();
        let frame = wire::Node::Embed {
            shares_layer: false,
            id: named_id("frame"),
            link: "test:talk".into(),
            style: crate::render::test_style(div().w_full().style().clone()),
            given: Vec::new(),
            on_ask: None,
            on_stopped: None,
            flows: true,
            body: false,
            retired_lend: false,
            fits: false,
        };
        seat_drawing_for_test(&network, "reveal-talk", 0, talk);
        seat_drawing_for_test(&network, "reveal-page", 0, page(frame));
        let window = cx.open_window(size(px(400.), px(500.)), |window, cx| {
            let page = cx.new(|cx| ProgramSeat::on(network, "reveal-page", 1 << 46, cx));
            page.update(cx, |page, cx| {
                page.set_opener(Rc::new(|_, _| Some(("reveal-talk", None))));
                page.place(window.window_handle(), Some((400., 500.)), true, cx);
            });
            Phone {
                _watch: cx.observe(&page, |_, _, cx| cx.notify()),
                page,
            }
        });
        let seat = window.read_with(cx, |phone, _| phone.page.clone()).unwrap();
        let mut native = VisualTestContext::from_window(window.into(), cx);
        draw(&mut native);
        draw(&mut native);
        let (page, talk) = native.update(|_, cx| {
            let seat = seat.read(cx);
            let page = seat.tree().unwrap().read(cx).scrolls[&vec![named_id("body")]]
                .handle
                .clone();
            let frames = seat.frames_shown();
            let Framed::Seated(talk) = &frames[&vec![named_id("body"), named_id("frame")]] else {
                panic!("the page holds its conversation");
            };
            (page, talk.read(cx).tree().unwrap())
        });
        Self {
            window: window.into(),
            native,
            page,
            talk,
        }
    }
}

fn draw(native: &mut VisualTestContext) {
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    native.run_until_parked();
}

#[gpui_kit::test]
fn the_page_reveals_the_focused_composer_in_a_flowing_frame_as_the_keyboard_rises(
    cx: &mut TestAppContext,
) {
    let composer = area(
        "composer",
        None,
        "first\nsecond",
        div().w_full().h(px(80.)).style().clone(),
    );
    let Talking {
        window,
        mut native,
        page: scroll,
        talk: child,
    } = Talking::of(composer, cx);
    let (state, requests, _observe) = native.update(|window, cx| {
        let field = &child.read(cx).fields[&vec![named_id("composer")]];
        let crate::render::inputs::Engine::Area(state) = field.engine.clone() else {
            panic!("a multiline composer");
        };
        state.update(cx, |state, cx| state.focus(window, cx));
        let requests = Rc::new(RefCell::new(Vec::new()));
        let seen = requests.clone();
        let watch = cx.subscribe(&child, move |_, request: &Reveal, _| {
            seen.borrow_mut().push(*request);
        });
        (state, requests, watch)
    });
    draw(&mut native);
    assert_eq!(scroll.offset().y, px(0.));
    let keyboard = |native: &mut VisualTestContext, height| {
        let visible = Bounds::new(Point::default(), size(px(400.), px(height)));
        requests.borrow_mut().clear();
        native.simulate_window_visual_viewport_change(window, visible);
        draw(native);
        draw(native);
        let input = state.read_with(native, |state, _| state.input_bounds());
        assert_eq!(scroll.bounds().bottom(), visible.bottom());
        native.update(|window, cx| {
            assert!(state.read(cx).focus_handle(cx).is_focused(window));
        });
        assert!(
            matches!(requests.borrow().as_slice(), [Reveal::Field { .. }]),
            "one request per change: {:?}, input {input:?}, visible {visible:?}",
            requests.borrow()
        );
        assert!(input.size.height > px(0.));
        assert!(-scroll.offset().y < scroll.max_offset().y);
        let target = match input.size.height <= visible.size.height {
            true => input,
            false => state.read_with(native, |state, _| {
                let caret = state.prepaint_caret_geometry().unwrap();
                let mut line = caret.cursor_bounds();
                line.origin += caret.scroll_offset();
                line
            }),
        };
        assert!(target.top() >= visible.top());
        assert!(target.bottom() <= visible.bottom());
    };
    keyboard(&mut native, 250.);
    scroll.set_offset(Point::default());
    native.update(crate::render::refresh_and_draw);
    draw(&mut native);
    assert_eq!(scroll.offset().y, px(0.), "manual scrolling wins");
    keyboard(&mut native, 200.);
    keyboard(&mut native, 50.);
}

#[gpui_kit::test]
fn the_same_reveal_reaches_a_local_scroller_from_a_line_being_typed(cx: &mut TestAppContext) {
    reveals_the_line_typed(cx, page(input("Name", false, false)));
}

fn reveals_the_line_typed(cx: &mut TestAppContext, root: wire::Node) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(250.)), |_, cx| {
        typed::Pane(cx.new(|_| ViewTree::new(root)))
    });
    let tree = window.read_with(cx, |pane, _| pane.0.clone()).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    draw(&mut native);
    let state = native.update(|window, cx| {
        let state = tree.read(cx).first_input_for_test().unwrap();
        state.update(cx, |state, cx| state.focus(window, cx));
        state
    });
    draw(&mut native);
    draw(&mut native);
    let input = state.read_with(&native, |state, _| state.input_bounds());
    assert!(input.size.height > px(0.));
    assert!(input.top() >= px(0.));
    assert!(input.bottom() <= px(250.));
}

fn field_row() -> wire::Node {
    container_with_style(
        "row",
        div().w_full().h(px(400.)).style().clone(),
        [
            container_with_style("above", div().w_full().h(px(300.)).style().clone(), []),
            input("Name", false, false),
        ],
    )
}

#[gpui_kit::test]
fn a_focused_field_in_a_variable_list_moves_its_row_into_view(cx: &mut TestAppContext) {
    let list = wire::Node::List {
        id: named_id("list"),
        path: vec![named_id("list")],
        item_count: 1,
        alignment: wire::ListAlignment::Top,
        overdraw: 0.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision: 0,
        commands: Vec::new(),
        request_handler: 1,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: None,
        children: vec![field_row()],
    };
    reveals_the_line_typed(cx, list);
}

#[gpui_kit::test]
fn a_focused_field_in_a_uniform_list_moves_its_row_into_view(cx: &mut TestAppContext) {
    let list = wire::Node::UniformList {
        id: named_id("list"),
        path: vec![named_id("list")],
        route: 1,
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: None,
        count: 1,
        measure_index: 0,
        sizing: wire::list::UniformListSizing::Auto,
        horizontal_sizing: wire::list::UniformListHorizontalSizing::FitList,
        y_flipped: false,
        scroll_request: None,
        revision: 0,
        indices: vec![0],
        children: vec![field_row()],
    };
    reveals_the_line_typed(cx, list);
}
