//! How a screen reader is let in. A browser never says that one is there, and a window told to one takes about a third
//! more work a frame while a full chat scrolls, so the person asks: with the page's first button, or with a key that the
//! page's field names as it takes the focus. The answer is this browser's, kept for its next visits.

use ducktape_host::contract;
use gpui_kit::web::ScreenReader;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use web_sys::{Element, HtmlElement, KeyboardEvent};

const KEPT: &str = "reader";
const KEY_CODE_OF_Z: u32 = 90;

thread_local! {
    static OFFER: RefCell<Option<Rc<Offer>>> = const { RefCell::new(None) };
}

struct Offer {
    reader: ScreenReader,
    button: HtmlElement,
    announcer: Element,
    is_mac: bool,
    keep: Box<dyn Fn(bool)>,
}

pub fn offer(reader: ScreenReader) {
    let os = contract::os();
    let path = os.dirs().config.join(KEPT);
    let was_on = os.disk().read(&path).is_ok_and(|kept| kept.is_some());
    reader.set(was_on);
    let is_mac = crate::node::page()
        .navigator()
        .platform()
        .is_ok_and(|platform| platform.starts_with("Mac"));
    let keep = move |is_on: bool| {
        let kept = move |_: Option<&[u8]>| Ok(is_on.then(|| b"on".to_vec()));
        drop(ducktape_host::disk::change(&path, kept));
    };
    match Offer::lay(reader, is_mac, Box::new(keep)) {
        Ok(offer) => OFFER.set(Some(offer)),
        Err(error) => web_sys::console::error_2(&"no screen reader is let in".into(), &error),
    }
}

pub fn speak() {
    OFFER.with_borrow(|offer| {
        if let Some(offer) = offer {
            offer.speak();
        }
    });
}

impl Offer {
    fn lay(
        reader: ScreenReader,
        is_mac: bool,
        keep: Box<dyn Fn(bool)>,
    ) -> Result<Rc<Self>, JsValue> {
        let page = crate::node::page();
        let document = page.document().ok_or("the page has no document")?;
        let body = document.body().ok_or("the page has no body")?;
        let button: HtmlElement = document.create_element("button")?.unchecked_into();
        button.set_id("reader");
        let keys = match is_mac {
            true => "Meta+Alt+Z",
            false => "Control+Alt+Z",
        };
        button.set_attribute("aria-keyshortcuts", keys)?;
        let announcer = document.create_element("div")?;
        announcer.set_id("reader-said");
        announcer.set_attribute("role", "status")?;
        body.prepend_with_node_2(&button, &announcer)?;
        let offer = Rc::new(Self {
            reader,
            button,
            announcer,
            is_mac,
            keep,
        });
        offer.speak();
        let of = Rc::downgrade(&offer);
        let pressed = Closure::<dyn Fn()>::new(move || {
            if let Some(offer) = of.upgrade() {
                offer.turn();
            }
        });
        offer
            .button
            .add_event_listener_with_callback("click", pressed.as_ref().unchecked_ref())?;
        pressed.forget();
        let of = Rc::downgrade(&offer);
        let typed = Closure::<dyn Fn(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            let offer = of.upgrade().filter(|offer| offer.is_the_key(&event));
            if let Some(offer) = offer {
                event.prevent_default();
                event.stop_immediate_propagation();
                offer.turn();
            }
        });
        let typed_first = typed.as_ref().unchecked_ref();
        page.add_event_listener_with_callback_and_bool("keydown", typed_first, true)?;
        typed.forget();
        Ok(offer)
    }

    fn is_the_key(&self, event: &KeyboardEvent) -> bool {
        let holds = match self.is_mac {
            true => event.meta_key() && !event.ctrl_key(),
            false => event.ctrl_key() && !event.meta_key(),
        };
        holds
            && event.alt_key()
            && !event.shift_key()
            && event.key_code() == KEY_CODE_OF_Z
            && !event.repeat()
    }

    fn turn(&self) {
        let is_on = !self.reader.is_on();
        let _ = self.button.blur();
        self.reader.set(is_on);
        self.speak();
        let tongue = crate::os::tongue();
        self.announcer.set_text_content(Some(&match is_on {
            true => tongue.says("Screen reader support is on", "스크린 리더 지원을 켰습니다"),
            false => tongue.says(
                "Screen reader support is off",
                "스크린 리더 지원을 껐습니다",
            ),
        }));
        (self.keep)(is_on);
    }

    fn speak(&self) {
        let tongue = crate::os::tongue();
        self.button
            .set_text_content(Some(&match self.reader.is_on() {
                true => tongue.says("Turn off screen reader support", "스크린 리더 지원 끄기"),
                false => tongue.says("Turn on screen reader support", "스크린 리더 지원 켜기"),
            }));
        self.reader.call_the_field(&match self.is_mac {
            true => tongue.says(
                "Ducktape. To use a screen reader, press Command Option Z.",
                "Ducktape. 스크린 리더를 쓰려면 Command Option Z를 누르세요.",
            ),
            false => tongue.says(
                "Ducktape. To use a screen reader, press Control Alt Z.",
                "Ducktape. 스크린 리더를 쓰려면 Control Alt Z를 누르세요.",
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use wasm_bindgen_test::wasm_bindgen_test;
    use web_sys::KeyboardEventInit;

    fn laid(is_mac: bool) -> (Rc<Offer>, Rc<Cell<Option<bool>>>) {
        let kept = Rc::new(Cell::new(None));
        let keeps = kept.clone();
        let keep = move |is_on| keeps.set(Some(is_on));
        let offer = Offer::lay(ScreenReader::default(), is_mac, Box::new(keep));
        (offer.expect("laid"), kept)
    }

    fn removed(offer: &Offer) {
        offer.button.remove();
        offer.announcer.remove();
    }

    fn is_taken(held: fn(&KeyboardEventInit)) -> bool {
        let init = KeyboardEventInit::new();
        init.set_key_code(KEY_CODE_OF_Z);
        init.set_cancelable(true);
        held(&init);
        let event = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init);
        let went = crate::node::page().dispatch_event(&event.expect("a key"));
        !went.expect("dispatched")
    }

    #[wasm_bindgen_test]
    fn the_pages_first_button_lets_a_reader_in_and_the_browser_keeps_it() {
        let (offer, kept) = laid(false);
        let body = crate::node::page().document().unwrap().body().unwrap();
        let first = body.first_element_child().expect("a button");
        assert!(first.is_same_node(Some(&offer.button)));
        assert_eq!(kept.get(), None);
        let turned = [(true, "Turn off", "is on"), (false, "Turn on", "is off")];
        for (is_on, offers, says) in turned {
            offer.button.click();
            assert_eq!(offer.reader.is_on(), is_on);
            assert_eq!(kept.get(), Some(is_on));
            let button = offer.button.text_content().unwrap_or_default();
            assert!(button.starts_with(offers), "{button}");
            let said = offer.announcer.text_content().unwrap_or_default();
            assert!(said.ends_with(says), "{said}");
        }
        removed(&offer);
    }

    #[wasm_bindgen_test]
    fn a_key_lets_a_reader_in_and_no_other_does() {
        let others: [fn(&KeyboardEventInit); 4] = [
            |_| {},
            |held| held.set_ctrl_key(true),
            |held| {
                held.set_ctrl_key(true);
                held.set_alt_key(true);
                held.set_shift_key(true);
            },
            |held| {
                held.set_ctrl_key(true);
                held.set_alt_key(true);
                held.set_repeat(true);
            },
        ];
        let theirs: fn(&KeyboardEventInit) = |held| {
            held.set_ctrl_key(true);
            held.set_alt_key(true);
        };
        let macs: fn(&KeyboardEventInit) = |held| {
            held.set_meta_key(true);
            held.set_alt_key(true);
        };
        for (is_mac, key, not) in [(false, theirs, macs), (true, macs, theirs)] {
            let (offer, _) = laid(is_mac);
            for other in others.into_iter().chain([not]) {
                assert!(!is_taken(other));
                assert!(!offer.reader.is_on());
            }
            assert!(is_taken(key));
            assert!(offer.reader.is_on());
            removed(&offer);
        }
    }
}
