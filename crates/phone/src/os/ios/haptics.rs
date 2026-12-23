//! What a hand feels on an iPhone, by UIKit's feedback generators: they keep to the person's own
//! System Haptics setting, and their success and error are the two taps and the three that
//! `Haptic::Done` and `Haptic::Failed` name.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_ui_kit::{
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UINotificationFeedbackGenerator,
    UINotificationFeedbackType, UISelectionFeedbackGenerator,
};
use std::cell::OnceCell;
use view_wire::methods::Haptic;

struct Generators {
    light: Retained<UIImpactFeedbackGenerator>,
    rigid: Retained<UIImpactFeedbackGenerator>,
    soft: Retained<UIImpactFeedbackGenerator>,
    step: Retained<UISelectionFeedbackGenerator>,
    outcome: Retained<UINotificationFeedbackGenerator>,
}

#[allow(deprecated, reason = "what took its place needs iOS 17.5 and a view")]
fn impact(
    style: UIImpactFeedbackStyle,
    main: MainThreadMarker,
) -> Retained<UIImpactFeedbackGenerator> {
    UIImpactFeedbackGenerator::initWithStyle(UIImpactFeedbackGenerator::alloc(main), style)
}

impl Generators {
    fn new(main: MainThreadMarker) -> Self {
        Self {
            light: impact(UIImpactFeedbackStyle::Light, main),
            rigid: impact(UIImpactFeedbackStyle::Rigid, main),
            soft: impact(UIImpactFeedbackStyle::Soft, main),
            step: UISelectionFeedbackGenerator::new(main),
            outcome: UINotificationFeedbackGenerator::new(main),
        }
    }

    fn play(&self, haptic: Haptic) {
        match haptic {
            Haptic::Tap => self.light.impactOccurred(),
            Haptic::Touch => self.light.impactOccurredWithIntensity(0.5),
            Haptic::Tick => {
                self.step.selectionChanged();
                self.step.prepare();
            }
            Haptic::Catch => self.rigid.impactOccurred(),
            Haptic::Done => {
                (self.outcome).notificationOccurred(UINotificationFeedbackType::Success)
            }
            Haptic::Failed => {
                (self.outcome).notificationOccurred(UINotificationFeedbackType::Error)
            }
            Haptic::Murmur => self.soft.impactOccurredWithIntensity(0.3),
        }
    }
}

/// Main thread only: asked from another, nothing is felt.
pub fn play(haptic: Haptic) {
    thread_local! {
        static GENERATORS: OnceCell<Generators> = const { OnceCell::new() };
    }
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    GENERATORS.with(|kept| kept.get_or_init(|| Generators::new(main)).play(haptic));
}
