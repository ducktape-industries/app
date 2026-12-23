use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ducktape_locale::Phrase;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollDelta,
    ScrollEvent, ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px,
};

use super::{Density, Tell, density, owns_wheel, rezoom, tell};

struct Document {
    scroll: ScrollHandle,
    page_heard: Rc<Cell<usize>>,
}

impl Render for Document {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page_heard = self.page_heard.clone();
        let page = div().id("page").flex_shrink_0().w(px(400.)).h(px(200.));
        let page = owns_wheel(page, move |_, _, _| page_heard.set(page_heard.get() + 1));
        div()
            .id("document")
            .flex()
            .flex_col()
            .w(px(400.))
            .h(px(400.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(page)
            .child(div().flex_shrink_0().w(px(400.)).h(px(2000.)))
    }
}

fn wheel_at(visual: &mut VisualTestContext, y: f32) {
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    visual.simulate_event(ScrollEvent {
        position: point(px(100.), px(y)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
        ..ScrollEvent::default()
    });
}

#[gpui_kit::test]
fn a_wheel_over_the_page_scrolls_the_page_alone_and_one_beside_it_the_document(
    cx: &mut TestAppContext,
) {
    let scroll = ScrollHandle::new();
    let page_heard = Rc::new(Cell::new(0));
    let window = cx.add_window({
        let (scroll, page_heard) = (scroll.clone(), page_heard.clone());
        move |_, _| Document { scroll, page_heard }
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    wheel_at(&mut visual, 100.);
    assert_eq!(page_heard.get(), 1);
    assert_eq!(scroll.offset().y, px(0.));
    wheel_at(&mut visual, 300.);
    assert_eq!(page_heard.get(), 1);
    assert!(scroll.offset().y < px(0.));
}

#[test]
fn a_scale_change_alone_redraws_the_page_at_the_new_scale() {
    let (scale, size) = (Cell::new(1.0), Cell::new((800, 600)));
    let settled = tell(&scale, &size, 1.0667, (800, 600));
    assert_eq!(
        settled,
        Tell {
            screen: true,
            resize: true
        }
    );
    let still = tell(&scale, &size, 1.0667, (800, 600));
    assert_eq!(
        still,
        Tell {
            screen: false,
            resize: false
        }
    );
    let wider = tell(&scale, &size, 1.0667, (900, 600));
    assert_eq!(
        wider,
        Tell {
            screen: false,
            resize: true
        }
    );
    assert_eq!((scale.get(), size.get()), (1.0667, (900, 600)));
}

#[test]
fn a_page_paints_at_the_windows_scale_whichever_side_carries_it() {
    for scale in [1.0, 1.0667, 1.177, 1.25, 2.0] {
        let Density { told, view } = density(scale);
        assert!((told * view - scale).abs() < 1e-6);
        match cfg!(target_os = "linux") {
            true => assert_eq!((told, view), (1.0, scale)),
            false => assert_eq!((told, view), (scale, 1.0)),
        }
    }
}

#[test]
fn a_page_sets_its_zoom_when_it_moves_or_the_page_is_new_not_every_turn() {
    let last = Cell::new(None);
    assert!(rezoom(&last, 0.35, false));
    assert!(!rezoom(&last, 0.35, false));
    assert!(rezoom(&last, 0.35, true));
    assert!(rezoom(&last, 0.5, false));
    assert!(!rezoom(&last, 0.5, false));
    assert_eq!(last.get(), Some(0.5));
}

#[gpui_kit::test]
fn a_page_gets_the_keys_on_press_and_cannot_move_them_after_blur(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let shared = Rc::new(super::Shared::new(
        Default::default(),
        "about:blank",
        false,
        1.,
    ));
    let window = cx.add_window({
        let shared = shared.clone();
        move |window, cx| super::Page::drawing(shared, window, cx)
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    visual.update(|window, cx| {
        assert!(window.is_window_active());
        window.draw(cx).clear(cx);
    });
    assert!(!shared.has_keys.get());
    visual.simulate_click(point(px(10.), px(10.)), gpui_kit::Modifiers::none());
    visual.update(|window, cx| {
        assert!(window.focused(cx).is_some());
        window.draw(cx).clear(cx);
    });
    assert!(shared.has_keys.get());
    shared.take_focus.set(Some(true));
    let other = visual.update(|window, cx| {
        let other = cx.focus_handle();
        window.focus(&other, cx);
        window.draw(cx).clear(cx);
        other
    });
    visual.run_until_parked();
    assert!(!shared.has_keys.get());
    assert_eq!(shared.take_focus.get(), None);
    assert!(visual.update(|window, _| other.is_focused(window)));
}

#[gpui_kit::test]
fn a_page_opened_before_the_engine_begins_waits_and_is_told_when_it_refuses(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let root = std::path::Path::new("profiles");
    let first = cx.update(|cx| crate::first_asked(root, cx));
    let again = cx.update(|cx| crate::first_asked(root, cx));
    assert!(first);
    assert!(!again, "one engine, however many pages ask for it");
    let window = cx.add_window(|window, cx| {
        let shared = super::Shared::new(Default::default(), "about:blank", false, 1.);
        super::Page::drawing(Rc::new(shared), window, cx)
    });
    let page = window.root(cx).expect("the page in its window");
    let told = Rc::new(RefCell::new(Vec::new()));
    cx.update(|cx| {
        let told = told.clone();
        cx.subscribe(&page, move |_, state: &crate::PageState, _| {
            told.borrow_mut().push(state.failed())
        })
        .detach();
    });
    cx.run_until_parked();
    assert!(!page.read_with(cx, |page, _| page.unavailable()));
    assert!(told.borrow().is_empty());

    assert!(!crate::began(Err(Phrase::as_is(
        "The engine did not start."
    ))));
    cx.run_until_parked();
    assert!(page.read_with(cx, |page, _| page.unavailable()));
    assert_eq!(*told.borrow(), [true]);
}
