//! What a scroll draws: the rows it brings in sight that were drawn far from there. The last drawing
//! of every other row stands, in sight, cut by an edge and out of sight, with all it holds: its
//! motion, the scroll and the words in it, a press that began there, and what a reader is told of
//! it. Whatever asks where a row is has to hear where it stands now. What the edge of a pane moves as
//! it is dragged goes along the same way.
use super::dialog_focus::{handled, holder};
use super::embedded::wheel;
use super::long_press::{finger, held_past_long_press};
use super::moves::moving;
use super::redraw::{
    BLUE, GREEN, RED, Shown, arrives_with_no_input, owners_drawn_since, painted, pane, renders,
    row, seated, shown,
};
use super::*;
use gpui_kit::{ScrollHandle, VisualTestContext};
use std::collections::BTreeSet;

const ROWS: usize = 150;

fn key(at: usize) -> String {
    format!("row-{at}")
}

fn over_the_rows() -> Point<Pixels> {
    point(px(150.), px(200.))
}

fn rows_with(at: usize, held: wire::Node) -> Vec<wire::Node> {
    let mut held = Some(held);
    (0..ROWS)
        .map(|row_at| match row_at == at {
            true => held.take().expect("one row is changed"),
            false => row(&key(row_at), RED, 1),
        })
        .collect()
}

fn all_rows() -> Vec<wire::Node> {
    (0..ROWS).map(|at| row(&key(at), RED, 1)).collect()
}

fn scroller(tree: &Entity<ViewTree>, native: &VisualTestContext) -> ScrollHandle {
    let path = [named_id("page"), named_id("rows")];
    tree.read_with(native, |tree, _| tree.scrolls[&path[..]].handle.clone())
}

fn interactive(node: &mut wire::Node) -> &mut wire::Interactivity {
    let wire::Node::Container(node) = node else {
        panic!("a container");
    };
    node.interactivity.get_or_insert_default()
}

/// The rows any part of which a scroll from `was` to where the scroller stands now shows, on its
/// way too.
fn shown_on_the_way(was: Pixels, handle: &ScrollHandle) -> BTreeSet<String> {
    passed_within(px(0.), was, handle)
}

/// The rows that a scroll from `was` to where the scroller stands now has within `slack` of what is
/// seen, on its way too.
fn passed_within(slack: Pixels, was: Pixels, handle: &ScrollHandle) -> BTreeSet<String> {
    let (view, now) = (handle.bounds().dilate(slack), handle.offset().y);
    let passes = |at: &usize| {
        let row = handle.bounds_for_item(*at).expect("a row");
        let top = row.top() + was.min(now);
        let bottom = row.bottom() + was.max(now);
        top < view.bottom() && bottom > view.top()
    };
    (0..ROWS).filter(passes).map(key).collect()
}

/// The rows of a scroller that were drawn for wherever a scroll takes them: no further from what is
/// seen than that is long.
struct DrawnNear {
    handle: ScrollHandle,
    /// Those a little nearer, and with them those a little further.
    rows: [BTreeSet<String>; 2],
    /// Where the scroller stood before each scroll.
    stood: Vec<Pixels>,
}

/// What a row holds may reach a little past its own box, as a line higher than the row does.
const LITTLE: Pixels = px(8.);

impl DrawnNear {
    fn new(handle: ScrollHandle) -> Self {
        let (rows, stood) = (Self::near(&handle), Vec::new());
        Self {
            handle,
            rows,
            stood,
        }
    }

    fn near(handle: &ScrollHandle) -> [BTreeSet<String>; 2] {
        let far = handle.bounds().size.height;
        [far - LITTLE, far + LITTLE].map(|far| passed_within(far, handle.offset().y, handle))
    }

    /// Asserts that a scroll by `by`, from `was` to where the scroller stands now, drew the rows it
    /// brought in sight that were not drawn near, and no other but those the pointer came to or
    /// left, which may look otherwise for it, or is at where they were drawn, which hear it there.
    fn assert_drawn(&mut self, drawn: &BTreeSet<String>, was: Pixels, by: f32) {
        self.stood.push(was);
        let (now, at) = (self.handle.offset().y, over_the_rows().y);
        let is_met = |row: &usize| {
            let row = self.handle.bounds_for_item(*row).expect("a row");
            self.stood.iter().chain([&now]).any(|offset| {
                let row = row + point(px(0.), *offset);
                row.top() - LITTLE <= at && at < row.bottom() + LITTLE
            })
        };
        let met: BTreeSet<_> = (0..ROWS).filter(is_met).map(key).collect();
        let [surely_near, maybe_near] = &self.rows;
        let must = &passed_within(px(0.), was, &self.handle) - maybe_near;
        let may = &(&passed_within(LITTLE, was, &self.handle) - surely_near) | &met;
        assert!(must.is_subset(drawn), "by {by}: {drawn:?}, not {must:?}");
        assert!(drawn.is_subset(&may), "by {by}: {drawn:?}, not {may:?}");
        for (rows, near) in self.rows.iter_mut().zip(Self::near(&self.handle)) {
            *rows = &(&*rows - drawn) | &(drawn & &near);
        }
    }
}

/// A tree seated as the phone seats one, where a held finger selects words.
struct Phone(Entity<ViewTree>);

impl Render for Phone {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tree = self.0.clone();
        div()
            .size_full()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(crate::render::pointer::TipLayer)
            .child(
                gpui_kit::AnyView::from(tree)
                    .cached(gpui_kit::StyleRefinement::default().size_full()),
            )
    }
}

fn on_a_phone(
    root: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, VisualTestContext) {
    let window = cx.open_window(size(px(300.), px(400.)), |_, cx| {
        Phone(cx.new(|_| ViewTree::new(root)))
    });
    let tree = window.read_with(cx, |phone, _| phone.0.clone()).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    native.run_until_parked();
    (tree, native)
}

fn lines() -> Vec<wire::Node> {
    let line = |at: usize| {
        let line = super::selection::paragraph(&format!("line-{at}"), &format!("word{at}"));
        container_with_style(&key(at), div().w_full().flex_none().style().clone(), [line])
    };
    (0..ROWS).map(line).collect()
}

fn rows_drawn_by(
    tree: &Entity<ViewTree>,
    native: &mut VisualTestContext,
    act: impl FnOnce(&mut VisualTestContext),
) -> BTreeSet<String> {
    let before = renders(tree, native);
    act(native);
    let drawn = owners_drawn_since(&before, tree, native).into_iter();
    drawn
        .filter(|name| name.starts_with("row-") && !name.ends_with("-bar"))
        .collect()
}

#[gpui_kit::test]
fn a_scroll_draws_the_rows_it_brings_in_sight_once(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    type Seat =
        fn(wire::Node, &mut gpui_kit::TestAppContext) -> (Entity<ViewTree>, VisualTestContext);
    let seats: [Seat; 2] = [seated, on_a_phone];
    for (seat, rows) in (seats.into_iter()).flat_map(|seat| [(seat, all_rows()), (seat, lines())]) {
        let (tree, mut native) = seat(pane(rows, Vec::new()), cx);
        let handle = scroller(&tree, &native);
        let mut near = DrawnNear::new(handle.clone());
        for by in [-9., -9., -7.3, -40., 25., -900., 1., 900., -9., -450., -9.] {
            let was = handle.offset().y;
            let drawn = rows_drawn_by(&tree, &mut native, |native| {
                wheel(native, over_the_rows(), by)
            });
            near.assert_drawn(&drawn, was, by);
        }
    }
}

/// What rows hold: words, fields, pictures, and boxes that hear a pointer, are read out, or move.
fn parts() -> Vec<wire::Node> {
    let square = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><path d="M0 0h24v24H0z"/></svg>"#;
    let style = || crate::render::test_style(div().size(px(24.)).style().clone());
    let glyph = wire::Node::Svg {
        id: Some(named_id("glyph")),
        source: wire::SvgSource::Data {
            hash: 2094,
            bytes: Some(square.to_vec()),
        },
        transformation: wire::SvgTransformation {
            scale: [1.0, 1.0],
            translate: [0.0, 0.0],
            rotate: 0.0,
        },
        label: None,
        style: style(),
        interactivity: Default::default(),
    };
    let face = wire::Node::Image {
        id: Some(named_id("face")),
        hash: 2095,
        data: Some(wire::ImageData::Rgba {
            width: 1,
            height: 1,
            pixels: vec![255, 0, 0, 255],
        }),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Fill,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: style(),
        interactivity: Default::default(),
    };
    let timing = || wire::Timing {
        duration_ms: 200,
        ..Default::default()
    };
    let lit = || {
        Some(crate::render::test_style(
            div().bg(rgb(GREEN)).style().clone(),
        ))
    };
    let mut pressed = button("pressed", "Press");
    interactive(&mut pressed).on_click = Some(31);
    interactive(&mut pressed).on_aux_click = Some(32);
    let mut lights = button("lights", "Light");
    interactive(&mut lights).hover = lit();
    interactive(&mut lights).active = lit();
    interactive(&mut lights).group = Some("part".into());
    let mut tipped = button("tipped", "Tip");
    interactive(&mut tipped).tooltip = Some(wire::Tooltip {
        request: 33,
        hoverable: false,
    });
    let motion = wire::Motion {
        change: Some(timing()),
        enter: Some(wire::Enter::default()),
        exit: Some(wire::Exit {
            timing: timing(),
            ..Default::default()
        }),
        moves: Some(wire::Moves {
            timing: timing(),
            ..Default::default()
        }),
        press: Some(wire::Press {
            ripple: Some(wire::Ripple {
                style: lit(),
                timing: timing(),
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let moves = moving("moves", div().size(px(24.)), motion, Vec::new());
    let words = super::selection::paragraph("words", "words");
    let said = text("said", "said");
    let page = area("page", None, "a block of a page", tall().w_full());
    let lines = "a block\nof more\nlines than\nit shows";
    let two_lines = div().max_h(px(44.)).w_full().style().clone();
    let capped = area("capped", None, lines, two_lines);
    let line = input("line", false, false);
    vec![
        said,
        words,
        page,
        capped,
        line,
        rich(),
        glyph,
        face,
        pressed,
        lights,
        tipped,
        moves,
    ]
}

/// A part that stays costs every row that holds one a drawing on each scroll, and shows no other way.
#[gpui_kit::test]
fn whatever_a_row_holds_goes_with_a_scroll(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let parts = parts();
    let part = |at: usize| parts[at % parts.len()].clone();
    let rows = (0..ROWS).map(|at| holding(at, part(at))).collect();
    let (tree, mut native) = seated(pane(rows, Vec::new()), cx);
    super::motion::frames(&mut native, 40);
    let handle = scroller(&tree, &native);
    let mut near = DrawnNear::new(handle.clone());
    for by in [-9., -9., -7.3, -400., -6., 11.] {
        let was = handle.offset().y;
        let drawn = rows_drawn_by(&tree, &mut native, |native| {
            wheel(native, over_the_rows(), by)
        });
        near.assert_drawn(&drawn, was, by);
    }
}

/// A column of one width in the middle of a row as wide as the pane, as a page's words are. What slides
/// to its new place is drawn on its way there, so no column here holds one.
#[gpui_kit::test]
fn whatever_a_column_holds_goes_as_the_edge_of_its_pane_is_dragged(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mut parts = parts();
    parts.pop();
    let row = |(at, part): (usize, &wire::Node)| {
        let width = div().w(px(120.)).flex_none().style().clone();
        let column = container_with_style(&format!("column-{at}"), width, [part.clone()]);
        let mut middle = div().w_full().flex_none().flex().justify_center();
        container_with_style(&key(at), middle.style().clone(), [column])
    };
    let split = |side: f32| {
        let rows = pane(parts.iter().enumerate().map(row).collect(), Vec::new());
        let room = div().flex_1().min_w_0().h_full().style().clone();
        let side = div().w(px(side)).flex_none().style().clone();
        let sides = [
            container_with_style("room", room, [rows]),
            container_with_style("side", side, []),
        ];
        container_with_style("split", div().size_full().flex().style().clone(), sides)
    };
    let (tree, mut native) = seated(split(40.), cx);
    super::motion::frames(&mut native, 40);
    for side in [60., 62., 90., 50.] {
        let before = renders(&tree, &native);
        arrives_with_no_input(&tree, &split(side), &mut native);
        let drawn = owners_drawn_since(&before, &tree, &native);
        let clips = "rows".to_owned();
        assert!(drawn.contains(&clips), "{side}: the pane did not move");
        let now = renders(&tree, &native).into_iter();
        let in_a_row: Vec<_> = now
            .filter(|(path, count)| path.contains("row-") && before.get(path) != Some(count))
            .collect();
        assert!(in_a_row.is_empty(), "{side}: {in_a_row:?}");
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, Vec::<String>::new(), "{side}");
    }
}

fn tall() -> gpui_kit::StyleRefinement {
    div().h(px(30.)).style().clone()
}

/// Fields one under another, some cut by the edge of what is seen: a press lands on the letter that
/// shows there, a press past the words lands at their end, and what shows is what drawing it all
/// anew would show.
#[gpui_kit::test]
fn a_press_in_a_field_a_scroll_took_along_lands_on_the_letter_that_shows_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    const SAID: &str = "a block of a page";
    let block = |at| holding(at, area("page", None, SAID, tall().w_full()));
    let caret_after = |by: &[f32], across: f32, cx: &mut gpui_kit::TestAppContext| {
        let (tree, mut native) = seated(pane((0..ROWS).map(block).collect(), Vec::new()), cx);
        let handle = scroller(&tree, &native);
        let mut near = DrawnNear::new(handle.clone());
        for by in by {
            let was = handle.offset().y;
            let drawn = rows_drawn_by(&tree, &mut native, |native| {
                wheel(native, over_the_rows(), *by)
            });
            near.assert_drawn(&drawn, was, *by);
        }
        let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, Vec::<String>::new(), "scrolled by {by:?}");
        let row = handle.bounds_for_item(5).expect("the row") + handle.offset();
        native.simulate_click(
            point(row.left() + px(across), row.center().y),
            Default::default(),
        );
        native.run_until_parked();
        let here = [
            named_id("page"),
            named_id("rows"),
            named_id(&key(5)),
            named_id("page"),
        ];
        native.update(|window, cx| {
            let said = tree.read(cx).fields[&here[..]].presentation(window, cx);
            assert!(said.focused, "scrolled by {by:?}");
            said.selection
        })
    };
    let ways: [&[f32]; 4] = [&[], &[-40.], &[-40., -40.], &[-9., -7.3, -90., 30.]];
    let letter = caret_after(ways[0], 40., cx);
    assert!(0 < letter.start && letter.end < SAID.len(), "{letter:?}");
    for by in ways {
        assert_eq!(caret_after(by, 40., cx), letter, "scrolled by {by:?}");
        let end = SAID.len()..SAID.len();
        assert_eq!(caret_after(by, 280., cx), end, "scrolled by {by:?}");
    }
}

#[gpui_kit::test]
fn a_row_a_finger_pulls_aside_goes_with_a_scroll_and_takes_the_pull_where_it_is(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let pulled = |at: usize| {
        let mut row = row(&key(at), RED, 1);
        let hears = interactive(&mut row);
        hears.on_scroll_wheel = Some(31);
        hears.pans = Some(wire::Pans::Left);
        hears.on_pinch = Some(32);
        row
    };
    let rows = (0..ROWS).map(pulled).collect();
    let (tree, mut native) = on_a_phone(pane(rows, Vec::new()), cx);
    let handle = scroller(&tree, &native);
    let mut near = DrawnNear::new(handle.clone());
    let mut scrolled = px(0.);
    for by in [-9., -9., -400., 25.] {
        let was = handle.offset().y;
        let drawn = rows_drawn_by(&tree, &mut native, |native| {
            wheel(native, over_the_rows(), by)
        });
        near.assert_drawn(&drawn, was, by);
        scrolled += px(by);
        assert_eq!(handle.offset().y, scrolled);

        let (taken, pinched) = native.update(|window, cx| {
            let tree = tree.read(cx);
            (tree.sideways(window, cx), tree.pinched(window, cx))
        });
        let view = handle.bounds();
        let about = view.dilate(px(0.5));
        let is_in_sight = |bounds: &gpui_kit::Bounds<Pixels>| bounds.is_contained_within(&about);
        assert!(taken.iter().all(|drag| is_in_sight(&drag.bounds)));
        assert!(pinched.iter().all(is_in_sight));
        let middle = |row| (handle.bounds_for_item(row).expect("a row") + handle.offset()).center();
        for at in (0..ROWS).map(middle).filter(|at| view.contains(at)) {
            assert!(taken.iter().any(|drag| drag.takes(at, px(-30.))), "{at:?}");
            assert!(pinched.iter().any(|over| over.contains(&at)), "{at:?}");
        }
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_change_out_of_sight_is_drawn_and_its_neighbours_are_not(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, mut native) = seated(pane(all_rows(), Vec::new()), cx);
    wheel(&mut native, over_the_rows(), -9.);
    let changed = format!("{}-bar", key(120));
    let green = pane(rows_with(120, row(&key(120), GREEN, 1)), Vec::new());
    let as_it_was = pane(all_rows(), Vec::new());
    let has_the_clip_it_has_now = vec![key(120), changed.clone()];
    for (next, drawn) in [(green, has_the_clip_it_has_now), (as_it_was, vec![changed])] {
        let before = renders(&tree, &native);
        arrives_with_no_input(&tree, &next, &mut native);
        assert_eq!(owners_drawn_since(&before, &tree, &native), drawn);
    }
}

#[gpui_kit::test]
fn words_a_scroll_brings_the_pointer_to_are_drawn_where_they_hold_a_link(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let holds_a_link = |at: &usize| at.is_multiple_of(2);
    let words = |at: usize| {
        let mut words = rich();
        if !holds_a_link(&at)
            && let wire::Node::RichText {
                clickable_ranges, ..
            } = &mut words
        {
            clickable_ranges.clear();
        }
        holding(at, words)
    };
    let rows = (0..ROWS).map(words).collect();
    let (tree, mut native) = seated(pane(rows, Vec::new()), cx);
    let handle = scroller(&tree, &native);
    let row = |at: usize| handle.bounds_for_item(at).expect("a row") + handle.offset();
    let pointed_at = || {
        let mut rows = 0..ROWS;
        let at = rows.find(|at| row(*at).contains(&over_the_rows()));
        at.expect("a row under the pointer")
    };
    native.simulate_mouse_move(over_the_rows(), None, Default::default());
    native.run_until_parked();
    let height = f32::from(row(0).size.height);
    for by in [-1., -1., -2., -1., 2., 3.] {
        let was = pointed_at();
        let drawn = rows_drawn_by(&tree, &mut native, |native| {
            wheel(native, over_the_rows(), by * height)
        });
        let met = BTreeSet::from([was, pointed_at()]);
        let looks_otherwise = met.into_iter().filter(holds_a_link).map(key).collect();
        assert_eq!(drawn, looks_otherwise, "by {by} rows");
    }
}

/// A row that shows outside its own box: a mark above it, and a mark a motion takes further up.
fn reaching(key: &str, colour: u32) -> wire::Node {
    let mark = |name: &str, top: f32| {
        let at = div()
            .absolute()
            .left(px(4.))
            .top(px(top))
            .w(px(20.))
            .h(px(4.));
        container_with_style(
            &format!("{key}-{name}"),
            at.bg(rgb(colour)).style().clone(),
            [],
        )
    };
    let mut rises = mark("rises", -10.);
    interactive(&mut rises).motion = Some(Box::new(wire::Motion {
        repeat: Some(wire::Repeat {
            pose: wire::Pose {
                translate: Some([0., -40.]),
                ..Default::default()
            },
            timing: wire::Timing {
                duration_ms: 1000,
                delay_ms: 0,
                curve: Default::default(),
            },
            ..Default::default()
        }),
        ..Default::default()
    }));
    let mut style = div().relative().w_full().h(px(24.)).flex_none();
    container_with_style(key, style.style().clone(), [mark("mark", -14.), rises])
}

#[gpui_kit::test]
fn what_shows_after_a_scroll_is_what_drawing_it_anew_would_show(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = |changed: Option<(usize, wire::Node)>| {
        let mut rows: Vec<_> = (0..ROWS).map(|at| reaching(&key(at), BLUE)).collect();
        if let Some((at, row)) = changed {
            rows[at] = row;
        }
        pane(rows, Vec::new())
    };
    let first = rows(None);
    let (kept, mut keeps) = seated(first.clone(), cx);
    let (anew, mut draws) = seated(first, cx);
    let check = |step: &str, keeps: &mut VisualTestContext, draws: &mut VisualTestContext| {
        draws.update(crate::render::refresh_and_draw);
        draws.run_until_parked();
        let [kept, anew]: [Shown; 2] = [shown(keeps), shown(draws)];
        assert!(!anew.is_empty(), "{step}: nothing is drawn");
        assert_eq!(kept, anew, "{step}");
    };
    let steps = [
        (None, -9.),
        (None, -31.),
        (Some((2, row(&key(2), GREEN, 4))), -8.),
        (None, 13.),
        (Some((140, row(&key(140), GREEN, 1))), -1500.),
        (None, 5.),
        (None, 700.),
        (Some((30, row(&key(30), GREEN, 9))), -3.),
        (None, 2000.),
        (None, -4000.),
        (None, 6.),
    ];
    for (at, (changed, by)) in steps.into_iter().enumerate() {
        for (tree, native) in [(&kept, &mut keeps), (&anew, &mut draws)] {
            if let Some((row_at, row)) = &changed {
                let next = rows(Some((*row_at, row.clone())));
                arrives_with_no_input(tree, &next, native);
            }
            wheel(native, over_the_rows(), by);
        }
        check(&format!("step {at}, by {by}"), &mut keeps, &mut draws);
    }
}

fn far_and_back(native: &mut VisualTestContext, meanwhile: impl FnOnce(&mut VisualTestContext)) {
    for by in [-60., -60., -400., -9.] {
        wheel(native, over_the_rows(), by);
    }
    meanwhile(native);
    for by in [9., 400., 60., 60.] {
        wheel(native, over_the_rows(), by);
    }
}

#[gpui_kit::test]
fn a_field_scrolled_away_keeps_its_focus_and_takes_what_is_typed(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let field = area("words", None, "", div().w_full().h(px(30.)).style().clone());
    let rows = pane(rows_with(1, holding(1, field)), Vec::new());
    let (tree, mut native) = seated(rows, cx);
    let handle = scroller(&tree, &native);
    let at = handle.bounds_for_item(1).expect("the field's row").center();
    native.simulate_click(at, Default::default());
    native.simulate_input("ada ");
    let typed = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            let field = tree.read(cx).fields.values().next().expect("a field");
            field.presentation(window, cx).value
        })
    };
    far_and_back(&mut native, |native| {
        native.simulate_input("lovelace");
        assert_eq!(typed(native), "ada lovelace");
    });
    native.simulate_input("!");
    assert_eq!(typed(&mut native), "ada lovelace!");
}

#[gpui_kit::test]
fn a_scroll_in_a_row_is_where_it_was_when_the_row_comes_back(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut inner = div().w_full().h(px(40.)).flex_none();
    inner.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let tall = |at: usize| {
        let style = div().w_full().h(px(20.)).flex_none();
        let colour = if at == 3 { BLUE } else { GREEN };
        container_with_style(
            &format!("line-{at}"),
            style.bg(rgb(colour)).style().clone(),
            [],
        )
    };
    let mut column = inner.flex().flex_col();
    let holder = container_with_style(&key(1), column.style().clone(), (0..8).map(tall));
    let (tree, mut native) = seated(pane(rows_with(1, holder), Vec::new()), cx);
    let at = scroller(&tree, &native).bounds_for_item(1).expect("a row");
    wheel(&mut native, at.center(), -60.);
    assert_eq!(painted(BLUE, &mut native), 1, "the row's own scroll moved");
    let before = shown(&mut native);
    far_and_back(&mut native, |native| {
        assert_eq!(painted(BLUE, native), 0, "the row is out of sight");
    });
    assert_eq!(shown(&mut native), before);
}

#[gpui_kit::test]
fn a_press_on_a_row_that_was_scrolled_away_ends_with_its_release(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mut pressed = row(&key(1), RED, 1);
    interactive(&mut pressed).on_click = Some(31);
    let (tree, mut native) = seated(pane(rows_with(1, pressed), Vec::new()), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    let clicks = || {
        let events = events.borrow();
        let clicks = events.iter();
        clicks
            .filter(|event| matches!(event, wire::Event::Click { .. }))
            .count()
    };
    let at = scroller(&tree, &native).bounds_for_item(1).expect("a row");
    let at = at.center();
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    far_and_back(&mut native, |native| {
        native.simulate_mouse_up(over_the_rows(), MouseButton::Left, Default::default());
    });
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_up(at, MouseButton::Left, Default::default());
    assert_eq!(clicks(), 0, "the press ended out of sight");
    native.simulate_click(at, Default::default());
    assert_eq!(clicks(), 1);
}

#[gpui_kit::test]
fn a_row_out_of_sight_that_claims_is_scrolled_to(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, mut native) = seated(pane(all_rows(), Vec::new()), cx);
    let handle = scroller(&tree, &native);
    for (claims, away) in [(120, -9.), (7, 40.), (90, -300.)] {
        wheel(&mut native, over_the_rows(), away);
        let mut row = row(&key(claims), GREEN, 1);
        interactive(&mut row).aria.active_descendant = true;
        let next = pane(rows_with(claims, row), Vec::new());
        arrives_with_no_input(&tree, &next, &mut native);
        let row = handle.bounds_for_item(claims).expect("a row") + handle.offset();
        let view = handle.bounds();
        assert!(
            view.top() <= row.top() && row.bottom() <= view.bottom(),
            "row {claims} stands at {row:?} of {view:?}"
        );
        assert_eq!(painted(GREEN, &mut native), 3, "row {claims} is drawn");
    }
}

#[gpui_kit::test]
fn a_tab_to_a_row_out_of_sight_moves_the_list_to_it_or_not_at_all(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;
    cx.update(gpui_kit::init);
    let mut rows = all_rows();
    for at in [1, 2] {
        let style = div().w_full().flex_none().style().clone();
        let press = handled(&format!("press-{at}"), "Press", at as u64);
        rows[at] = container_with_style(&key(at), style, [press]);
    }
    let window = cx.open_window(size(px(300.), px(400.)), |window, cx| {
        let tree = cx.new(|_| ViewTree::new(pane(rows, Vec::new())).with_keys_grant(true));
        gpui_kit::component::Root::new(tree, window, cx)
    });
    let tree = window
        .read_with(cx, |root, _| root.view().clone())
        .unwrap()
        .downcast::<ViewTree>()
        .unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let first = tree
        .read_with(&native, |tree, _| tree.view_focus_targets.get(&1).cloned())
        .expect("the first of them is drawn");
    native.update(|window, cx| first.focus(window, cx));
    for by in [-60., -60., -400.] {
        wheel(&mut native, over_the_rows(), by);
    }
    let handle = scroller(&tree, &native);
    let was = handle.offset().y;
    assert!(was < px(-500.), "the rows went by, to {was:?}");
    native.simulate_keystrokes("tab");
    assert_eq!(
        holder(&tree, &mut native),
        Some(2),
        "the keys went on from there"
    );
    let now = handle.offset().y;
    assert!(
        now == was || shown_on_the_way(now, &handle).contains(&key(2)),
        "the list went from {was:?} to {now:?}"
    );
}

#[gpui_kit::test]
fn words_selected_as_the_rows_scroll_are_those_between_its_ends(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, mut native) = seated(pane(lines(), Vec::new()), cx);
    let handle = scroller(&tree, &native);
    let line_at = |at: usize, handle: &ScrollHandle| {
        let row = handle.bounds_for_item(at).expect("a row") + handle.offset();
        point(row.left() + px(1.), row.center().y)
    };
    wheel(&mut native, over_the_rows(), -900.);
    let from = line_at(50, &handle);
    native.simulate_mouse_move(from, None, Default::default());
    native.simulate_mouse_down(from, MouseButton::Left, Default::default());
    for by in [-300., -9., 1100., -9.] {
        wheel(&mut native, over_the_rows(), by);
    }
    let to = line_at(12, &handle);
    native.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    native.run_until_parked();
    native.simulate_mouse_up(to, MouseButton::Left, Default::default());
    let copied = native.update(crate::render::pointer::selected_text);
    let expected: Vec<_> = (12..50).map(|at| format!("word{at}")).collect();
    assert_eq!(copied.split_whitespace().collect::<Vec<_>>(), expected);
}

#[gpui_kit::test]
fn a_held_finger_selects_the_word_a_scroll_has_there_and_the_rows_draw_while_it_is_selected(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (tree, mut native) = on_a_phone(pane(lines(), Vec::new()), cx);
    let handle = scroller(&tree, &native);
    for by in [-300., -45.] {
        wheel(&mut native, over_the_rows(), by);
    }
    let row_at = |at: usize| handle.bounds_for_item(at).expect("a row") + handle.offset();
    let is_held = |at: &usize| row_at(*at).contains(&point(px(1.), px(280.)));
    let held = (0..ROWS).find(is_held).expect("a row under the finger");
    let at = point(px(1.), row_at(held).center().y);
    held_past_long_press(&mut native, at);
    finger(&mut native, gpui_kit::TouchPhase::Ended, at);
    let selected = |native: &mut VisualTestContext| {
        native.update(|window, cx| {
            gpui_kit::base::TextSelection::selected_text(window, cx).to_string()
        })
    };
    assert_eq!(selected(&mut native), format!("word{held}"));
    for by in [-9., 20.] {
        let was = handle.offset().y;
        let drawn = rows_drawn_by(&tree, &mut native, |native| {
            wheel(native, over_the_rows(), by)
        });
        let shown = shown_on_the_way(was, &handle);
        assert!(shown.is_subset(&drawn), "scrolled by {by}: {drawn:?}");
        assert_eq!(selected(&mut native), format!("word{held}"));
    }
}

fn tops(colour: u32, native: &mut VisualTestContext) -> Vec<gpui_kit::ScaledPixels> {
    let colour = Some(rgb(colour).into());
    let shown = shown(native).into_iter();
    let shown = shown.filter(|(.., ground)| *ground == colour);
    shown.map(|(bounds, ..)| bounds.top()).collect()
}

#[gpui_kit::test]
fn what_leaves_a_row_sets_off_from_where_a_scroll_had_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let timing = wire::Timing {
        duration_ms: 200,
        ..Default::default()
    };
    let mut leaves = row(&key(7), BLUE, 1);
    interactive(&mut leaves).motion = Some(Box::new(wire::Motion {
        exit: Some(wire::Exit {
            timing: timing.clone(),
            ..Default::default()
        }),
        ..Default::default()
    }));
    let mut without_it = all_rows();
    without_it.remove(7);
    let flies = moving(
        "face",
        div().w(px(20.)).h(px(20.)).bg(rgb(BLUE)),
        wire::Motion {
            moves: Some(wire::Moves {
                timing,
                name: Some("face".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        Vec::new(),
    );
    let elsewhere = pane(all_rows(), vec![flies.clone()]);
    for (held, next) in [
        (leaves, pane(without_it, Vec::new())),
        (holding(7, flies), elsewhere),
    ] {
        let (tree, mut native) = seated(pane(rows_with(7, held), Vec::new()), cx);
        wheel(&mut native, over_the_rows(), -10.);
        let drawn = rows_drawn_by(&tree, &mut native, |native| {
            wheel(native, over_the_rows(), -10.)
        });
        assert!(!drawn.contains(&key(7)), "it stays in sight: {drawn:?}");
        let before = tops(BLUE, &mut native);
        assert_eq!(before.len(), 1);
        arrives_with_no_input(&tree, &next, &mut native);
        assert_eq!(tops(BLUE, &mut native), before);
    }
}

#[gpui_kit::test]
fn what_is_on_its_way_out_of_the_rows_goes_with_a_scroll(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let leaves = |key: &str| {
        let mut leaves = row(key, BLUE, 1);
        interactive(&mut leaves).motion = Some(Box::new(wire::Motion {
            exit: Some(wire::Exit {
                timing: wire::Timing {
                    duration_ms: 200,
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        }));
        leaves
    };
    let mut without_it = all_rows();
    without_it.remove(7);
    let emptied = container_with_style(&key(7), div().h(px(40.)).style().clone(), []);
    for (held, next) in [
        (leaves(&key(7)), without_it),
        (holding(7, leaves("held")), rows_with(7, emptied)),
    ] {
        let (tree, mut native) = seated(pane(rows_with(7, held), Vec::new()), cx);
        let before = tops(BLUE, &mut native);
        assert_eq!(before.len(), 1);
        arrives_with_no_input(&tree, &pane(next, Vec::new()), &mut native);
        assert_eq!(tops(BLUE, &mut native), before);
        wheel(&mut native, over_the_rows(), -10.);
        let scale = native.update(|window, _| window.scale_factor());
        let gone_up = [before[0] - px(10.).scale(scale)];
        assert_eq!(tops(BLUE, &mut native), gone_up);
    }
}

#[gpui_kit::test]
fn a_reader_is_told_where_each_row_is_after_a_scroll(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let named = |at: usize| {
        let mut row = row(&key(at), RED, 1);
        let interactivity = interactive(&mut row);
        interactivity.role = Some(gpui_kit::Role::ListItem);
        interactivity.aria.label = Some(key(at).into());
        row
    };
    let first = pane((0..ROWS).map(named).collect(), Vec::new());
    let (_kept, mut keeps) = seated(first.clone(), cx);
    let (_anew, mut draws) = seated(first, cx);
    for native in [&mut keeps, &mut draws] {
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
    }
    let told = |native: &mut VisualTestContext| {
        let json = native.update(|window, _| window.debug_a11y_tree_json());
        let tree: serde_json::Value = serde_json::from_str(&json.expect("a tree")).unwrap();
        let nodes = tree["nodes"].as_object().unwrap().values();
        let mut told: Vec<_> = nodes
            .map(|node| {
                (
                    node["aria"]["label"].to_string(),
                    node["bounds"].to_string(),
                )
            })
            .collect();
        told.sort();
        told
    };
    for by in [-9., -7.3, -900., 13., 400.] {
        for native in [&mut keeps, &mut draws] {
            wheel(native, over_the_rows(), by);
        }
        draws.update(crate::render::refresh_and_draw);
        let (kept, anew) = (told(&mut keeps), told(&mut draws));
        assert_eq!(
            kept.iter().filter(|(row, _)| row.contains("row-")).count(),
            ROWS
        );
        assert_eq!(kept, anew, "scrolled by {by}");
    }
}

#[gpui_kit::test]
fn a_scroll_by_part_of_a_pixel_slides_no_row(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let slides = |at: usize| {
        let mut row = row(&key(at), RED, 1);
        interactive(&mut row).motion = Some(Box::new(wire::Motion {
            moves: Some(wire::Moves {
                timing: wire::Timing {
                    duration_ms: 200,
                    delay_ms: 0,
                    curve: Default::default(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }));
        row
    };
    let (tree, mut native) = seated(pane((0..ROWS).map(slides).collect(), Vec::new()), cx);
    let frames_to_rest = |native: &mut VisualTestContext| {
        (0..100)
            .take_while(|_| {
                let clock = native.executor();
                clock.advance_clock(std::time::Duration::from_millis(10));
                native.run_until_parked();
                native.simulate_scheduled_frame()
            })
            .count()
    };
    let opening = frames_to_rest(&mut native);
    assert!(opening < 100, "the pane never comes to rest");
    for by in [-9., -7.3, -0.4, 5.8] {
        wheel(&mut native, over_the_rows(), by);
        let drawn = rows_drawn_by(&tree, &mut native, |native| {
            assert!(frames_to_rest(native) < 100, "{by}: the rows never rest");
        });
        assert_eq!(drawn, BTreeSet::new(), "scrolled by {by}");
    }
}

fn holding(at: usize, held: wire::Node) -> wire::Node {
    container_with_style(&key(at), div().w_full().flex_none().style().clone(), [held])
}

#[gpui_kit::test]
fn the_row_that_is_typed_into_goes_with_each_scroll(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let field = area("words", None, "", div().w_full().h(px(30.)).style().clone());
    let rows = pane(rows_with(1, holding(1, field)), Vec::new());
    let (tree, mut native) = seated(rows, cx);
    let handle = scroller(&tree, &native);
    let at = handle.bounds_for_item(1).expect("the field's row").center();
    native.simulate_click(at, Default::default());
    native.run_until_parked();
    let mut near = DrawnNear::new(handle.clone());
    for by in [-60., -60., -400., -9., -300., 9.] {
        let was = handle.offset().y;
        let mut drawn = rows_drawn_by(&tree, &mut native, |native| {
            wheel(native, over_the_rows(), by)
        });
        assert!(drawn.remove(&key(1)), "scrolled by {by}");
        near.assert_drawn(&drawn, was, by);
    }
}

fn press_enter(native: &mut VisualTestContext) {
    native.update(|window, cx| {
        let keystroke = Keystroke::parse("enter").unwrap();
        window.dispatch_keystroke(keystroke.clone(), cx);
        let released = gpui_kit::KeyUpEvent { keystroke };
        window.dispatch_event(gpui_kit::PlatformInput::KeyUp(released), cx);
    });
}

fn press_as_a_reader(native: &mut VisualTestContext) {
    use gpui_kit::accesskit::{Action, ActionRequest, NodeId, TreeId};
    native.update(|window, cx| {
        let json = window.debug_a11y_tree_json().expect("a tree");
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let mut nodes = tree["nodes"].as_object().unwrap().values();
        let button = nodes.find(|node| node["aria"]["label"] == "Press");
        let id = button.expect("the button is told")["accesskit_id"].as_str();
        let press = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: NodeId(id.unwrap().parse().unwrap()),
            data: None,
        };
        window.simulate_a11y_action(press, cx);
    });
}

#[gpui_kit::test]
fn a_press_that_no_pointer_made_tells_where_the_button_is_now(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    for press in [press_enter, press_as_a_reader] {
        let mut pressed = button("press", "Press");
        interactive(&mut pressed).on_click = Some(31);
        let rows = pane(rows_with(1, holding(1, pressed)), Vec::new());
        let (tree, mut native) = seated(rows, cx);
        let (events, _subscription) = emitted(&tree, &mut native);
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
        native.update(|window, cx| {
            window.focus_next(cx);
            crate::render::draw_frame(window, cx);
        });
        let told = |native: &mut VisualTestContext| {
            events.borrow_mut().clear();
            press(native);
            native.run_until_parked();
            let events = events.borrow();
            let clicks: Vec<_> = (events.iter())
                .filter(|event| matches!(event, wire::Event::Click { .. }))
                .map(|event| format!("{event:?}"))
                .collect();
            assert_eq!(clicks.len(), 1, "one press");
            clicks
        };
        let in_sight = told(&mut native);
        for by in [-60., -60., -400.] {
            wheel(&mut native, over_the_rows(), by);
        }
        let away = told(&mut native);
        native.update(crate::render::refresh_and_draw);
        assert_eq!(away, told(&mut native), "as drawn anew where it is");
        assert_ne!(away, in_sight, "the row went by");
    }
}

#[gpui_kit::test]
fn a_mark_with_no_height_hears_that_it_came_in_sight(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let wide = || crate::render::test_style(div().w_full().style().clone());
    let mark = wire::Node::Sensor {
        id: named_id("mark"),
        on_bounds: Some(41),
        style: wide(),
        child: Box::new(container_with_style(
            "nothing",
            div().w_full().style().clone(),
            [],
        )),
    };
    let rows = pane(rows_with(100, holding(100, mark)), Vec::new());
    let (tree, mut native) = seated(rows, cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    let heard = |events: &[wire::Event]| {
        let told = events.iter();
        told.filter(|event| matches!(event, wire::Event::Bounds { handler: 41, .. }))
            .count()
    };
    for by in [-9., -60.] {
        wheel(&mut native, over_the_rows(), by);
    }
    assert_eq!(heard(&events.borrow()), 0, "it is out of sight");
    let handle = scroller(&tree, &native);
    let at = handle.bounds_for_item(100).expect("a row") + handle.offset();
    assert_eq!(at.size.height, px(0.));
    let by = over_the_rows().y - at.top();
    wheel(&mut native, over_the_rows(), f32::from(by));
    assert_eq!(heard(&events.borrow()), 1);
}

#[cfg(feature = "door")]
#[gpui_kit::test]
fn the_door_presses_and_types_in_rows_out_of_sight(cx: &mut gpui_kit::TestAppContext) {
    use crate::ax::{inspect::Ask, tests::asked};
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ax::natives::serve(cx);
    });
    let mut rows = all_rows();
    for at in [1, 120] {
        let mut press = button(&format!("press-{at}"), "Press");
        interactive(&mut press).on_click = Some(at as u32);
        rows[at] = holding(at, press);
    }
    let field = area("words", None, "", div().w_full().h(px(30.)).style().clone());
    rows[60] = holding(60, field);
    let (tree, mut native) = seated(pane(rows, Vec::new()), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    for by in [-60., -60., -400.] {
        wheel(&mut native, over_the_rows(), by);
    }
    let window = native.update(|window, _| window.window_handle());
    let seat = || (window, "tasks", tree.clone());
    for at in [120, 1] {
        let press = serde_json::json!({ "id": format!("press-{at}") });
        let press = Ask::Press(serde_json::from_value(press).unwrap());
        let (status, words) = asked(press, seat(), cx);
        assert_eq!(status, 200, "row {at}: {words}");
        let pressed = std::mem::take(&mut *events.borrow_mut()).into_iter();
        let pressed: Vec<_> = pressed
            .filter_map(|event| match event {
                wire::Event::Click { handler, .. } => Some(handler),
                _ => None,
            })
            .collect();
        assert_eq!(pressed, [at as u32]);
    }
    let words = serde_json::json!({ "id": "words", "text": "ada" });
    let typed = Ask::Type(serde_json::from_value(words).unwrap());
    let (status, words) = asked(typed, seat(), cx);
    assert_eq!(status, 200, "{words}");
    let written = native.update(|window, cx| {
        let field = tree.read(cx).fields.values().next().expect("a field");
        field.presentation(window, cx).value
    });
    assert_eq!(written, "ada");
}
