//! What a paste key brings. A browser gives a page the files of a clipboard with the `paste` event
//! of that key and in no other way, and asks the person nothing for it, as it does before
//! `navigator.clipboard` reads. The event comes after the key, so a read the key caused waits for it.

use futures::{FutureExt as _, channel::oneshot, future::Shared};
use gpui::ClipboardItem;
use std::cell::RefCell;

type Brought = Shared<oneshot::Receiver<ClipboardItem>>;

#[derive(Default)]
pub struct PasteKey {
    awaits: RefCell<Option<Awaited>>,
    read: RefCell<Option<Brought>>,
}

struct Awaited {
    is_taken: bool,
    brings: oneshot::Sender<ClipboardItem>,
}

/// What became of a key the page handed to gpui.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyWent {
    /// Nothing took it, so the browser does what the key does.
    ToTheBrowser,
    /// The app took it.
    ToTheApp,
    /// It waits for the answer to a key before it (`Window::hold_keyboard`), and so does what the
    /// browser writes for it.
    Held,
}

impl PasteKey {
    /// Says that a paste key goes down: a read from now on is of what it brings.
    pub fn goes_down(&self) {
        let (brings, brought) = oneshot::channel();
        *self.awaits.borrow_mut() = Some(Awaited {
            is_taken: false,
            brings,
        });
        *self.read.borrow_mut() = Some(brought.shared());
    }

    pub fn went(&self, went: KeyWent) {
        match went {
            KeyWent::ToTheBrowser => {
                self.awaits.take();
                self.read.take();
            }
            KeyWent::ToTheApp => {
                if let Some(awaited) = self.awaits.borrow_mut().as_mut() {
                    awaited.is_taken = true;
                }
            }
            KeyWent::Held => {}
        }
    }

    /// Says that the person pressed something else since: a read from now on asks the browser what
    /// its clipboard holds. One that waits already still hears what the paste key brings.
    pub fn is_past(&self) {
        self.read.take();
    }

    pub fn is_awaited(&self) -> bool {
        self.awaits.borrow().is_some()
    }

    /// Hands `item` to whoever reads, and says whether the app took the key: it pastes then, and
    /// the field that has the focus takes nothing.
    pub fn brings(&self, item: ClipboardItem) -> bool {
        let Some(awaited) = self.awaits.take() else {
            return false;
        };
        awaited.brings.send(item).ok();
        awaited.is_taken
    }

    pub fn read(&self) -> Option<impl Future<Output = Option<ClipboardItem>> + use<>> {
        let brought = self.read.borrow().clone()?;
        Some(brought.map(Result::ok))
    }
}

/// `text` with each line ended as a page's own fields end them: Windows ends a copied one with two
/// characters.
pub(crate) fn with_line_ends(text: String) -> String {
    match text.contains('\r') {
        true => text.replace("\r\n", "\n").replace('\r', "\n"),
        false => text,
    }
}
