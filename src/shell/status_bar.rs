//! `pulse`, the node's status dot: green and still while the node answers, grey and breathing
//! while it is reached for, red and still where it cannot be; the bar's (`layers::StatusDot`),
//! the node menu's and the disconnected row's (`layers::Notices`).

use super::ink::Ink;
use ducktape_host::session::Link;
use gpui_kit::*;

/// How far, how long and into which ink a dot breathes.
type Breath = (Hsla, u64, f32);

fn said_by_the_dot(link: &Link, ink: &Ink) -> (Hsla, Option<Breath>) {
    let reached_for = (ink.muted, Some((ink.line, 2000, 11.)));
    let lost = (ink.danger, None);
    match link {
        Link::Connected => (ink.ok, None),
        Link::Reconnecting => reached_for,
        Link::Offline | Link::Disconnected(_) => lost,
        Link::Down(down) => match down.waits_for_a_press() {
            true => lost,
            false => reached_for,
        },
    }
}

pub(super) fn pulse(
    link: &Link,
    moving: bool,
    ink: &Ink,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let (color, breath) = said_by_the_dot(link, ink);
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
                    round: MotionRound::Smooth(std::time::Duration::from_millis(period)),
                    delay: std::time::Duration::ZERO,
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

#[cfg(test)]
mod tests {
    use super::{Ink, Link, said_by_the_dot};
    use ducktape_host::locale::Phrase;
    use ducktape_host::session::Down;

    #[test]
    fn a_dot_breathes_only_while_the_node_is_reached_for() {
        let ink = Ink::of(Default::default(), false);
        let breathes = |link| said_by_the_dot(&link, &ink).1.is_some();
        assert!(breathes(Link::Reconnecting));
        assert!(breathes(Link::Down(Down::Starting(None))));
        for still in [
            Link::Connected,
            Link::Offline,
            Link::Down(Down::Stopped),
            Link::Disconnected(Phrase::as_is("node answered 403: forbidden")),
        ] {
            assert!(!breathes(still.clone()), "{still:?}");
        }
    }
}
