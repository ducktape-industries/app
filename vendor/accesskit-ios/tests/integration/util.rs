// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::c_void,
    rc::Rc,
};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use accesskit_ios::Adapter;
use objc2::mutability::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{ClassType, DeclaredClass, class, declare_class, msg_send, msg_send_id};
use objc2_foundation::{CGPoint, CGRect, CGSize, MainThreadMarker, NSArray, NSObject};
use objc2_ui_kit::{UIResponder, UIView, UIWindow};

pub struct InitialTree(pub Option<TreeUpdate>);

impl ActivationHandler for InitialTree {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.take()
    }
}

pub struct NoActions;

impl ActionHandler for NoActions {
    fn do_action(&mut self, _request: ActionRequest) {}
}

pub struct RecordedActions(pub Rc<RefCell<Vec<ActionRequest>>>);

impl ActionHandler for RecordedActions {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.borrow_mut().push(request);
    }
}

pub struct NoDeactivation;

impl DeactivationHandler for NoDeactivation {
    fn deactivate_accessibility(&mut self) {}
}

pub fn new_view() -> Retained<UIView> {
    unsafe { msg_send_id![class!(UIView), new] }
}

pub fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().unwrap()
}

/// What the app draws at on every phone it runs on is 2 or 3, and a simulator's own is one of them.
pub const SCALE: f64 = 3.0;

/// Screen coordinates are then those of the view, scaled.
pub fn in_window(view: &UIView) -> Retained<UIWindow> {
    let window = unsafe { UIWindow::initWithFrame(mtm().alloc(), view_frame()) };
    unsafe { window.addSubview(view) };
    window
}

fn view_frame() -> CGRect {
    CGRect::new(CGPoint::ZERO, CGSize::new(400.0, 400.0))
}

#[derive(Default)]
pub struct AdapterViewIvars {
    adapter: OnceCell<Adapter>,
    escapes: Cell<usize>,
}

declare_class!(
    pub struct AdapterView;

    unsafe impl ClassType for AdapterView {
        #[inherits(UIResponder, NSObject)]
        type Super = UIView;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "AccessKitTestAdapterView";
    }

    impl DeclaredClass for AdapterView {
        type Ivars = AdapterViewIvars;
    }

    unsafe impl AdapterView {
        // The app's view draws with Metal, and gives its layer alone the scale it draws at.
        #[method(layerClass)]
        fn layer_class() -> &'static AnyClass {
            class!(CAMetalLayer)
        }

        #[method(isAccessibilityElement)]
        fn is_accessibility_element(&self) -> bool {
            self.adapter().is_accessibility_element()
        }

        #[method(accessibilityElements)]
        fn accessibility_elements(&self) -> *mut NSArray<NSObject> {
            self.adapter().accessibility_elements()
        }

        #[method(accessibilityHitTest:withEvent:)]
        fn accessibility_hit_test(&self, point: CGPoint, event: *mut AnyObject) -> *mut NSObject {
            unsafe { self.adapter().hit_test(point, event.cast()) }
        }

        #[method(accessibilityPerformEscape)]
        fn accessibility_perform_escape(&self) -> bool {
            self.ivars().escapes.set(self.ivars().escapes.get() + 1);
            true
        }
    }
);

impl AdapterView {
    pub fn new(
        activation_handler: impl 'static + ActivationHandler,
        action_handler: impl 'static + ActionHandler,
    ) -> Retained<Self> {
        let this = mtm().alloc::<Self>().set_ivars(AdapterViewIvars::default());
        let view: Retained<Self> =
            unsafe { msg_send_id![super(this), initWithFrame: view_frame()] };
        let layer: Retained<NSObject> = unsafe { msg_send_id![&view, layer] };
        let _: () = unsafe { msg_send![&layer, setContentsScale: SCALE] };
        let adapter = unsafe {
            Adapter::new(
                Retained::as_ptr(&view) as *mut c_void,
                activation_handler,
                action_handler,
                NoDeactivation,
            )
        };
        let _ = view.ivars().adapter.set(adapter);
        view
    }

    pub fn adapter(&self) -> &Adapter {
        self.ivars().adapter.get().unwrap()
    }

    pub fn escapes(&self) -> usize {
        self.ivars().escapes.get()
    }
}

pub fn host(initial_tree: TreeUpdate) -> (Retained<AdapterView>, Rc<RefCell<Vec<ActionRequest>>>) {
    let actions = Rc::default();
    let view = AdapterView::new(
        InitialTree(Some(initial_tree)),
        RecordedActions(Rc::clone(&actions)),
    );
    (view, actions)
}
