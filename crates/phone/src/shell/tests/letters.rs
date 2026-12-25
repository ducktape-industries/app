//! The phone's screens at large text sizes, on a large phone and a small one: no words run to the
//! window's edge, and none are drawn over others.
use super::*;
use ducktape_host::session::{AccountStep, TextSize};
use gpui_kit::{Bounds, Pixels, size};

const PHONES: [[f32; 2]; 2] = [[390., 844.], [375., 667.]];
const SIZES: [u64; 3] = [23, 33, 53];

/// Its numbers pass under the one in its middle, whose line is as wide as the ruler.
const RULER: &str = "account/text-size";

type Painted = Vec<(String, Bounds<Pixels>)>;

fn over_others(painted: &Painted) -> impl Iterator<Item = String> {
    painted.iter().enumerate().flat_map(|(at, (words, place))| {
        painted[at + 1..].iter().filter_map(move |(other, beside)| {
            let shared = place.intersect(beside).size;
            let over = shared.width > px(1.) && shared.height > px(1.);
            over.then(|| format!("{words:?} and {other:?} share {shared:?}"))
        })
    })
}

/// What a person who reads `cx`'s window cannot: words at its edge, and, with nothing standing over
/// the page, words over words.
fn crowded(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(ducktape_host::render::draw_frame);
    let (painted, edge) = cx.update(|window, _| {
        let words = window.painted_words();
        let words = words.map(|(words, place)| (words.to_string(), place));
        (words.collect::<Painted>(), window.viewport_size().width)
    });
    let at_the_edge = painted.iter().filter(|(_, place)| place.right() >= edge);
    let mut crowded: Vec<String> = at_the_edge
        .map(|(words, place)| format!("{words:?} runs to the edge at {place:?}"))
        .collect();
    let covered = ["sheet", "alert", "consent"].map(|cover| cx.debug_bounds(cover).is_some());
    if covered == [false; 3] {
        let ruler = cx.debug_bounds(RULER).unwrap_or_default();
        let (_, painted) = (painted.into_iter())
            .partition::<Painted, _>(|(_, place)| ruler.contains(&place.center()));
        crowded.extend(over_others(&painted));
    }
    crowded
}

fn all_have_room(
    walk: fn(&Entity<Root>, &mut VisualTestContext, screens::Visit<'_>),
    cx: &mut TestAppContext,
) {
    let (root, _, cx) = phone(cx);
    let mut found = Vec::new();
    for [width, height] in PHONES {
        cx.simulate_resize(size(px(width), px(height)));
        for points in SIZES {
            cx.update(|window, cx| {
                cx.set_global(TextSize::of_points(Some(points)));
                window.refresh();
            });
            walk(&root, cx, &mut |place, cx| {
                let crowded = crowded(cx).into_iter();
                found
                    .extend(crowded.map(|said| format!("{width} wide, {points}, {place}: {said}")));
            });
            root.update(cx, |root, cx| {
                root.sheet = None;
                cx.notify();
            });
            run_out(cx);
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[gpui_kit::test]
fn every_tab_and_sheet_has_room_for_large_letters(cx: &mut TestAppContext) {
    all_have_room(screens::tabs_and_sheets, cx);
}

#[gpui_kit::test]
fn a_networks_page_and_its_sheets_have_room_for_large_letters(cx: &mut TestAppContext) {
    all_have_room(screens::a_networks_page_and_its_sheets, cx);
}

#[gpui_kit::test]
fn every_join_step_has_room_for_large_letters(cx: &mut TestAppContext) {
    all_have_room(screens::the_steps_of_joining, cx);
}

#[gpui_kit::test]
fn a_name_goes_on_to_a_second_line_once_the_letters_are_large(cx: &mut TestAppContext) {
    let (_, _, cx) = phone(cx);
    cx.simulate_resize(size(px(375.), px(667.)));
    click("tab/account", cx);
    let lines = |cx: &mut VisualTestContext| {
        run_out(cx);
        let row = cx
            .debug_bounds("account/add-network/title")
            .expect("no row to add a network");
        let [_, line] = cx.update(|_, cx| look::Letters::chosen(cx).of(look::BODY));
        (row.size.height / line).round()
    };
    assert_eq!(lines(cx), 1.);
    cx.update(|window, cx| {
        cx.set_global(TextSize::of_points(Some(53)));
        window.refresh();
    });
    assert_eq!(lines(cx), 2.);
}

#[gpui_kit::test]
fn the_keys_reach_what_large_letters_push_below_the_window(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    cx.simulate_resize(size(px(375.), px(667.)));
    click("tab/account", cx);
    cx.update(|window, cx| {
        cx.set_global(TextSize::of_points(Some(53)));
        window.refresh();
    });
    run_out(cx);
    told::tab_to("TextInput Program memory, MiB", cx);
    let link = Screen::Account {
        step: AccountStep::Link,
    };
    let screen = root.read_with(cx, |root, _| root.shared.screen.clone());
    screen.update(cx, |shown, cx| shown.set(link, cx));
    run_out(cx);
    told::tab_to("Button New code", cx);
}
