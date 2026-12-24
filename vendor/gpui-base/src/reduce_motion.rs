//! Honors the operating system's reduced-motion preference.
//!
//! Every Base transition, spring, presence and reveal consults
//! [`App::reduce_motion`], but GPUI does not write the system's setting into
//! that flag itself: it stays `false` until something sets it. [`init`] writes
//! [`App::accessibility_preferences`] into the flag when Base initializes and
//! each time the system's setting changes, so an application inherits the
//! user's choice, and follows it, by calling `gpui_base::init` or
//! `gpui_component::init`.
//!
//! Which switch that is, and how its change is heard, is each GPUI platform's
//! to say. Where a platform has none the flag is left alone.
//!
//! Use [`set_reduce_motion_preference`] for an explicit application choice,
//! including a choice equal to the current flag, or to resume the system
//! preference. A direct [`App::set_reduce_motion`] call retains the legacy
//! value-comparison behavior: Base leaves a value different from what it last
//! wrote alone, but cannot recognize a same-value override.

use gpui::{App, Global};

/// The last reading written into the flag, and who owns it.
#[derive(Default)]
struct SystemReduceMotion {
    applied: Option<bool>,
    overridden: bool,
    following: bool,
}

impl Global for SystemReduceMotion {}

/// Applies the system's reduced-motion preference during `gpui_base::init`.
pub(crate) fn init(cx: &mut App) {
    apply_system_reduce_motion(cx);
}

/// Writes the system's reduced-motion preference into
/// [`App::set_reduce_motion`], now and each time it changes.
///
/// `gpui_base::init` calls this once.
///
/// Explicit overrides are preserved. For direct [`App::set_reduce_motion`]
/// calls, a flag different from what Base last wrote is also left alone; a
/// same-value application choice cannot be detected. This function does not
/// clear either override: use [`set_reduce_motion_preference`] with
/// [`ReduceMotionPreference::System`].
pub fn apply_system_reduce_motion(cx: &mut App) {
    apply_preference(cx.accessibility_preferences().reduce_motion, cx);
    let state = cx.default_global::<SystemReduceMotion>();
    if !state.following {
        state.following = true;
        cx.on_accessibility_preferences_change(|cx| {
            apply_preference(cx.accessibility_preferences().reduce_motion, cx);
        })
        .detach();
    }
}

/// The source and value of the application's reduced-motion preference.
///
/// This differs from [`crate::ReducedMotion`], which selects how an individual
/// animation behaves while reduced motion is active.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReduceMotionPreference {
    /// Use the system preference, and follow it.
    #[default]
    System,
    /// Reduce motion regardless of the system preference.
    Reduce,
    /// Allow motion regardless of the system preference.
    Allow,
}

/// Selects the application's reduced-motion preference.
///
/// [`ReduceMotionPreference::Reduce`] and [`ReduceMotionPreference::Allow`] set
/// [`App::reduce_motion`] and prevent Base's system readings from changing it,
/// even when the value already matches. The application can still change the
/// flag directly.
///
/// [`ReduceMotionPreference::System`] releases application ownership, also
/// that taken through [`App::set_reduce_motion`], and writes what the system
/// asks for now.
pub fn set_reduce_motion_preference(preference: ReduceMotionPreference, cx: &mut App) {
    match preference {
        ReduceMotionPreference::Reduce | ReduceMotionPreference::Allow => {
            cx.default_global::<SystemReduceMotion>().overridden = true;
            cx.set_reduce_motion(preference == ReduceMotionPreference::Reduce);
        }
        ReduceMotionPreference::System => {
            let current = cx.reduce_motion();
            let state = cx.default_global::<SystemReduceMotion>();
            state.overridden = false;
            // Release both explicit ownership and the legacy value-comparison guard.
            state.applied = Some(current);
            apply_system_reduce_motion(cx);
        }
    }
}

/// Writes one reading of the system preference into the flag, unless the
/// application has taken the flag over since the reading Base last applied.
fn apply_preference(reduce: bool, cx: &mut App) {
    let state = cx.default_global::<SystemReduceMotion>();
    let applied = state.applied;
    if state.overridden || cx.reduce_motion() != applied.unwrap_or(false) {
        return;
    }
    cx.set_reduce_motion(reduce);
    cx.default_global::<SystemReduceMotion>().applied = Some(reduce);
}

#[cfg(test)]
mod tests {
    use gpui::{AccessibilityPreferences, TestAppContext};

    use super::{ReduceMotionPreference, apply_system_reduce_motion, set_reduce_motion_preference};

    fn system_asks(reduce_motion: bool, cx: &TestAppContext) {
        cx.simulate_accessibility_preferences(AccessibilityPreferences {
            reduce_motion,
            ..Default::default()
        });
    }

    fn choose(preference: ReduceMotionPreference, cx: &mut TestAppContext) {
        cx.update(|cx| set_reduce_motion_preference(preference, cx));
    }

    fn reduced(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| cx.reduce_motion())
    }

    #[gpui::test]
    fn the_system_drives_the_flag_until_the_application_sets_it(cx: &mut TestAppContext) {
        system_asks(true, cx);
        cx.update(apply_system_reduce_motion);
        assert!(reduced(cx), "asked before the application started");
        system_asks(false, cx);
        assert!(!reduced(cx), "taken back while it runs");
        system_asks(true, cx);
        assert!(reduced(cx), "asked while it runs");

        cx.update(|cx| cx.set_reduce_motion(false));
        system_asks(false, cx);
        system_asks(true, cx);
        assert!(!reduced(cx));
    }

    #[gpui::test]
    fn a_change_is_followed_once_however_often_the_preference_is_applied(cx: &mut TestAppContext) {
        cx.update(apply_system_reduce_motion);
        cx.update(apply_system_reduce_motion);
        system_asks(true, cx);
        assert!(reduced(cx));
        choose(ReduceMotionPreference::Allow, cx);
        system_asks(false, cx);
        system_asks(true, cx);
        assert!(!reduced(cx));
    }

    #[gpui::test]
    fn an_explicit_same_value_override_survives_system_changes(cx: &mut TestAppContext) {
        cx.update(apply_system_reduce_motion);
        for (preference, value) in [
            (ReduceMotionPreference::Allow, false),
            (ReduceMotionPreference::Reduce, true),
        ] {
            choose(ReduceMotionPreference::System, cx);
            system_asks(value, cx);
            choose(preference, cx);
            system_asks(!value, cx);
            assert_eq!(reduced(cx), value);
            system_asks(value, cx);
            system_asks(!value, cx);
            assert_eq!(reduced(cx), value);
        }
    }

    #[gpui::test]
    fn clearing_an_override_restores_what_the_system_asks_now(cx: &mut TestAppContext) {
        cx.update(apply_system_reduce_motion);
        choose(ReduceMotionPreference::Reduce, cx);
        system_asks(true, cx);
        system_asks(false, cx);
        assert!(reduced(cx));
        choose(ReduceMotionPreference::System, cx);
        assert!(!reduced(cx));
        system_asks(true, cx);
        assert!(reduced(cx));

        choose(ReduceMotionPreference::Allow, cx);
        assert!(!reduced(cx));
        choose(ReduceMotionPreference::System, cx);
        choose(ReduceMotionPreference::System, cx);
        assert!(reduced(cx));
        system_asks(false, cx);
        assert!(!reduced(cx));
    }

    #[gpui::test]
    fn an_override_before_the_first_reading_is_explicit_even_when_false(cx: &mut TestAppContext) {
        system_asks(true, cx);
        choose(ReduceMotionPreference::Allow, cx);
        cx.update(apply_system_reduce_motion);
        assert!(!reduced(cx));
        choose(ReduceMotionPreference::System, cx);
        assert!(reduced(cx));
    }

    #[gpui::test]
    fn clearing_can_resume_after_a_legacy_direct_override(cx: &mut TestAppContext) {
        cx.update(apply_system_reduce_motion);
        cx.update(|cx| cx.set_reduce_motion(true));
        cx.update(apply_system_reduce_motion);
        assert!(reduced(cx));
        choose(ReduceMotionPreference::System, cx);
        assert!(!reduced(cx));
        // Direct setters retain their previous value-comparison contract.
        cx.update(|cx| cx.set_reduce_motion(true));
        cx.update(apply_system_reduce_motion);
        assert!(reduced(cx));
    }

    #[gpui::test]
    fn the_application_can_change_its_explicit_override_without_yielding_ownership(
        cx: &mut TestAppContext,
    ) {
        cx.update(apply_system_reduce_motion);
        choose(ReduceMotionPreference::Reduce, cx);
        cx.update(|cx| cx.set_reduce_motion(false));
        system_asks(true, cx);
        assert!(!reduced(cx));
        choose(ReduceMotionPreference::System, cx);
        assert!(reduced(cx));
    }

    #[gpui::test]
    fn a_flag_the_application_set_before_the_first_reading_is_kept(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        cx.update(apply_system_reduce_motion);
        assert!(reduced(cx));
    }
}
