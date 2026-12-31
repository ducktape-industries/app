//! Where the page leaves word of a crash for its next start: this address's own storage in the browser, which has the
//! words once the call returns.

use ducktape_host::crash::Keeps;

pub(crate) struct PageStorage;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn key(name: &str) -> String {
    format!("ducktape/{name}")
}

impl Keeps for PageStorage {
    fn read(&self, name: &str) -> Option<String> {
        storage()?.get_item(&key(name)).ok()?
    }

    fn write(&self, name: &str, text: &str) {
        let _ = storage().map(|storage| storage.set_item(&key(name), text));
    }

    fn remove(&self, name: &str) {
        let _ = storage().map(|storage| storage.remove_item(&key(name)));
    }
}
