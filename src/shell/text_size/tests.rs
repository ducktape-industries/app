use super::*;
use crate::shell::entities::{Overlay, Popover};
use crate::shell::keys;
use crate::shell::layers::tests::{native as control, open_now, pop_out, popped};
use crate::shell::panes_tests::{console, draw, key, press, settle};
use crate::shell::shortcuts::{self, Does, Held};
use ducktape_host::backend::load_text_size;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use view_wire::gpui::Keystroke;

const MORE: &str = "pane/0/more";
const LARGER: &str = "pane/0/text-larger";
const SMALLER: &str = "pane/0/text-smaller";
const AS_THE_OTHERS: &str = "pane/0/text-reset";

fn presses(id: &str, native: &mut VisualTestContext) {
    native.update(|window, cx| press(id, window, cx));
    settle(native);
}

fn hits(stroke: &str, native: &mut VisualTestContext) {
    key(native, stroke);
    settle(native);
}

fn own(view: &Entity<WindowRoot>, native: &mut VisualTestContext) -> Option<u64> {
    native.update(|_, cx| {
        let layout = view.read(cx).layout(cx);
        layout.panes[0].text_size.map(TextSize::points)
    })
}

fn zoom(native: &mut VisualTestContext) -> f32 {
    native.update(|window, _| window.zoom())
}

#[gpui_kit::test]
fn the_keys_step_every_windows_text_and_take_the_choice_back(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    let strokes = [
        ("secondary-=", Some(19)),
        ("secondary-=", Some(21)),
        ("secondary--", Some(19)),
        ("secondary-0", None),
    ];
    for (stroke, chosen) in strokes {
        hits(stroke, &mut native);
        assert_eq!(load_text_size(), chosen, "{stroke}");
        let drawn = chosen.unwrap_or_default().max(17) as f32;
        assert_eq!(zoom(&mut native), drawn / 17., "{stroke}");
        assert_eq!(own(&view, &mut native), None, "{stroke}");
    }
    presses("pane/0/close", &mut native);
    hits("secondary-=", &mut native);
    assert_eq!(load_text_size(), Some(19), "with no window open");
}

#[gpui_kit::test]
fn a_key_past_the_largest_size_chooses_none(cx: &mut TestAppContext) {
    cx.simulate_text_scale_factor(53. / 17.);
    let (.., mut native) = console(cx);
    hits("secondary-=", &mut native);
    assert_eq!(load_text_size(), None, "it follows the system still");
    hits("secondary--", &mut native);
    assert_eq!(load_text_size(), Some(47));
}

#[gpui_kit::test]
fn a_window_sized_by_its_menu_stays_so_until_it_is_put_back(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    presses(MORE, &mut native);
    let menu = open_now(&view, &mut native);
    presses(AS_THE_OTHERS, &mut native);
    assert_eq!(open_now(&view, &mut native), menu, "nothing to put back");
    presses(LARGER, &mut native);
    presses(LARGER, &mut native);
    assert_eq!(
        (own(&view, &mut native), load_text_size()),
        (Some(21), None)
    );
    assert_eq!(open_now(&view, &mut native), menu, "a step left the menu");
    hits("secondary-=", &mut native);
    assert_eq!(
        (own(&view, &mut native), load_text_size()),
        (Some(21), Some(19))
    );
    presses(AS_THE_OTHERS, &mut native);
    assert_eq!(open_now(&view, &mut native), None);
    assert_eq!(
        (own(&view, &mut native), load_text_size()),
        (None, Some(19))
    );
}

#[gpui_kit::test]
fn a_window_stepped_onto_the_size_of_the_others_follows_them_again(cx: &mut TestAppContext) {
    let (_, _, view, mut native) = console(cx);
    presses(MORE, &mut native);
    presses(LARGER, &mut native);
    assert_eq!(own(&view, &mut native), Some(19));
    presses(SMALLER, &mut native);
    assert_eq!((own(&view, &mut native), load_text_size()), (None, None));
}

#[gpui_kit::test]
fn a_key_a_person_gives_it_sizes_the_window_in_front_alone(cx: &mut TestAppContext) {
    let (app, _, view, mut native) = console(cx);
    native.update(|_, cx| {
        keys::follow(&app.prefs, cx);
        let held = Held::of(app.prefs.read(cx).get(), true);
        let chosen = Keystroke::parse("f9").unwrap();
        let picks = held.pick(Does::WindowTextLarger, Some(vec![chosen]));
        shortcuts::keep(picks, &app.prefs, cx);
    });
    hits("f9", &mut native);
    assert_eq!(
        (own(&view, &mut native), load_text_size()),
        (Some(19), None)
    );
}

#[gpui_kit::test]
fn a_window_of_its_own_is_sized_by_a_menu_of_its_own(cx: &mut TestAppContext) {
    for is_headless in [false, true] {
        let (app, console, view, mut native) = console(cx);
        let (_, handle, view) = match is_headless {
            false => pop_out(&app, console, &view, &mut native),
            true => {
                app.prefs.update(&mut native, |prefs, cx| {
                    prefs.set_layout(crate::backend::Layout::Headless, cx)
                });
                native.run_until_parked();
                popped(&app, console, &mut native)
            }
        };
        let mut native = VisualTestContext::from_window(handle, &native);
        native.update(|window, _| window.activate_window());
        settle(&mut native);

        presses(MORE, &mut native);
        let menu = open_now(&view, &mut native);
        assert!(matches!(menu, Some(Overlay::Menu(Popover::Window(_)))));
        let has_the_keys = native.update(|window, cx| {
            draw(window, cx);
            let row = control(None, LARGER, window, cx);
            let row = row.borrow();
            row.holds_keys(window, cx)
        });
        assert!(has_the_keys, "separate windows: {is_headless}");
        hits("escape", &mut native);
        assert_eq!(open_now(&view, &mut native), None, "Escape");

        presses(MORE, &mut native);
        native.simulate_click(point(px(20.), px(200.)), Modifiers::none());
        settle(&mut native);
        assert_eq!(open_now(&view, &mut native), None, "a press beside it");

        presses(MORE, &mut native);
        presses(LARGER, &mut native);
        assert_eq!(
            (own(&view, &mut native), load_text_size()),
            (Some(19), None)
        );
        assert_eq!(open_now(&view, &mut native), menu);
    }
}
