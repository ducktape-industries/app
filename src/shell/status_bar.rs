//! `pulse`, the node's status dot: a still green disc while the node answers, a calm grey breath
//! while it reconnects, a quick red one while it is away; the bar's (`layers::StatusDot`), the
//! node menu's and the disconnected footer's (`layers::ToastView`).

pub(super) fn pulse(
    link: &ducktape_host::session::Link,
    moving: bool,
    ink: &super::ink::Ink,
    window: &gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::AnyElement {
    use ducktape_host::session::Link;
    use gpui_kit::*;
    let (color, breath) = match link {
        Link::Connected => (ink.ok, None),
        Link::Reconnecting => (ink.muted, Some((ink.line, 2000, 11.))),
        Link::Disconnected(_) => (ink.danger, Some((ink.danger, 800, 9.))),
    };
    let dot = div().rounded_full().flex_shrink_0();
    let well = div()
        .size(px(12.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center();
    let breathes = moving && !cx.reduce_motion() && window.is_window_active();
    match breath.filter(|_| breathes) {
        None => well.child(dot.size(px(8.)).bg(color)).into_any_element(),
        Some((soft, period, big)) => {
            let breath = move |at: Bounds<Pixels>, window: &Window| {
                let within = at.scale(window.scale_factor());
                PaintMotion {
                    period: std::time::Duration::from_millis(period),
                    delay: std::time::Duration::ZERO,
                    steps: None,
                    essential: false,
                    within,
                    pose: std::rc::Rc::new(move |round| {
                        let delta = bounce(ease_in_out)(round);
                        let side = 5. + (big - 5.) * delta;
                        let shown = color.blend(soft.opacity(delta));
                        PaintPose {
                            colors: [(color, shown)].into_iter().collect(),
                            ..PaintPose::about(within.center(), [0.; 2], side / big, 0.)
                        }
                    }),
                }
            };
            well.child(dot.size(px(big)).bg(color).played(breath))
                .into_any_element()
        }
    }
}
