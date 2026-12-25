//! The platform every shell runs on, wrapped (`ducktape_a11y_platform`): its windows keep what they
//! last showed, for a look to spread over ([`crate::theme`]), and the tree the AX door reads.
use ducktape_a11y_platform::{A11yPlatform, Grown, WindowA11y};
use gpui_kit::{AnyWindowHandle, Platform};
use std::cell::RefCell;
use std::rc::Rc;

pub use ducktape_a11y_platform::Frames;
pub(crate) use ducktape_a11y_platform::Keeping;

thread_local! {
    static PLATFORM: RefCell<Option<Rc<A11yPlatform>>> = const { RefCell::new(None) };
}

pub fn wrap(platform: Rc<dyn Platform>) -> Rc<dyn Platform> {
    let wrapped = A11yPlatform::new(platform);
    PLATFORM.with(|kept| kept.replace(Some(wrapped.clone())));
    wrapped
}

pub fn reach(window: AnyWindowHandle) -> Option<Rc<WindowA11y>> {
    PLATFORM.with(|kept| kept.borrow().as_ref()?.window(window))
}

pub fn frames() -> Frames {
    PLATFORM.with(|kept| {
        let kept = kept.borrow();
        kept.as_ref()
            .map(|platform| platform.frames())
            .unwrap_or_default()
    })
}

pub(crate) fn spreads(grown: Grown) {
    PLATFORM.with(|kept| {
        if let Some(platform) = kept.borrow().as_ref() {
            platform.spreads(grown);
        }
    });
}
