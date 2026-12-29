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

fn over_the_keyboard(window: &Window) -> gpui_kit::Div {
    let covered = window.viewport_size().height - window.fully_visible_bounds().bottom();
    div().size_full().pb(covered)
}

struct Phone {
    page: Entity<ProgramSeat>,
    _watch: Subscription,
}

impl Render for Phone {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        over_the_keyboard(window).children(self.page.read(cx).tree().map(|tree| {
            AnyView::from(tree).cached(gpui_kit::StyleRefinement::default().size_full())
        }))
    }
}

struct PhonePage(Entity<ViewTree>);

impl Render for PhonePage {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tree = AnyView::from(self.0.clone());
        over_the_keyboard(window)
            .child(tree.cached(gpui_kit::StyleRefinement::default().size_full()))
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

fn list_of(rows: Vec<wire::Node>) -> wire::Node {
    wire::Node::List {
        id: named_id("list"),
        path: vec![named_id("list")],
        item_count: rows.len(),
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
        children: rows,
    }
}

#[gpui_kit::test]
fn a_focused_field_in_a_variable_list_moves_its_row_into_view(cx: &mut TestAppContext) {
    reveals_the_line_typed(cx, list_of(vec![field_row()]));
}

const FLOATS: u32 = 0xff00ff;

/// A list opened from the node it is put in, which holds `held`.
fn floating(held: wire::Node) -> wire::Node {
    let choices = (div().w(px(200.)).h(px(120.)).bg(gpui_kit::rgb(FLOATS)))
        .style()
        .clone();
    wire::Node::Deferred {
        priority: 1,
        content: Box::new(wire::Node::Anchored {
            anchor: wire::Anchor::TopLeft,
            fit: wire::AnchoredFitMode::SnapToWindow,
            position: None,
            position_mode: wire::AnchoredPositionMode::Window,
            offset: None,
            children: vec![container_with_style("choices", choices, [held])],
        }),
    }
}

struct Page {
    window: gpui_kit::AnyWindowHandle,
    native: VisualTestContext,
    list: gpui_kit::ListState,
    field: Entity<InputState>,
}

impl Page {
    fn typed_in(at: usize, cx: &mut TestAppContext) -> Self {
        Self::with([input("Line", false, false)], at, cx)
    }

    /// Thirty lines, the one `at` that place holding `held` and the only field, which is typed in.
    fn with(
        held: impl IntoIterator<Item = wire::Node>,
        at: usize,
        cx: &mut TestAppContext,
    ) -> Self {
        cx.update(gpui_kit::init);
        let mut held = Some(held);
        let line = |nth: usize| {
            let held = (held.take_if(|_| nth == at)).into_iter().flatten();
            let height = div().w_full().h(px(40.)).style().clone();
            container_with_style(&format!("line {nth}"), height, held)
        };
        let lines = list_of((0..30).map(line).collect());
        let window = cx.open_window(size(px(400.), px(500.)), |_, cx| {
            PhonePage(cx.new(|_| ViewTree::new(lines)))
        });
        let tree = window.read_with(cx, |page, _| page.0.clone()).unwrap();
        let mut native = VisualTestContext::from_window(window.into(), cx);
        draw(&mut native);
        let list = tree.read_with(&native, |tree, _| {
            tree.variable_lists[&vec![named_id("list")]].state.clone()
        });
        list.scroll_to_reveal_item(at);
        native.update(crate::render::refresh_and_draw);
        draw(&mut native);
        let field = native.update(|window, cx| {
            let field = tree.read(cx).first_input_for_test().unwrap();
            field.update(cx, |field, cx| field.focus(window, cx));
            field
        });
        draw(&mut native);
        Self {
            window: window.into(),
            native,
            list,
            field,
        }
    }

    fn is_seen_above(&mut self, height: f32) -> bool {
        draw(&mut self.native);
        let line = (self.field).read_with(&self.native, |field, _| field.input_bounds());
        line.top() >= px(0.) && line.bottom() <= px(height)
    }

    fn draws(&mut self, color: u32) -> bool {
        let color: gpui_kit::Hsla = gpui_kit::rgb(color).into();
        self.native.update(|window, _| {
            let mut quads = window.painted_quads().into_iter();
            quads.any(|quad| quad.background.as_solid() == Some(color))
        })
    }

    fn takes(&mut self, letters: &str) -> bool {
        let written = |page: &Self| {
            let field = &page.field;
            field.read_with(&page.native, |field, _| field.value().to_string())
        };
        let before = written(self);
        self.native.simulate_input(letters);
        draw(&mut self.native);
        written(self) == before + letters
    }
}

#[gpui_kit::test]
fn a_keyboard_that_takes_the_place_of_the_line_typed_in_brings_the_line_above_it(
    cx: &mut TestAppContext,
) {
    let mut page = Page::typed_in(11, cx);
    assert_eq!(page.list.logical_scroll_top().item_ix, 0, "it was in sight");
    let above_the_keys = Bounds::new(Point::default(), size(px(400.), px(220.)));
    (page.native).simulate_window_visual_viewport_change(page.window, above_the_keys);
    draw(&mut page.native);
    assert!(page.is_seen_above(220.));
    assert!(page.takes("a"), "somebody hears what is typed");
}

#[gpui_kit::test]
fn what_is_typed_in_a_line_scrolled_out_of_sight_is_written(cx: &mut TestAppContext) {
    for (at, to) in [(2, 15), (22, 0)] {
        let mut page = Page::typed_in(at, cx);
        assert!(
            page.is_seen_above(500.),
            "the keys brought line {at} in sight"
        );
        page.list.scroll_to(gpui_kit::ListOffset {
            item_ix: to,
            offset_in_item: px(0.),
        });
        page.native.update(crate::render::refresh_and_draw);
        draw(&mut page.native);
        assert_eq!(
            page.list.logical_scroll_top().item_ix,
            to,
            "it stays where it is taken"
        );
        assert!(!page.is_seen_above(500.), "line {at} from {to}");
        assert!(page.takes("a"), "line {at} hears from {to}");
    }
}

#[gpui_kit::test]
fn a_list_searched_in_stays_as_the_keyboard_covers_the_line_it_was_opened_from(
    cx: &mut TestAppContext,
) {
    let search = floating(input("Search", false, false));
    let mut page = Page::with([search], 11, cx);
    assert!(page.is_seen_above(500.));
    let above_the_keys = Bounds::new(Point::default(), size(px(400.), px(220.)));
    (page.native).simulate_window_visual_viewport_change(page.window, above_the_keys);
    draw(&mut page.native);
    assert!(page.is_seen_above(220.));
    assert!(page.takes("a"), "the search hears what is typed");
    assert_eq!(
        page.list.logical_scroll_top().item_ix,
        0,
        "the page under it stays"
    );
}

#[gpui_kit::test]
fn what_floats_beside_the_field_typed_in_goes_with_its_line(cx: &mut TestAppContext) {
    let beside = floating(text("names", "Mina"));
    let mut page = Page::with([input("Line", false, false), beside], 2, cx);
    assert!(page.draws(FLOATS));
    page.list.scroll_to(gpui_kit::ListOffset {
        item_ix: 15,
        offset_in_item: px(0.),
    });
    page.native.update(crate::render::refresh_and_draw);
    draw(&mut page.native);
    assert!(!page.draws(FLOATS));
    assert!(page.takes("a"), "the line hears out of sight");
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
