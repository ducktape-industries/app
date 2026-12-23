//! What a hand feels on a Mac's trackpad, which moves only under a finger that rests on it: so the
//! two haptics a drag makes, a step and a stop, and none a click or an answer would send unfelt.

use objc2_app_kit::{
    NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime,
    NSHapticFeedbackPerformer as _,
};
use view_wire::methods::Haptic;

fn pattern(haptic: Haptic) -> Option<NSHapticFeedbackPattern> {
    match haptic {
        Haptic::Tick => Some(NSHapticFeedbackPattern::Alignment),
        Haptic::Catch => Some(NSHapticFeedbackPattern::LevelChange),
        Haptic::Tap | Haptic::Touch | Haptic::Done | Haptic::Failed | Haptic::Murmur => None,
    }
}

pub fn feels(haptic: Haptic) -> bool {
    pattern(haptic).is_some()
}

pub fn play(haptic: Haptic) {
    let Some(pattern) = pattern(haptic) else {
        return;
    };
    // SAFETY: AppKit's own performer, asked with two of its own constants on the thread its
    // events come on.
    unsafe {
        NSHapticFeedbackManager::defaultPerformer()
            .performFeedbackPattern_performanceTime(pattern, NSHapticFeedbackPerformanceTime::Now);
    }
}
