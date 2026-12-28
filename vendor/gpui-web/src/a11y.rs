//! What a screen reader reads of the window. A browser reads a page and nothing a canvas shows, so while
//! one is read to, the window's AccessKit tree lies over the canvas as elements (`ducktape-a11y-web`),
//! which hand their pointers and keys to the canvas's listeners.

use ducktape_a11y_web::{Adapter, TypingField};
use gpui::A11yCallbacks;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use wasm_bindgen::JsValue;

use crate::ime_mirror::ImeMirror;
use crate::window::WebWindowInner;

const LABEL: &str = "aria-label";

/// Whether the window is told to a screen reader. A browser never says that one is there, so the app says
/// so, before its window opens or at any time after.
#[derive(Clone, Default)]
pub struct ScreenReader {
    is_on: Rc<Cell<bool>>,
    field: Rc<RefCell<String>>,
    window: Rc<RefCell<Weak<WebWindowInner>>>,
}

impl ScreenReader {
    pub fn is_on(&self) -> bool {
        self.is_on.get()
    }

    pub fn set(&self, is_on: bool) {
        self.is_on.set(is_on);
        let Some(window) = self.window.borrow().upgrade() else {
            return;
        };
        match is_on {
            true => {
                window.ime_mirror.element().remove_attribute(LABEL).ok();
                window.start_a11y();
            }
            false => {
                window.stop_a11y();
                self.name_the_field();
            }
        }
    }

    /// What the page's hidden field is called while the window is not told. It has the keys from the start, so
    /// its name is the first a reader says: here the app can tell how to ask for the rest.
    pub fn call_the_field(&self, name: &str) {
        self.field.replace(name.to_owned());
        self.name_the_field();
    }

    fn name_the_field(&self) {
        let window = self.window.borrow().upgrade();
        if let Some(window) = window.filter(|_| !self.is_on()) {
            let field = window.ime_mirror.element();
            field.set_attribute(LABEL, &self.field.borrow()).ok();
        }
    }

    pub(crate) fn reads(&self, window: &Rc<WebWindowInner>) {
        self.window.replace(Rc::downgrade(window));
        self.name_the_field();
    }
}

pub(crate) struct WebA11y {
    pub(crate) overlay: web_sys::HtmlElement,
    callbacks: RefCell<Option<A11yCallbacks>>,
    adapter: RefCell<Option<Adapter>>,
}

impl WebA11y {
    pub(crate) fn new(canvas: &web_sys::Element) -> anyhow::Result<Self> {
        let overlay = ducktape_a11y_web::overlay(canvas)
            .map_err(|error| anyhow::anyhow!("Failed to lay over the canvas: {error:?}"))?;
        Ok(Self {
            overlay,
            callbacks: RefCell::default(),
            adapter: RefCell::default(),
        })
    }

    pub(crate) fn remove(&self) {
        self.adapter.take();
        self.overlay.remove();
    }
}

impl WebWindowInner {
    pub(crate) fn init_a11y(self: &Rc<Self>, callbacks: A11yCallbacks, reader: &ScreenReader) {
        self.a11y.callbacks.replace(Some(callbacks));
        if reader.is_on() {
            self.start_a11y();
        }
    }

    fn start_a11y(self: &Rc<Self>) {
        if self.a11y.adapter.borrow().is_some() || self.a11y.callbacks.borrow().is_none() {
            return;
        }
        let act = {
            let this = Rc::downgrade(self);
            move |request| {
                let Some(this) = this.upgrade() else {
                    return;
                };
                this.paste_key.is_past();
                if let Some(callbacks) = this.a11y.callbacks.borrow().as_ref() {
                    (callbacks.action)(request);
                }
            }
        };
        let open_keyboard = self.touch_input.then(|| -> Box<dyn Fn()> {
            let this = Rc::downgrade(self);
            Box::new(move || {
                if let Some(this) = this.upgrade() {
                    this.show_virtual_keyboard();
                }
            })
        });
        let write_the_typed_words = {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade() {
                    ImeMirror::schedule_sync(&this);
                }
            }
        };
        let adapter = Adapter::new(
            &self.a11y.overlay,
            &self.canvas,
            self.ime_mirror.clone(),
            act,
            open_keyboard,
            write_the_typed_words,
        );
        match adapter {
            Ok(adapter) => self.a11y.adapter.replace(Some(adapter)),
            Err(error) => {
                log::error!("the page for screen readers: {error:?}");
                return;
            }
        };
        let types = self.with_input_handler(|handler| handler.query_accepts_text_input());
        self.with_a11y(|adapter| adapter.set_typing(types == Some(true)));
        let callbacks = self.a11y.callbacks.borrow();
        let tree = callbacks.as_ref().and_then(|told| (told.activation)());
        if let Some(tree) = tree {
            self.with_a11y(|adapter| adapter.update(tree));
        }
    }

    fn stop_a11y(&self) {
        if self.a11y.adapter.take().is_none() {
            return;
        }
        if let Some(callbacks) = self.a11y.callbacks.borrow().as_ref() {
            (callbacks.deactivation)();
        }
        self.focus_keyboard();
    }

    /// Runs `act` on the page a screen reader reads, and answers whether there is one.
    pub(crate) fn with_a11y(&self, act: impl FnOnce(&Adapter) -> Result<(), JsValue>) -> bool {
        let adapter = self.a11y.adapter.borrow();
        let Some(adapter) = adapter.as_ref() else {
            return false;
        };
        let suppressed = self.suppress_focus_status_events.replace(true);
        if let Err(error) = act(adapter) {
            log::error!("the page for screen readers: {error:?}");
        }
        self.suppress_focus_status_events.set(suppressed);
        true
    }

    /// Gives the keys to what takes them: the hidden field, or while the window is read to a screen
    /// reader, the element of what has gpui's focus.
    pub(crate) fn focus_keyboard(&self) {
        if !self.with_a11y(Adapter::focus) {
            self.ime_mirror.focus();
        }
    }
}
