use super::*;

pub(super) struct Pane(pub(super) Entity<ViewTree>);

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            gpui_kit::AnyView::from(self.0.clone())
                .cached(gpui_kit::StyleRefinement::default().size_full()),
        )
    }
}

pub(super) fn seated(
    root: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let pane = cx.new(|cx| {
            let mut draws = 0;
            cx.observe_window_draws(window, move |_, _, _| {
                draws += 1;
                assert!(draws < 200, "the window goes on drawing");
            })
            .detach();
            Pane(cx.new(|_| ViewTree::new(root)))
        });
        gpui_kit::component::Root::new(pane, window, cx)
    });
    let pane = window
        .read_with(cx, |root, _| root.view().clone())
        .unwrap()
        .downcast::<Pane>()
        .unwrap();
    let tree = pane.read_with(cx, |pane, _| pane.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

pub(super) fn focused(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> Entity<InputState> {
    let state = native.update(|window, cx| {
        let state = tree
            .read(cx)
            .first_input_for_test()
            .expect("a one-line field");
        state.update(cx, |state, cx| state.focus(window, cx));
        state
    });
    drawn(native);
    state
}

fn drawn(native: &mut gpui_kit::VisualTestContext) {
    native.run_until_parked();
    native.update(crate::render::draw_frame);
}

fn renders(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> u64 {
    tree.read_with(native, |tree, _| tree.renders)
}

pub(super) fn value(
    state: &Entity<InputState>,
    native: &mut gpui_kit::VisualTestContext,
) -> String {
    state.read_with(native, |state, _| state.value().to_string())
}

/// A form that holds its field in what goes that way, or held it.
fn goes_with_its_field(way: &str, is_held: bool) -> wire::Node {
    let timing = wire::Timing {
        duration_ms: 200,
        ..Default::default()
    };
    let field: Vec<_> = (is_held.then(|| input("Name", false, false)))
        .into_iter()
        .collect();
    let held = match way {
        "folds" => {
            let motion = wire::Motion {
                height: Some(timing),
                ..Default::default()
            };
            vec![super::moves::moving(way, div().w_full(), motion, field)]
        }
        "fades" => {
            let motion = wire::Motion {
                exit: Some(wire::Exit {
                    timing,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let holds =
                |field| super::moves::moving(way, div().w_full(), motion.clone(), vec![field]);
            field.into_iter().map(holds).collect()
        }
        _ => {
            let holds = |field| wire::Node::Sheet {
                id: named_id(way),
                label: Some("Rename".into()),
                style: crate::render::plain_style(),
                detents: vec![0.5],
                on_dismiss: None,
                docks_below: None,
                child: Box::new(field),
            };
            field.into_iter().map(holds).collect()
        }
    };
    sized("form", container("page", held), Some(fill()), Some(fill()))
}

/// The view heard of what was typed and drew nothing for it, so the tree it drew last holds the
/// words from before.
#[gpui_kit::test]
fn a_field_that_goes_shows_the_words_last_typed_in_it(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    for way in ["folds", "fades", "slides down"] {
        let (tree, mut native) = seated(goes_with_its_field(way, true), cx);
        let state = focused(&tree, &mut native);
        native.simulate_keystrokes("right");
        native.simulate_input(" typed");
        drawn(&mut native);
        assert_eq!(value(&state, &mut native), "hunter2 typed");
        tree.update(&mut native, |tree, cx| {
            tree.replace(goes_with_its_field(way, false), &[], cx)
        });
        native.update(crate::render::draw_frame);
        let leaves = tree.read_with(&native, |tree, _| tree.first_input_for_test());
        let leaves = leaves.unwrap_or_else(|| panic!("what {way} is still drawn"));
        assert_ne!(leaves, state, "in a field of its own");
        assert_eq!(value(&leaves, &mut native), "hunter2 typed", "what {way}");
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn typing_redraws_the_field_and_not_its_tree(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = seated(container("form", [input("Name", false, false)]), cx);
    let state = focused(&tree, &mut native);
    native.simulate_keystrokes("right");
    drawn(&mut native);
    let at_the_keyboard = renders(&tree, &mut native);
    drawn(&mut native);
    let idle = renders(&tree, &mut native);
    native.simulate_input(" typed");
    drawn(&mut native);
    let typed = renders(&tree, &mut native);
    assert_eq!(value(&state, &mut native), "hunter2 typed");
    assert_eq!(
        (idle, typed),
        (at_the_keyboard, at_the_keyboard),
        "once the window is at the keyboard (gpui refreshes every view as it turns there), an idle frame and typing redraw the field alone"
    );
}

#[gpui_kit::test]
fn tab_leaves_a_field_for_the_next_stop_in_its_tree(cx: &mut gpui_kit::TestAppContext) {
    let root = container(
        "form",
        [input("Name", false, false), button("next", "Next")],
    );
    let (tree, mut native) = seated(root, cx);
    let state = focused(&tree, &mut native);
    native.simulate_keystrokes("tab");
    drawn(&mut native);
    let at = native.update(|window, cx| keys_at(tree.read(cx), window));
    assert!(
        at.as_deref().is_some_and(|at| at.contains("next")),
        "Tab reaches Next, not {at:?}"
    );
    let left = native.update(|window, cx| !state.read(cx).focus_handle(cx).is_focused(window));
    assert!(left, "the field lost the keys");
}

#[gpui_kit::test]
fn a_field_under_an_open_menu_takes_typing_and_leaves_its_tree(cx: &mut gpui_kit::TestAppContext) {
    let menu = wire::Node::Deferred {
        priority: 1,
        content: Box::new(container("menu", [button("copy", "Copy")])),
    };
    let (tree, mut native) = seated(container("form", [input("Name", false, false), menu]), cx);
    let state = focused(&tree, &mut native);
    native.simulate_keystrokes("right");
    drawn(&mut native);
    let before = renders(&tree, &mut native);
    native.simulate_input(" typed");
    drawn(&mut native);
    assert_eq!(value(&state, &mut native), "hunter2 typed");
    assert_eq!(renders(&tree, &mut native), before);
}

#[gpui_kit::test]
fn a_press_on_a_field_leaves_it_the_keys(cx: &mut gpui_kit::TestAppContext) {
    let mut field = input("Name", false, false);
    if let wire::Node::Field { style, .. } = &mut field {
        *style = crate::render::test_style(sized_style(Some(fill()), Some(fill())));
    }
    let (tree, mut native) = seated(sized("root", field, Some(fill()), Some(fill())), cx);
    let state = focused(&tree, &mut native);
    native.simulate_click(
        gpui_kit::point(px(200.), px(150.)),
        gpui_kit::Modifiers::none(),
    );
    drawn(&mut native);
    native.simulate_input(" typed");
    drawn(&mut native);
    assert_eq!(
        value(&state, &mut native),
        "hunter2 typed",
        "the press left the keys with the field"
    );
}

#[gpui_kit::test]
fn a_field_goes_with_its_row_out_of_sight_and_takes_what_is_typed_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    let row = |at: usize, held: Option<wire::Node>| {
        let style = div().w_full().h(px(40.)).flex_none();
        let mut style = style.flex().flex_col();
        container_with_style(&format!("row-{at}"), style.style().clone(), held)
    };
    let field = |at: usize| (at == 1).then(|| input("Name", false, false));
    let mut list = div().size_full().flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = (0..60).map(|at| row(at, field(at)));
    let list = container_with_style("list", list.style().clone(), rows);
    let (tree, mut native) = seated(list, cx);
    let state = focused(&tree, &mut native);
    let handle = tree.read_with(&native, |tree, _| {
        tree.scrolls[&[named_id("list")][..]].handle.clone()
    });
    let row = || handle.bounds_for_item(1).expect("the field's row") + handle.offset();
    let below_its_top = |native: &mut gpui_kit::VisualTestContext| {
        let field = state.read_with(native, |state, _| state.input_bounds());
        field.top() - row().top()
    };
    let laid = below_its_top(&mut native);
    let middle = handle.bounds().center();
    for by in [-60., -60., -900., 20.] {
        super::embedded::wheel(&mut native, middle, by);
        assert_eq!(below_its_top(&mut native), laid, "scrolled by {by}");
    }
    assert!(row().bottom() < handle.bounds().top(), "the row went by");
    let away = handle.offset();
    native.simulate_input(" typed");
    drawn(&mut native);
    assert_eq!(value(&state, &mut native), "hunter2 typed");
    assert_eq!(handle.offset(), away, "a scroll by hand is left alone");
}

fn a_list_around_a_field(above: usize, below: usize) -> wire::Node {
    let row = |name: String, held: Option<wire::Node>| {
        let mut style = div().w_full().h(px(40.)).flex_none().flex().flex_col();
        container_with_style(&name, style.style().clone(), held)
    };
    let mut list = div().size_full().flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = (0..above)
        .map(|at| row(format!("above-{at}"), None))
        .chain([row("named".into(), Some(input("Name", false, false)))])
        .chain((0..below).map(|at| row(format!("below-{at}"), None)));
    container_with_style("list", list.style().clone(), rows)
}

#[gpui_kit::test]
fn a_field_with_the_keys_stays_where_it_is_as_rows_come_and_go_above_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = seated(a_list_around_a_field(1, 30), cx);
    let state = focused(&tree, &mut native);
    let stands = |native: &mut gpui_kit::VisualTestContext| {
        let field = state.read_with(native, |state, _| state.input_bounds());
        (field.top(), field.bottom())
    };
    let comes = |above: usize, below: usize, native: &mut gpui_kit::VisualTestContext| {
        let list = a_list_around_a_field(above, below);
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(list, &[], cx)));
        drawn(native);
        drawn(native);
    };
    let at_first = stands(&mut native);
    comes(12, 30, &mut native);
    assert_eq!(stands(&mut native), at_first, "rows came above it");
    comes(5, 30, &mut native);
    assert_eq!(stands(&mut native), at_first, "some went again");

    let is_shown = "less of the window is seen in the drawing the rows come in";
    native.update(|window, cx| {
        let list = a_list_around_a_field(12, 30);
        tree.update(cx, |tree, cx| tree.replace(list, &[], cx));
        window.resize(size(px(400.), px(290.)));
    });
    drawn(&mut native);
    let (top, bottom) = stands(&mut native);
    assert!(top >= px(0.) && bottom <= px(300.), "{is_shown}: {top:?}");

    comes(40, 0, &mut native);
    let (top, bottom) = stands(&mut native);
    assert!(top > at_first.0, "its list ends there: {top:?}");
    assert!(bottom <= px(300.), "out of sight: {bottom:?}");

    let handle = tree.read_with(&native, |tree, _| {
        tree.scrolls[&[named_id("list")][..]].handle.clone()
    });
    super::embedded::wheel(&mut native, handle.bounds().center(), 900.);
    let away = handle.offset();
    comes(50, 0, &mut native);
    assert_eq!(handle.offset(), away, "the reader had gone elsewhere");
}

#[gpui_kit::test]
fn a_head_as_tall_as_the_list_is_scrolled_sends_no_field_to_and_fro(
    cx: &mut gpui_kit::TestAppContext,
) {
    let under_a_head = |above: usize| {
        let wire::Node::Container(mut list) = a_list_around_a_field(above, 30) else {
            unreachable!()
        };
        let follows = super::moves::following("list", Some(40.), false);
        let head = div().w_full().h(px(120.)).flex_none();
        (list.children).insert(0, super::moves::moving("head", head, follows, Vec::new()));
        wire::Node::Container(list)
    };
    let (tree, mut native) = seated(under_a_head(1), cx);
    let state = focused(&tree, &mut native);
    let list = under_a_head(2);
    native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(list, &[], cx)));
    drawn(&mut native);
    let field = state.read_with(&native, |state, _| state.input_bounds());
    assert!(field.top() >= px(0.) && field.bottom() <= px(300.));
}

/// Rows, and among them the one a name is typed in, which stands off the row above it.
fn a_list_and_a_name(is_typed: bool) -> wire::Node {
    let row = |name: String| {
        let mut style = div().w_full().h(px(40.)).flex_none();
        container_with_style(&name, style.style().clone(), None)
    };
    let mut apart = div().w_full().mt(px(8.)).flex_none().flex().flex_col();
    let named = is_typed.then(|| {
        let field = input("Name", false, false);
        container_with_style("named", apart.style().clone(), [field])
    });
    let mut list = div().size_full().flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = (0..10)
        .map(|at| row(format!("above-{at}")))
        .chain(named)
        .chain((0..8).map(|at| row(format!("below-{at}"))));
    container_with_style("list", list.style().clone(), rows)
}

/// The list with a name's row come under its end and brought into sight as it got the keys.
fn a_name_brought_into_sight(
    cx: &mut gpui_kit::TestAppContext,
) -> (
    Entity<ViewTree>,
    gpui_kit::ScrollHandle,
    gpui_kit::VisualTestContext,
) {
    let (tree, mut native) = seated(a_list_and_a_name(false), cx);
    let list = a_list_and_a_name(true);
    native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(list, &[], cx)));
    drawn(&mut native);
    focused(&tree, &mut native);
    let handle = tree.read_with(&native, |tree, _| {
        tree.scrolls[&[named_id("list")][..]].handle.clone()
    });
    assert!(handle.offset().y < px(0.), "the field came under its end");
    (tree, handle, native)
}

#[gpui_kit::test]
fn a_field_brought_into_sight_stays_there_as_it_is_drawn_again(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, handle, mut native) = a_name_brought_into_sight(cx);
    let brought = handle.offset();
    for at in 0..4 {
        drawn(&mut native);
        assert_eq!(handle.offset(), brought, "in drawing {at} after it");
    }
}

/// The pixels of a field, drawn at each of these heights in turn.
struct DrawnAt {
    tree: gpui_kit::WeakEntity<ViewTree>,
    path: AuthoredPath,
    tops: [Pixels; 2],
}

impl Render for DrawnAt {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drawing = |top: Pixels| {
            let field = crate::render::typed::Typed {
                tree: self.tree.clone(),
                path: self.path.clone(),
                layer: 0,
                pixels: div().w_full().h(px(26.)).into_any_element(),
            };
            div().absolute().w_full().top(top).child(field)
        };
        div().size_full().children(self.tops.map(drawing))
    }
}

/// gpui gives up a drawing that does not fit and draws again before anything is shown. The first
/// drawing here has the field where it never is: its list goes by the last.
#[gpui_kit::test]
fn a_list_goes_along_with_no_drawing_that_was_given_up(cx: &mut gpui_kit::TestAppContext) {
    let (tree, handle, mut native) = a_name_brought_into_sight(cx);
    let scrolled = handle.offset() - point(px(0.), px(5.));
    handle.set_offset(scrolled);
    let path = tree.read_with(&native, |tree, _| {
        let mut fields = tree.fields.keys();
        fields.next().expect("the name's field").clone()
    });
    let stands = handle.bounds().top() + scrolled.y + px(10. * 40. + 8.);
    let drawings = DrawnAt {
        tree: tree.downgrade(),
        path,
        tops: [stands + px(8.), stands],
    };
    native.draw(point(px(0.), px(0.)), size(px(400.), px(300.)), |_, cx| {
        cx.new(|_| drawings).into_any_element()
    });
    native.run_until_parked();
    assert_eq!(handle.offset(), scrolled);
}
