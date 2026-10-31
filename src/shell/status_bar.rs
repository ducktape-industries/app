//! `pulse`, the node's status dot as a breath: green while it answers, grey at the same calm
//! breath while it reconnects, red and quick while disconnected; the bar's (`layers::StatusDot`),
//! the node menu's and the disconnected footer's (`layers::ToastView`).

pub(super) fn pulse(
    link: &ducktape_host::session::Link,
    moving: bool,
    ink: &super::ink::Ink,
    window: &gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::AnyElement {
    use ducktape_host::session::Link;
    use gpui_kit::*;
    let (color, soft, period, big) = match link {
        Link::Connected => (ink.ok, ink.ok_soft, 2000, 11.),
        Link::Reconnecting => (ink.muted, ink.line, 2000, 11.),
        Link::Disconnected(_) => (ink.danger, ink.danger, 800, 9.),
    };
    let dot = div().rounded_full().flex_shrink_0();
    let well = div()
        .size(px(12.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center();
    match moving && !cx.reduce_motion() && window.is_window_active() {
        false => well.child(dot.size(px(8.)).bg(color)).into_any_element(),
        true => {
            ducktape_host::frames::notify(30, window, cx);
            let at = ducktape_host::frames::phase(std::time::Duration::from_millis(period), cx);
            let delta = bounce(ease_in_out)(at);
            well.child(
                dot.size(px(5. + (big - 5.) * delta))
                    .bg(color.blend(soft.opacity(delta))),
            )
            .into_any_element()
        }
    }
}
