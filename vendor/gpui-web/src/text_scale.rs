//! How large the browser's own settings make text: the width of one `em` of text no page has sized.

use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;

/// That width in every browser, before the person sets another.
const UNSCALED_EM: f64 = 16.;

pub(crate) struct TextScale {
    probe: web_sys::HtmlElement,
    listener: RefCell<Option<Listener>>,
}

struct Listener {
    observer: web_sys::ResizeObserver,
    _closure: Closure<dyn FnMut()>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

impl TextScale {
    pub(crate) fn new(browser_window: &web_sys::Window) -> Option<Self> {
        let document = browser_window.document()?;
        let probe: web_sys::HtmlElement = document.create_element("div").ok()?.dyn_into().ok()?;
        // A family of its own, since a browser sizes monospaced text apart.
        probe.style().set_css_text(
            "position:absolute;visibility:hidden;font-family:serif;font-size:medium;width:1em;height:0",
        );
        document.body()?.append_child(&probe).ok()?;
        Some(Self {
            probe,
            listener: RefCell::new(None),
        })
    }

    pub(crate) fn factor(&self) -> f32 {
        factor(&self.probe)
    }

    pub(crate) fn on_change(&self, mut callback: Box<dyn FnMut()>) {
        let probe = self.probe.clone();
        let last = Cell::new(self.factor());
        let closure = Closure::<dyn FnMut()>::new(move || {
            let now = factor(&probe);
            if last.replace(now) != now {
                callback();
            }
        });
        let observer = web_sys::ResizeObserver::new(closure.as_ref().unchecked_ref());
        *self.listener.borrow_mut() = observer.ok().map(|observer| {
            observer.observe(&self.probe);
            Listener {
                observer,
                _closure: closure,
            }
        });
    }
}

impl Drop for TextScale {
    fn drop(&mut self) {
        self.probe.remove();
    }
}

fn factor(probe: &web_sys::HtmlElement) -> f32 {
    let em = probe.get_bounding_client_rect().width();
    if em > 0. {
        (em / UNSCALED_EM) as f32
    } else {
        1.
    }
}
