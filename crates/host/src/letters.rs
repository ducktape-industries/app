//! How the app sets its own words, on a computer and on a phone: on a step of the scale every view is set on too
//! (`design::type_scale`). `clippy.toml` refuses a size given another way.

use design::type_scale::{Set, Step};
use gpui_kit::{Styled, px};

/// `step`, as the hand that is on this device has it.
pub fn under_this_hand(step: Step) -> Set {
    match crate::contract::os().facts().touch_first {
        true => step.touch(),
        false => step.pointer(),
    }
}

pub trait Lettered: Styled {
    /// Its words in `set`, on that step's own line where it has one.
    fn set_in(self, set: Set) -> Self {
        #[expect(
            clippy::disallowed_methods,
            reason = "a step of the scale is what gives the size"
        )]
        let sized = self.text_size(px(set.size as f32));
        match set.line {
            Some(line) => sized.line_height(px(line as f32)),
            None => sized,
        }
    }
}

impl<E: Styled> Lettered for E {}
