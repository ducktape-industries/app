//! What VoiceOver and the other assistive technologies meet in the window's Metal view: gpui's
//! accessibility tree, handed to UIKit by `accesskit_ios`.

use accesskit_ios::{Adapter, QueuedEvents};
use gpui::{A11yCallbacks, accesskit};
use objc2::runtime::AnyObject;
use objc2_core_foundation::CGPoint;
use objc2_ui_kit::{UIEvent, UIView};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr,
    rc::Rc,
};

#[derive(Default)]
pub(super) struct Accessibility {
    adapter: RefCell<Option<Rc<Adapter>>>,
}

impl Accessibility {
    pub(super) fn init(&self, view: &UIView, callbacks: A11yCallbacks) {
        let adapter = unsafe {
            Adapter::new(
                pointer(view),
                Activation(callbacks.activation),
                Action(callbacks.action),
                Deactivation(callbacks.deactivation),
            )
        };
        let adapter = Rc::new(adapter);
        *self.adapter.borrow_mut() = Some(adapter.clone());
        raise(adapter.view_did_appear());
    }

    pub(super) fn update(&self, tree: accesskit::TreeUpdate) {
        raise(
            self.adapter()
                .and_then(|adapter| adapter.update_if_active(|| tree)),
        );
    }

    pub(super) fn elements(&self) -> *mut AnyObject {
        self.adapter().map_or(ptr::null_mut(), |adapter| {
            adapter.accessibility_elements().cast()
        })
    }

    pub(super) fn hit_test(&self, point: CGPoint, event: Option<&UIEvent>) -> *mut AnyObject {
        let point = accesskit_ios::CGPoint {
            x: point.x,
            y: point.y,
        };
        let event = event.map_or(ptr::null_mut(), pointer);
        self.adapter().map_or(ptr::null_mut(), |adapter| {
            unsafe { adapter.hit_test(point, event) }.cast()
        })
    }

    pub(super) fn edits(&self, view: Option<&UIView>) {
        let Some(adapter) = self.adapter() else {
            return;
        };
        match view {
            Some(view) => unsafe { adapter.set_text_input_view(pointer(view)) },
            None => adapter.clear_text_input_view(),
        }
    }

    pub(super) fn focus_the_edited_field(&self) {
        raise(
            self.adapter()
                .and_then(|adapter| adapter.redirect_accessibility_focus()),
        );
    }

    fn adapter(&self) -> Option<Rc<Adapter>> {
        self.adapter.borrow().clone()
    }
}

fn pointer<T>(object: &T) -> *mut c_void {
    ptr::from_ref(object).cast_mut().cast()
}

fn raise(events: Option<QueuedEvents>) {
    if let Some(events) = events {
        events.raise();
    }
}

struct Activation(Box<dyn Fn() -> Option<accesskit::TreeUpdate> + Send>);

impl accesskit::ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        (self.0)();
        None
    }
}

struct Action(Box<dyn Fn(accesskit::ActionRequest) + Send>);

impl accesskit::ActionHandler for Action {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        (self.0)(request);
    }
}

struct Deactivation(Box<dyn Fn() + Send>);

impl accesskit::DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        (self.0)();
    }
}

thread_local! {
    static ESCAPED: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// Hands `escape` the two-finger scrub VoiceOver goes back with, once nothing in the window took it
/// as the Escape key.
pub fn on_escape(escape: fn()) {
    ESCAPED.set(Some(escape));
}

pub(super) fn escaped() -> bool {
    match ESCAPED.get() {
        Some(escape) => {
            escape();
            true
        }
        None => false,
    }
}
