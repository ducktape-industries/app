//! What the hand feels: the one place a haptic is played from, for a view, for rows a finger scrolls
//! and for the app's own screens, which feel as views do (programs `crates/sdk/view/README.md`, "What
//! is felt"), and that says whether this person would feel it here: their switches and the device.

use tokio::sync::watch;
use view_wire::methods::Haptic;

/// The person's switches, in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Haptics {
    /// Every haptic; off, nothing is felt.
    pub on: bool,
    /// [`Haptic::Murmur`], which comes again and again; off until turned on.
    pub murmur: bool,
}

impl Default for Haptics {
    fn default() -> Self {
        Self {
            on: true,
            murmur: false,
        }
    }
}

impl Haptics {
    pub fn feels(self, haptic: Haptic) -> bool {
        let is_chosen = haptic != Haptic::Murmur || self.murmur;
        self.on && is_chosen && crate::contract::os().feels(haptic)
    }
}

type Switches = watch::Sender<Haptics>;

fn kept() -> Switches {
    watch::channel(crate::backend::load_haptics()).0
}

#[cfg(not(any(test, feature = "test-support")))]
fn switches() -> &'static Switches {
    static SWITCHES: std::sync::OnceLock<Switches> = std::sync::OnceLock::new();
    SWITCHES.get_or_init(kept)
}

#[cfg(any(test, feature = "test-support"))]
fn switches() -> &'static Switches {
    thread_local! {
        static SWITCHES: &'static Switches = Box::leak(Box::new(kept()));
    }
    SWITCHES.with(|switches| *switches)
}

pub fn choose(haptics: Haptics) {
    switches().send_if_modified(|was| std::mem::replace(was, haptics) != haptics);
}

pub fn play(haptic: Haptic) {
    let chosen = *switches().borrow();
    if chosen.feels(haptic) {
        crate::contract::os().haptic(haptic);
    }
}

#[cfg(feature = "ui")]
pub trait Pressed: gpui_kit::StatefulInteractiveElement + Sized {
    fn on_press(
        self,
        press: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    ) -> Self {
        self.on_click(answered(press))
    }
}

#[cfg(feature = "ui")]
impl<E: gpui_kit::StatefulInteractiveElement> Pressed for E {}

#[cfg(feature = "ui")]
pub(crate) fn answered(
    press: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static {
    move |click, window, cx| {
        press(click, window, cx);
        play(Haptic::Touch);
    }
}

/// The switches as one view was last told of them.
pub(crate) struct Heard {
    switches: watch::Receiver<Haptics>,
    told: Haptics,
}

impl Heard {
    pub(crate) fn of(switches: watch::Receiver<Haptics>) -> Self {
        let told = *switches.borrow();
        Self { switches, told }
    }

    pub(crate) fn feels(&self, haptic: Haptic) -> bool {
        self.told.feels(haptic)
    }

    /// Of `asked`, those that came to be felt or stopped being felt since the view was told.
    pub(crate) fn turned(&mut self, asked: impl Iterator<Item = Haptic>) -> Vec<(Haptic, bool)> {
        if !self.switches.has_changed().unwrap_or(false) {
            return Vec::new();
        }
        let now = *self.switches.borrow_and_update();
        let was = std::mem::replace(&mut self.told, now);
        asked
            .filter(|haptic| was.feels(*haptic) != now.feels(*haptic))
            .map(|haptic| (haptic, now.feels(haptic)))
            .collect()
    }
}

pub(crate) fn heard() -> Heard {
    Heard::of(switches().subscribe())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::testing::{haptics_played_for_test, still_for_test};

    #[test]
    fn everything_is_felt_at_first_but_the_murmur() {
        let first = Haptics::default();
        assert!(first.feels(Haptic::Tap));
        assert!(first.feels(Haptic::Tick));
        assert!(!first.feels(Haptic::Murmur));
        let murmuring = Haptics {
            murmur: true,
            ..first
        };
        assert!(murmuring.feels(Haptic::Murmur));
    }

    #[test]
    fn off_silences_the_murmur_too() {
        let off = Haptics {
            on: false,
            murmur: true,
        };
        assert!(!off.feels(Haptic::Tap));
        assert!(!off.feels(Haptic::Murmur));
    }

    #[test]
    fn a_device_that_plays_none_is_asked_for_none() {
        play(Haptic::Tap);
        assert_eq!(haptics_played_for_test(), [Haptic::Tap]);
        still_for_test(true);
        assert!(!Haptics::default().feels(Haptic::Tap));
        play(Haptic::Tap);
        assert!(haptics_played_for_test().is_empty());
        still_for_test(false);
    }
}
