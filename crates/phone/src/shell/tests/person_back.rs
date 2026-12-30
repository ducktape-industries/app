//! What the phone looks at again as its person is back at the app, maybe from the phone's own settings.
use super::*;
use ducktape_host::backend::guard;

#[gpui_kit::test]
fn how_the_phone_checks_its_person_is_looked_at_again_as_they_are_back(cx: &mut TestAppContext) {
    let (_root, _stack, cx) = phone(cx);
    cx.update(|window, _| window.activate_window());
    run_out(cx);
    cx.deactivate_window();
    run_out(cx);
    let check = guard::follow();
    cx.update(|window, _| window.activate_window());
    run_out(cx);
    assert!(check.has_changed().unwrap());
}
