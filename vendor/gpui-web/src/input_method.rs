//! Whose a key is that goes down while an input method writes: the method's or the app's.
//!
//! Every browser gives a key the method has the code 229, and what the method writes for it comes by events of its
//! own. A key it lets through, as Korean's does the Enter that ends a syllable, comes by its own code, in a Mac's
//! Chrome as a second `keydown` once the composition is over: that one is the app's.
//!
//! A key held with ⌘ is the app's all the same, as in a native window (gpui-macos, `handle_key_event`). A method
//! that is composing ends its composition for one and keeps the key, so the page may hear no more of the press. The
//! app is told of it as the composition ends, for a view's field leaves keys alone until then, and is not told again where
//! the browser does say it twice.

use std::cell::RefCell;
use web_sys::KeyboardEvent;

#[derive(Default)]
pub struct InputMethodKeys(RefCell<Command>);

/// The last key held with ⌘ that went down in a composition.
#[derive(Default)]
enum Command {
    #[default]
    None,
    Waits(KeyboardEvent),
    Told(KeyboardEvent),
}

impl InputMethodKeys {
    /// Whether the app is told of a key as it goes down.
    pub fn gives_to_the_app(&self, key: &KeyboardEvent) -> bool {
        if let Command::Told(told) = self.0.take()
            && is_one_press(&told, key)
        {
            return false;
        }
        if key.key_code() != 229 {
            return true;
        }
        if key.meta_key() && key.is_composing() {
            *self.0.borrow_mut() = Command::Waits(key.clone());
            return false;
        }
        key.meta_key()
    }

    /// Says that a key goes up. A method that is still composing then took the press for itself.
    pub fn goes_up(&self) {
        if matches!(*self.0.borrow(), Command::Waits(_)) {
            self.0.take();
        }
    }

    /// The key that waited for the composition to end, which the app is told of now.
    pub fn composition_ends(&self) -> Option<KeyboardEvent> {
        let Command::Waits(key) = self.0.take() else {
            return None;
        };
        *self.0.borrow_mut() = Command::Told(key.clone());
        Some(key)
    }
}

/// Whether two `keydown`s are of one press. A Mac's Chrome makes both of one event, so they have one time.
fn is_one_press(one: &KeyboardEvent, other: &KeyboardEvent) -> bool {
    one.time_stamp() == other.time_stamp() && one.code() == other.code()
}
