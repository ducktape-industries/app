//! What a view changes as the keys come to it or leave it is drawn, and whoever observes it is told: the
//! focus listeners run once the frame is painted, so what they say is said of the next one.
use super::*;
use gpui_kit::{FocusHandle, Subscription, TestAppContext, VisualTestContext};
use std::cell::Cell;
use std::rc::Rc;

struct Field {
    focus: FocusHandle,
    has_keys: bool,
    shown: Rc<Cell<bool>>,
    _keys: [Subscription; 2],
}

impl Field {
    fn new(shown: Rc<Cell<bool>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let keys = [
            cx.on_focus(&focus, window, |field, _, cx| field.keys_moved(true, cx)),
            cx.on_blur(&focus, window, |field, _, cx| field.keys_moved(false, cx)),
        ];
        Self {
            focus,
            has_keys: false,
            shown,
            _keys: keys,
        }
    }

    fn keys_moved(&mut self, here: bool, cx: &mut Context<Self>) {
        self.has_keys = here;
        cx.notify();
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.shown.set(self.has_keys);
        div().size_full().track_focus(&self.focus)
    }
}

#[gpui_kit::test]
fn what_a_field_says_as_the_keys_move_is_drawn_and_told(cx: &mut TestAppContext) {
    let shown = Rc::new(Cell::new(false));
    let told = Rc::new(Cell::new(0));
    let window = cx.open_window(size(px(120.), px(80.)), {
        let shown = shown.clone();
        |window, cx| Field::new(shown, window, cx)
    });
    let field = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(|window, _| window.activate_window());
    native.run_until_parked();
    let _observes = native.update(|_, cx| {
        let told = told.clone();
        cx.observe(&field, move |_, _| told.set(told.get() + 1))
    });
    let focus = field.read_with(&native, |field, _| field.focus.clone());
    native.update(|window, cx| focus.focus(window, cx));
    native.run_until_parked();
    assert_eq!((shown.get(), told.get()), (true, 1), "the keys came");
    native.update(|window, cx| window.blur(cx));
    native.run_until_parked();
    assert_eq!((shown.get(), told.get()), (false, 2), "the keys left");
}
