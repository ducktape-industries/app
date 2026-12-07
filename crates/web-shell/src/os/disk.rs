//! The browser's kept files: a mirror of IndexedDB's `disk` store, read whole before the host starts, and written through
//! on each write, each in a transaction of its own, which IndexedDB runs in the order they were made.

use crate::idb;
use js_sys::{Array, Uint8Array};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use wasm_bindgen::{JsCast as _, JsValue};
use web_sys::IdbTransactionMode;

#[derive(Default)]
pub struct WebDisk(Mutex<HashMap<PathBuf, Vec<u8>>>);

impl WebDisk {
    pub async fn load() -> Result<Self, JsValue> {
        let store = idb::store(idb::DISK, IdbTransactionMode::Readonly)?;
        let paths = idb::answered(store.get_all_keys()?);
        let files = idb::answered(store.get_all()?);
        let paths: Array = paths.await?.unchecked_into();
        let files: Array = files.await?.unchecked_into();
        let mut kept = HashMap::new();
        for (path, bytes) in paths.iter().zip(files.iter()) {
            let path = path
                .as_string()
                .ok_or_else(|| JsValue::from_str("a kept file's path is not a string"))?;
            let bytes: Uint8Array = bytes.dyn_into()?;
            kept.insert(PathBuf::from(path), bytes.to_vec());
        }
        Ok(Self(Mutex::new(kept)))
    }

    fn files(&self) -> MutexGuard<'_, HashMap<PathBuf, Vec<u8>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn key_of(path: &Path) -> std::io::Result<JsValue> {
    path.to_str().map(JsValue::from_str).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "a kept file's path is not UTF-8",
        )
    })
}

fn refused(error: JsValue) -> std::io::Error {
    std::io::Error::other(super::said(&error))
}

impl noded_client::fs::Disk for WebDisk {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.files().get(path).cloned())
    }

    fn hold(&self, _path: &Path) -> std::io::Result<Option<Box<dyn Send>>> {
        Ok(None)
    }

    fn write(&self, path: &Path, bytes: &[u8], _private: bool) -> std::io::Result<()> {
        let key = key_of(path)?;
        idb::written_through(idb::DISK)
            .and_then(|store| store.put_with_key(&Uint8Array::from(bytes), &key))
            .map_err(refused)?;
        self.files().insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn append(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut whole = self.read(path)?.unwrap_or_default();
        whole.extend_from_slice(bytes);
        self.write(path, &whole, false)
    }

    fn remove(&self, path: &Path) -> std::io::Result<()> {
        let key = key_of(path)?;
        idb::written_through(idb::DISK)
            .and_then(|store| store.delete(&key))
            .map_err(refused)?;
        self.files().remove(path);
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        let (from_key, to_key) = (key_of(from)?, key_of(to)?);
        let mut files = self.files();
        let moved = files
            .get(from)
            .cloned()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        let store = idb::written_through(idb::DISK).map_err(refused)?;
        store.delete(&from_key).map_err(refused)?;
        store
            .put_with_key(&Uint8Array::from(moved.as_slice()), &to_key)
            .map_err(refused)?;
        files.remove(from);
        files.insert(to.to_owned(), moved);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::WebDisk;
    use noded_client::fs::Disk as _;
    use std::path::Path;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn writes_land_in_order_and_a_fresh_load_reads_them_back() {
        crate::idb::open().await.expect("IndexedDB opens");
        let disk = WebDisk::load().await.expect("the store loads");
        let (first, moved, renamed) = (
            Path::new("/web/config/first"),
            Path::new("/web/config/moved"),
            Path::new("/web/data/renamed"),
        );
        disk.write(first, b"one", false).expect("written");
        disk.write(moved, b"carried", true).expect("written");
        disk.write(first, b"two", false).expect("written again");
        disk.rename(moved, renamed).expect("renamed");
        let reloaded = WebDisk::load().await.expect("the store loads again");
        assert_eq!(reloaded.read(first).unwrap(), Some(b"two".to_vec()));
        assert_eq!(reloaded.read(moved).unwrap(), None);
        assert_eq!(reloaded.read(renamed).unwrap(), Some(b"carried".to_vec()));
    }
}
