//! A field that grows with its text is as tall as the rows the text wraps to, and draws no scroll
//! bar, in every frame it is drawn in. One whose lines do not wrap has its bar under its last row,
//! and shows the start of its text until it holds the keyboard.
use super::*;
use crate::render::inputs::Engine;
use crate::session::TextSize;
use gpui_kit::base::input::TextareaState;

const PARAGRAPH: &str = "한 가지가 더 있습니다. ‘사람끼리의 DM은 암호화한다’는 규칙이 지금은 화면에만 있습니다. 암호화가 이미 시작된 방이라면 프로그램도 보통 글을 거절하지만, 시작되기 전에는 화면만 막고 있습니다. 다른 네트워크에서 오는 글은 우리 화면을 거치지 않으므로, 화면에 있는 규칙으로는 막을 수 없습니다.";
const BODY: f32 = 13. / 16.;

fn opened(
    cx: &mut gpui_kit::TestAppContext,
    room: gpui_kit::Size<gpui_kit::Pixels>,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::configure_native_theme(cx);
    });
    let window = cx.open_window(room, |_, _| ViewTree::new(container("empty", [])));
    let tree = window.root(cx).unwrap();
    let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    (tree, native)
}

fn paragraph(key: &str, width: gpui_kit::Length) -> wire::Node {
    let mut style = div().text_size(gpui_kit::rems(BODY));
    style.style().size.width = Some(width);
    area(key, None, PARAGRAPH, style.style().clone())
}

fn column(key: &str, rows: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    let mut style = div().flex().flex_col().items_start();
    container_with_style(key, style.style().clone(), rows)
}

fn columns_over_marks(width: f32) -> wire::Node {
    let cells = (0..3).map(|cell| {
        let mut style = div().flex_grow(1.).min_w_0();
        style.style().flex_basis = Some(px(0.).into());
        let words = paragraph("words", gpui_kit::relative(1.).into());
        let below = container(&format!("below-{cell}"), []);
        container_with_style(
            &format!("cell-{cell}"),
            style.style().clone(),
            [words, below],
        )
    });
    let mut style = div().w(px(width)).flex().items_start();
    container_with_style("columns", style.style().clone(), cells)
}

fn areas(tree: &Entity<ViewTree>, cx: &App) -> Vec<Entity<TextareaState>> {
    (tree.read(cx).fields.values())
        .filter_map(|field| match &field.engine {
            Engine::Area(state) => Some(state.clone()),
            Engine::Line(_) => None,
        })
        .collect()
}

fn with_a_bar_and_of_other_rows(
    tree: &Entity<ViewTree>,
    window: &Window,
    cx: &App,
) -> (usize, usize) {
    let bars = (window.painted_quads().into_iter())
        .filter(|quad| quad.background.as_solid().is_some_and(|color| color.a > 0.))
        .count();
    let mistaken = (areas(tree, cx).into_iter())
        .filter(|state| {
            let state = state.read(cx);
            (state.row_bounds(0)).is_some_and(|rows| {
                let short = rows.size.height - state.input_bounds().size.height;
                short.abs() * 2. > state.line_height().expect("a line is drawn")
            })
        })
        .count();
    (bars, mistaken)
}

fn in_its_first_frame(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    root: wire::Node,
) -> (usize, usize) {
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(root, &[], cx));
        crate::render::draw_frame(window, cx);
        with_a_bar_and_of_other_rows(tree, window, cx)
    })
}

fn once_settled(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> (usize, usize) {
    for _ in 0..4 {
        native.update(|window, cx| {
            window.simulate_next_frame(cx);
            crate::render::refresh_and_draw(window, cx);
        });
    }
    native.update(|window, cx| with_a_bar_and_of_other_rows(tree, window, cx))
}

#[gpui_kit::test]
fn a_wrapped_paragraph_fits_its_box_at_any_scale_and_text_size(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, size(px(1400.), px(20000.)));
    let capped = {
        let mut style = div().w(px(200.)).max_h(px(60.));
        area("capped", None, PARAGRAPH, style.style().clone())
    };
    in_its_first_frame(&tree, &mut native, capped);
    let (bars, _) = once_settled(&tree, &mut native);
    assert_eq!(bars, 1, "a field past its cap draws its bar");
    let (mut first, mut settled) = (Vec::new(), Vec::new());
    for twelfths in 12..=36 {
        let scale = twelfths as f32 / 12.;
        native.simulate_scale_factor_change(scale);
        for points in [15, 16, 17, 19, 21, 23] {
            native.update(|_, cx| cx.set_global(TextSize::of_points(Some(points))));
            let key = format!("{twelfths}-{points}");
            let widths = (1..=12).map(|step| 90. * step as f32);
            let rows = widths
                .map(|width| paragraph(&format!("{key}-{width}"), px(width).into()))
                .collect::<Vec<_>>();
            let drawn = in_its_first_frame(&tree, &mut native, column(&key, rows));
            if drawn != (0, 0) {
                first.push((twelfths, points, drawn));
            }
            let drawn = once_settled(&tree, &mut native);
            if drawn != (0, 0) {
                settled.push((twelfths, points, drawn));
            }
        }
    }
    assert!(
        first.is_empty() & settled.is_empty(),
        "as (scale in twelfths, text size, (with a bar, of other rows)): once settled {settled:?}, in the first frame {first:?}"
    );
}

#[gpui_kit::test]
fn a_paragraph_in_a_list_fits_its_box_in_every_frame(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, size(px(800.), px(400.)));
    native.simulate_scale_factor_change(13. / 12.);
    native.update(|_, cx| cx.set_global(TextSize::of_points(Some(16))));
    let page = |width: f32| {
        let rows = (0..12)
            .map(|row| {
                let mut style = div().w_full().px(px(row as f32 * 9.));
                let words = paragraph("words", gpui_kit::relative(1.).into());
                container_with_style(&format!("row-{row}"), style.style().clone(), [words])
            })
            .collect::<Vec<_>>();
        let list = super::variable_list::variable_list_node(12, wire::ListAlignment::Top, 0, rows);
        let mut style = div().w(px(width)).h(px(400.));
        container_with_style("page", style.style().clone(), [list])
    };
    let mut drawn = Vec::new();
    for width in [640., 520., 733., 410., 640.] {
        drawn.push(in_its_first_frame(&tree, &mut native, page(width)));
    }
    for _ in 0..30 {
        drawn.push(native.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                let list = tree.variable_lists.values().next().expect("the list");
                list.state.scroll_by(px(60.));
                cx.notify();
            });
            crate::render::draw_frame(window, cx);
            with_a_bar_and_of_other_rows(&tree, window, cx)
        }));
    }
    assert!(
        drawn
            .iter()
            .all(|(bars, mistaken)| (*bars <= 1) & (*mistaken == 0)),
        "frame by frame, as (with a bar, the list's own among them, of other rows): {drawn:?}"
    );
}

#[gpui_kit::test]
fn a_paragraph_fits_its_box_as_its_width_grows_and_shrinks(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, size(px(900.), px(4000.)));
    let mut wrong = Vec::new();
    for width in (600..900).chain((600..900).rev()) {
        let first = in_its_first_frame(&tree, &mut native, columns_over_marks(width as f32));
        let settled = once_settled(&tree, &mut native);
        if (first, settled) != ((0, 0), (0, 0)) {
            wrong.push((width, first, settled));
        }
    }
    assert!(
        wrong.is_empty(),
        "as (width, its first frame, once settled), each (with a bar, of other rows): {wrong:?}"
    );
}

#[gpui_kit::test]
fn a_paragraph_with_a_drawn_mention_fits_its_box_in_its_first_frame(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, size(px(900.), px(4000.)));
    let words = "@Ada 다른 네트워크에서 오는 글은 우리 화면을 거치지 않으므로, 화면에 있는 규칙으로는 막을 수 없습니다.";
    let narrower_than_the_mention = [60., 80., 95., 99., 101.];
    let widths = (0..40).map(|step| 200. + 5. * step as f32);
    let widths = widths.chain(narrower_than_the_mention);
    let rows = widths.map(|width| {
        let mut style = div().w(px(width)).text_size(gpui_kit::rems(BODY));
        let key = format!("words-{width}");
        let mut field = area(&key, None, words, style.style().clone());
        let wire::Node::Field {
            tokens,
            drawn_tokens,
            children,
            ..
        } = &mut field
        else {
            unreachable!()
        };
        *tokens = vec![wire::TextToken {
            range: (0..4).into(),
            id: "<@7>".into(),
        }]
        .into();
        *drawn_tokens = vec!["<@7>".to_owned()].into();
        let mut pill = div().w(px(90.)).h(px(12.));
        *children = vec![container_with_style("pill", pill.style().clone(), [])];
        field
    });
    let first = in_its_first_frame(&tree, &mut native, column("rows", rows));
    let settled = once_settled(&tree, &mut native);
    assert_eq!(
        (first, settled),
        ((0, 0), (0, 0)),
        "(with a bar, of other rows) in the first frame, once settled"
    );
}

#[gpui_kit::test]
fn a_focused_paragraph_is_as_tall_as_its_place(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::configure_native_theme(cx);
    });
    let window = cx.open_window(size(px(900.), px(2000.)), |_, cx| {
        super::floating::Pane(cx.new(|_| ViewTree::new(columns_over_marks(600.))))
    });
    let tree = (window.root(cx).unwrap()).read_with(cx, |pane, _| pane.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let mut wrong = Vec::new();
    for cell in 0..3 {
        let state = native.update(|window, cx| {
            let mut areas = areas(&tree, cx);
            areas.sort_by_key(|state| f32::from(state.read(cx).input_bounds().left()) as i32);
            let state = areas.swap_remove(cell);
            state.update(cx, |state, cx| state.focus(window, cx));
            state
        });
        once_settled(&tree, &mut native);
        assert!(tree.read_with(&native, |tree, _| tree.floating.strong_count() > 0));
        let below = crate::render::view_id(format!("below-{cell}"));
        let mismatch = |window: &mut Window, cx: &App| {
            let state = state.read(cx);
            let rows = state.row_bounds(0).expect("a line is drawn").bottom();
            let place = window.find(below.clone()).bounds().top();
            let line = state.line_height().expect("a line is drawn");
            ((rows - place).abs() * 2. > line).then_some((rows, place))
        };
        for width in 600..900 {
            let drawn = native.update(|window, cx| {
                let root = columns_over_marks(width as f32);
                tree.update(cx, |tree, cx| tree.replace(root, &[], cx));
                crate::render::draw_frame(window, cx);
                mismatch(window, cx)
            });
            wrong.extend(drawn.map(|drawn| (cell, width, drawn)));
        }
        native.simulate_input(&" 글을 더 적습니다.".repeat(8));
        once_settled(&tree, &mut native);
        let typed = native.update(|window, cx| mismatch(window, cx));
        assert_eq!(typed, None, "what is below moves for the rows typed");
    }
    assert!(
        wrong.is_empty(),
        "as (column, width, (where its rows end, where its place ends)): {wrong:?}"
    );
}

const FITS: &str = "fn main() {\n    open();\n}";
const RUNS_PAST: &str = "fn main() {\n    open(\"a line that is longer than the field is wide, so it runs past the edge and scrolls\");\n}";

fn code(key: &str, text: &str) -> wire::Node {
    let mut style = (div().w(px(400.)))
        .text_size(gpui_kit::rems(BODY))
        .whitespace_nowrap();
    area(key, None, text, style.style().clone())
}

/// How far the sideways bar of the one field drawn lies under its last row, or none where it draws
/// no such bar.
fn bar_under_the_last_row(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> Option<f32> {
    once_settled(tree, native);
    native.update(|window, cx| {
        let state = areas(tree, cx).pop().expect("the field");
        let state = state.read(cx);
        let last_row = state.value().lines().count() - 1;
        let rows = state.row_bounds(last_row).expect("the last row is drawn");
        let rows_end = f32::from(rows.bottom());
        let field_end = f32::from(state.input_bounds().bottom());
        let bar = (window.painted_quads().into_iter())
            .filter(|quad| quad.background.as_solid().is_some_and(|color| color.a > 0.))
            .find(|quad| quad.bounds.size.width > quad.bounds.size.height);
        let under = bar.map(|bar| bar.bounds.top().as_f32() / window.scale_factor() - rows_end);
        if under.is_none() {
            assert!(field_end - rows_end < 1., "no room is left where no bar is");
        }
        under
    })
}

#[gpui_kit::test]
fn a_line_past_the_edge_brings_a_bar_that_lies_under_the_last_row(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, size(px(900.), px(900.)));
    for scale in [1., 1.25, 1.5, 2.] {
        native.simulate_scale_factor_change(scale);
        in_its_first_frame(&tree, &mut native, code(&format!("fits-{scale}"), FITS));
        assert_eq!(bar_under_the_last_row(&tree, &mut native), None);
        let past = code(&format!("past-{scale}"), RUNS_PAST);
        in_its_first_frame(&tree, &mut native, past);
        let under = bar_under_the_last_row(&tree, &mut native).expect("a bar is drawn");
        assert!(
            under >= 0.,
            "the bar lies {under} under the last row at {scale}"
        );
    }
}

#[gpui_kit::test]
fn a_line_wider_than_the_longest_by_bytes_makes_room_for_its_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, size(px(900.), px(900.)));
    let most_bytes = "가".repeat(29);
    let widest = "x".repeat(84);
    assert!(most_bytes.len() > widest.len());
    let text = format!("{most_bytes}\n{widest}");
    in_its_first_frame(&tree, &mut native, code("mixed", &text));
    let under = bar_under_the_last_row(&tree, &mut native).expect("a bar is drawn");
    assert!(under >= 0., "the bar lies {under} under the last row");
}

#[gpui_kit::test]
fn a_capped_field_scrolled_to_its_end_or_to_its_caret_shows_its_last_row_above_its_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, size(px(900.), px(900.)));
    let text = [RUNS_PAST; 8].join("\n");
    let capped = |key: &str| {
        let mut style = (div().w(px(400.)).max_h(px(120.)))
            .text_size(gpui_kit::rems(BODY))
            .whitespace_nowrap();
        area(key, None, &text, style.style().clone())
    };
    in_its_first_frame(&tree, &mut native, capped("scrolled"));
    native.update(|_, cx| {
        let state = areas(&tree, cx).pop().expect("the field");
        let past_the_end = gpui_kit::point(px(0.), px(-10_000.));
        state.update(cx, |state, cx| state.set_scroll_offset(past_the_end, cx));
    });
    let under = bar_under_the_last_row(&tree, &mut native).expect("a bar is drawn");
    assert!(
        under >= 0.,
        "scrolled, the bar lies {under} under the last row"
    );
    in_its_first_frame(&tree, &mut native, capped("typed-in"));
    native.update(|window, cx| {
        let state = areas(&tree, cx).pop().expect("the field");
        let last_row = gpui_kit::base::input::Position::new(text.lines().count() as u32 - 1, 0);
        state.update(cx, |state, cx| {
            state.set_cursor_position(last_row, window, cx)
        });
    });
    let under = bar_under_the_last_row(&tree, &mut native).expect("a bar is drawn");
    assert!(
        under >= 0.,
        "at the caret, the bar lies {under} under the last row"
    );
}

#[gpui_kit::test]
fn a_field_shows_the_start_of_its_text_until_it_holds_the_keyboard(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, size(px(900.), px(900.)));
    let handed = |times: u64, long: usize| {
        let mut style = (div().w(px(400.)).max_h(px(120.)))
            .text_size(gpui_kit::rems(BODY))
            .whitespace_nowrap();
        let past_the_edge = "x".repeat(84 * long);
        let text = format!("{}\n{past_the_edge}", [FITS; 8].join("\n"));
        let mut field = area("read", None, &text, style.style().clone());
        if let wire::Node::Field { generation, .. } = &mut field {
            *generation = times;
        }
        field
    };
    let scrolled = |native: &mut gpui_kit::VisualTestContext| {
        once_settled(&tree, native);
        native.update(|_, cx| {
            let state = areas(&tree, cx).pop().expect("the field");
            state.read(cx).scroll_offset()
        })
    };
    let start = gpui_kit::point(px(0.), px(0.));
    in_its_first_frame(&tree, &mut native, handed(1, 1));
    assert_eq!(scrolled(&mut native), start, "handed its first text");
    for times in 2..=3 {
        native.update(|window, cx| window.blur(cx));
        in_its_first_frame(&tree, &mut native, handed(times, 2));
        assert_eq!(
            scrolled(&mut native),
            start,
            "handed its text {times} times"
        );
        native.update(|window, cx| {
            let state = areas(&tree, cx).pop().expect("the field");
            state.update(cx, |state, cx| state.focus(window, cx));
        });
        let caret = scrolled(&mut native);
        assert!(
            (caret.x < px(0.)) & (caret.y < px(0.)),
            "its caret, at the end, is in view each time it takes the keyboard: {caret:?}"
        );
    }
}
