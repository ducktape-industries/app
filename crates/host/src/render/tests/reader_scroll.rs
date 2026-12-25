//! What a screen reader asks of each kind of scroller: a row brought into view, the next page, and a
//! press on a row out of sight.
use super::*;
use gpui_kit::accesskit::{Action, ActionData, ActionRequest, NodeId, ScrollHint, TreeId};
use gpui_kit::{
    ListAlignment, ListState, Role, ScrollHandle, UniformListScrollHandle, VisualTestContext,
};

const ROW: f32 = 40.;
const ROWS: usize = 60;
const HEAD: f32 = 100.;
const SEEN: f32 = 200.;
const FOOT: f32 = 1000.;

#[derive(Clone)]
enum Scrolls {
    Box(ScrollHandle),
    Uniform(UniformListScrollHandle),
    List(ListState),
}

fn each_kind() -> [Scrolls; 3] {
    [
        Scrolls::Box(ScrollHandle::new()),
        Scrolls::Uniform(UniformListScrollHandle::new()),
        Scrolls::List(ListState::new(ROWS, ListAlignment::Top, px(0.))),
    ]
}

struct Rows {
    scrolls: Scrolls,
    outer: ScrollHandle,
    /// The box, in the rows' own, of a button that lies over them.
    over: Option<Bounds<Pixels>>,
    pressed: Rc<RefCell<Vec<String>>>,
}

impl Rows {
    fn pressable(&self, name: String, height: f32) -> impl IntoElement + use<> {
        let pressed = self.pressed.clone();
        let label = name.clone();
        div()
            .id(ElementId::from(SharedString::from(name.clone())))
            .role(Role::Button)
            .aria_label(label)
            .flex_none()
            .w_full()
            .h(px(height))
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                pressed.borrow_mut().push(name.clone())
            })
    }

    fn row(&self) -> impl Fn(usize) -> AnyElement + use<> {
        let this = Self {
            scrolls: self.scrolls.clone(),
            outer: self.outer.clone(),
            over: None,
            pressed: self.pressed.clone(),
        };
        move |at| this.pressable(format!("row {at}"), ROW).into_any_element()
    }
}

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let row = self.row();
        let rows = match self.scrolls.clone() {
            Scrolls::Box(handle) => div()
                .id("rows")
                .h(px(SEEN))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .children((0..ROWS).map(row))
                .into_any_element(),
            Scrolls::Uniform(handle) => gpui_kit::uniform_list("rows", ROWS, move |range, _, _| {
                range.map(&row).collect::<Vec<_>>()
            })
            .h(px(SEEN))
            .track_scroll(&handle)
            .into_any_element(),
            Scrolls::List(state) => gpui_kit::list(state, move |at, _, _| row(at))
                .h(px(SEEN))
                .into_any_element(),
        };
        let over = self.over.map(|over| {
            div()
                .id("over")
                .occlude()
                .absolute()
                .left(over.origin.x)
                .top(over.origin.y)
                .w(over.size.width)
                .child(self.pressable("over".into(), over.size.height.into()))
        });
        let rows = div().relative().flex_none().child(rows).children(over);
        div()
            .id("page")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.outer)
            .child(self.pressable("head".into(), HEAD))
            .child(rows)
            .child(self.pressable("foot".into(), FOOT))
    }
}

/// A button wider than the scroller it stands in, and one beside the scroller.
struct Wide(Rows);

impl Render for Wide {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let wide = div().flex_none().w(px(1000.));
        let scroller = div()
            .id("sideways")
            .w(px(100.))
            .overflow_x_scroll()
            .child(wide.child(self.0.pressable("wide".into(), HEAD)));
        div().flex().child(scroller).child(
            div()
                .flex_1()
                .child(self.0.pressable("beside".into(), HEAD)),
        )
    }
}

struct Reader {
    native: VisualTestContext,
    pressed: Rc<RefCell<Vec<String>>>,
}

impl Reader {
    fn of(scrolls: Scrolls, cx: &mut gpui_kit::TestAppContext) -> Self {
        Self::on(scrolls, None, |rows| rows, cx)
    }

    /// `over` lies over the rows: its left, its top, its width and its height in their box.
    fn under(over: [f32; 4], scrolls: Scrolls, cx: &mut gpui_kit::TestAppContext) -> Self {
        let [left, top, width, height] = over.map(px);
        let over = Bounds::new(point(left, top), size(width, height));
        Self::on(scrolls, Some(over), |rows| rows, cx)
    }

    fn on<V: Render>(
        scrolls: Scrolls,
        over: Option<Bounds<Pixels>>,
        view: impl FnOnce(Rows) -> V,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Self {
        let pressed = Rc::new(RefCell::new(Vec::new()));
        let rows = Rows {
            scrolls,
            outer: ScrollHandle::new(),
            over,
            pressed: pressed.clone(),
        };
        let window = cx.open_window(size(px(300.), px(400.)), |_, _| view(rows));
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
        native.update(crate::render::refresh_and_draw);
        Self { native, pressed }
    }

    /// Each node of the tree: its role, its label, its id, and where its top and its bottom are.
    fn told(&mut self) -> Vec<(String, String, NodeId, [f32; 2])> {
        self.native.update(|window, _| {
            let scale = f64::from(window.scale_factor());
            let json = window.debug_a11y_tree_json().expect("a tree");
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            let nodes = tree["nodes"].as_object().unwrap().values();
            let words = |node: &serde_json::Value, of: &str| {
                node["aria"][of].as_str().unwrap_or_default().to_owned()
            };
            nodes
                .map(|node| {
                    let edge = |at: usize| {
                        let edge = node["bounds"][at].as_f64();
                        edge.map_or(0., |edge| (edge / scale) as f32)
                    };
                    let id = node["accesskit_id"].as_str().unwrap().parse().unwrap();
                    let edges = [edge(1), edge(3)];
                    (words(node, "role"), words(node, "label"), NodeId(id), edges)
                })
                .collect()
        })
    }

    fn find(&mut self, label: &str) -> (NodeId, [f32; 2]) {
        let told = self.told();
        let node = told.iter().find(|(_, held, ..)| held == label);
        let (_, _, id, edges) = node.unwrap_or_else(|| panic!("no {label} in {told:?}"));
        (*id, *edges)
    }

    fn edges(&mut self, label: &str) -> [f32; 2] {
        self.find(label).1
    }

    fn ask(&mut self, label: &str, action: Action, data: Option<ActionData>) {
        self.ask_all([(label, action, data)]);
    }

    /// Asks each with no frame drawn between them.
    fn ask_all<const N: usize>(&mut self, asked: [(&str, Action, Option<ActionData>); N]) {
        let requests = asked.map(|(label, action, data)| ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: self.find(label).0,
            data,
        });
        self.native.update(|window, cx| {
            for request in requests {
                window.simulate_a11y_action(request, cx);
            }
        });
        self.native.update(crate::render::draw_frame);
        self.native.run_until_parked();
    }

    fn show(&mut self, label: &str) -> [f32; 2] {
        self.ask(label, Action::ScrollIntoView, None);
        self.edges(label)
    }
}

#[gpui_kit::test]
fn a_reader_goes_from_row_to_row_past_the_edge_of_every_scroller(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    for scrolls in each_kind() {
        let mut reader = Reader::of(scrolls, cx);
        let last = [HEAD + SEEN - ROW, HEAD + SEEN];
        for at in 5..30 {
            assert_eq!(reader.show(&format!("row {at}")), last, "row {at}");
        }
        assert_eq!(
            reader.show("row 28"),
            [220., 260.],
            "it is in sight already"
        );
        for at in (0..25).rev() {
            let first = [HEAD, HEAD + ROW];
            assert_eq!(reader.show(&format!("row {at}")), first, "row {at}");
        }
        assert_eq!(reader.edges("head"), [0., HEAD], "what is around it stays");
    }
}

#[gpui_kit::test]
fn a_reader_is_told_of_every_scroller_and_of_the_box_it_shows_its_rows_in(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    for scrolls in each_kind() {
        let mut reader = Reader::of(scrolls, cx);
        for shown in ["row 0", "row 5"] {
            reader.show(shown);
            let told = reader.told();
            let mut boxes: Vec<_> = (told.iter())
                .filter(|(role, ..)| role == "GenericContainer")
                .map(|(.., edges)| *edges)
                .collect();
            boxes.sort_by(|one, other| one[0].total_cmp(&other[0]));
            assert_eq!(boxes, [[0., 400.], [HEAD, HEAD + SEEN]]);
        }
    }
}

#[gpui_kit::test]
fn a_press_on_a_row_out_of_sight_is_that_rows(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = Scrolls::Box(ScrollHandle::new());
    let mut reader = Reader::of(rows, cx);
    for row in ["row 40", "row 3", "row 59"] {
        reader.ask(row, Action::Click, None);
        assert_eq!(reader.pressed.take(), [row]);
    }
}

#[gpui_kit::test]
fn what_a_reader_asks_goes_on_from_what_it_asked_just_before(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = Scrolls::Box(ScrollHandle::new());
    let mut reader = Reader::of(rows, cx);
    let show = Action::ScrollIntoView;
    reader.ask_all([("row 40", show, None), ("row 40", Action::Click, None)]);
    assert_eq!(reader.pressed.take(), ["row 40"]);
    reader.ask_all([("row 20", show, None), ("row 21", show, None)]);
    assert_eq!(reader.edges("row 21"), [HEAD + ROW, HEAD + 2. * ROW]);
    reader.ask_all([("row 50", show, None), ("row 51", show, None)]);
    assert_eq!(reader.edges("row 51"), [HEAD + SEEN - ROW, HEAD + SEEN]);
}

#[gpui_kit::test]
fn a_press_lands_on_the_part_of_a_button_that_shows(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = || Scrolls::Box(ScrollHandle::new());
    let mut reader = Reader::of(rows(), cx);
    for shown in ["head", "row 0", "foot"] {
        reader.show(shown);
        reader.ask("foot", Action::Click, None);
        assert_eq!(reader.pressed.take(), ["foot"], "taller than the window");
    }
    let mut reader = Reader::on(rows(), None, Wide, cx);
    reader.ask("wide", Action::Click, None);
    assert_eq!(reader.pressed.take(), ["wide"], "wider than its scroller");
}

#[gpui_kit::test]
fn a_press_never_lands_on_what_lies_over_the_button_it_is_for(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = || Scrolls::Box(ScrollHandle::new());
    let last = SEEN - ROW;
    let mut reader = Reader::under([100., last, 200., ROW], rows(), cx);
    reader.ask("row 9", Action::Click, None);
    assert_eq!(reader.pressed.take(), ["row 9"], "its left is free");
    let mut reader = Reader::under([0., last, 300., ROW], rows(), cx);
    reader.ask("row 9", Action::Click, None);
    assert_eq!(reader.pressed.take(), [""; 0], "none of it is");
    reader.ask("over", Action::Click, None);
    assert_eq!(reader.pressed.take(), ["over"]);
}

#[gpui_kit::test]
fn a_press_on_a_row_in_sight_moves_nothing(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = Scrolls::Box(ScrollHandle::new());
    let mut reader = Reader::of(rows, cx);
    let to = ActionData::ScrollToPoint(gpui_kit::accesskit::Point { x: 0., y: 0. });
    reader.ask("row 0", Action::ScrollToPoint, Some(to));
    let first = reader.edges("row 0");
    reader.ask("row 3", Action::Click, None);
    assert_eq!(reader.pressed.take(), ["row 3"]);
    assert_eq!(reader.edges("row 0"), first);
}

#[gpui_kit::test]
fn a_row_in_a_scroller_out_of_sight_brings_both(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    for scrolls in each_kind() {
        let mut reader = Reader::of(scrolls, cx);
        reader.show("row 5");
        assert_eq!(reader.show("foot"), [0., FOOT], "the rows are above it now");
        assert_eq!(reader.show("row 1"), [0., ROW]);
        assert_eq!(reader.show("row 6"), [SEEN - ROW, SEEN]);
    }
}

#[gpui_kit::test]
fn a_row_goes_to_the_edge_or_the_point_a_reader_names(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = Scrolls::Box(ScrollHandle::new());
    let mut reader = Reader::of(rows, cx);
    for (hint, edges) in [
        (ScrollHint::TopEdge, [HEAD, HEAD + ROW]),
        (ScrollHint::BottomEdge, [HEAD + SEEN - ROW, HEAD + SEEN]),
    ] {
        let hint = ActionData::ScrollHint(hint);
        reader.ask("row 30", Action::ScrollIntoView, Some(hint));
        assert_eq!(reader.edges("row 30"), edges);
    }
    let scale = reader.native.update(|window, _| window.scale_factor());
    let y = f64::from(170. * scale);
    let point = ActionData::ScrollToPoint(gpui_kit::accesskit::Point { x: 0., y });
    reader.ask("row 30", Action::ScrollToPoint, Some(point));
    assert_eq!(reader.edges("row 30"), [170., 170. + ROW]);
}

#[gpui_kit::test]
fn a_page_moves_the_innermost_scroller_with_room_that_way(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = Scrolls::Box(ScrollHandle::new());
    let mut reader = Reader::of(rows, cx);
    reader.ask("row 0", Action::ScrollDown, None);
    let [top, _] = reader.edges("row 0");
    assert!(
        (HEAD - SEEN..HEAD).contains(&top),
        "less than its length: {top}"
    );
    assert_eq!(reader.edges("head"), [0., HEAD]);
    reader.ask("row 0", Action::ScrollUp, None);
    assert_eq!(reader.edges("row 0"), [HEAD, HEAD + ROW]);
    reader.show("row 59");
    reader.ask("row 59", Action::ScrollDown, None);
    assert!(reader.edges("head")[0] < 0., "the page around it goes on");
}

#[gpui_kit::test]
fn a_reader_scrolls_what_something_lies_over(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    for scrolls in each_kind() {
        let mut reader = Reader::under([0., 0., 300., SEEN], scrolls, cx);
        assert_eq!(reader.show("row 5"), [HEAD + SEEN - ROW, HEAD + SEEN]);
    }
}
