//! This Mac as its registrar's device (`push::Device`): whether the person lets the app's notices show, which macOS asks
//! them once for the whole app (`src/os/macos.rs`), and what its widgets read, where it has them (`src/widgets.rs`). No
//! push reaches a Mac, so it has no address and only reads.
use crate::os::macos;
use crate::shell::entities::Entities;
use gpui_kit::App;
use push::{Address, Allowed, Device, Kept, Kind, Registered, Registrar, RelayAt, Woken};
use std::sync::Arc;

pub(crate) fn init(app: &Entities, cx: &mut App) {
    if macos::bundled() {
        let registrar = Registrar::start(Clone::clone(app), Arc::new(Mac), cx);
        cx.set_global(Registered(registrar));
    }
}

struct Mac;

impl Device for Mac {
    fn kind(&self) -> Kind {
        Kind::Mac
    }

    fn address(&self, _: RelayAt) -> rt::Fut<'static, Option<Address>> {
        Box::pin(std::future::ready(None))
    }

    fn allowed(&self) -> Allowed {
        macos::allowed()
    }

    fn moved(&self) -> async_channel::Receiver<()> {
        macos::moved_or_came_in_front()
    }

    fn items(&self) -> Option<Kept> {
        crate::widgets::kept()
    }

    fn reads_unwoken(&self) -> bool {
        true
    }

    fn shows_unread(&self) -> bool {
        true
    }

    fn show(&self, _: Woken) {}

    fn allow(&self) -> Option<Box<dyn Fn()>> {
        Some(Box::new(macos::ask_or_open_the_page_of_what_they_said))
    }
}
