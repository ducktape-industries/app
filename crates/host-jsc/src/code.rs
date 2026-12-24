//! The prepared code, apart from WebKit so it is tested everywhere: metered
//! code by the sha256 of its unmetered bytes, kept while anything holds it
//! (contract `Prepared::hold`), and what a load the page refused does to
//! it. One code per hash for every seat that holds it, so a seat's failure
//! never takes the code from another seat: its cached file goes at once,
//! and the next `prepare` meters it again in place.

use crate::lock;
use ducktape_host::contract::{CodeDir, CodeSource, Failure};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

pub(crate) struct Code {
    pub(crate) name: String,
    view_bytes: u64,
    bytes: Mutex<Arc<[u8]>>,
    unloaded: AtomicBool,
    memory: Arc<ducktape_host::memory::Gauge>,
}

impl Code {
    pub(crate) fn new(name: String, hash: [u8; 32], view_bytes: u64, bytes: Vec<u8>) -> Arc<Self> {
        let memory = ducktape_host::memory::track(
            ducktape_host::memory::Group::PreparedCode,
            name.clone(),
            Some(hash),
        );
        memory.set(bytes.len() as u64, None);
        Arc::new(Self {
            name,
            view_bytes,
            bytes: Mutex::new(Arc::from(bytes)),
            unloaded: AtomicBool::new(false),
            memory,
        })
    }

    pub(crate) fn bytes(&self) -> Arc<[u8]> {
        lock(&self.bytes).clone()
    }

    pub(crate) fn not_loaded(&self, cache: Option<&CodeDir>) {
        if let Some(cache) = cache {
            let _gone = std::fs::remove_file(cache.path().join(&self.name));
        }
        self.unloaded.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct Codes {
    held: Mutex<HashMap<[u8; 32], Vec<Weak<Code>>>>,
    metering: Mutex<()>,
}

fn held_code_for_view_byte_budget(codes: &[Weak<Code>], view_bytes: u64) -> Option<Arc<Code>> {
    codes
        .iter()
        .rev()
        .filter_map(Weak::upgrade)
        .find(|code| code.view_bytes == view_bytes)
}

impl Codes {
    fn loaded(&self, hash: &[u8; 32], view_bytes: u64) -> Option<Arc<Code>> {
        let codes = lock(&self.held);
        let held = held_code_for_view_byte_budget(codes.get(hash)?, view_bytes)?;
        (!held.unloaded.load(Ordering::Acquire)).then_some(held)
    }

    pub(crate) fn prepare(
        &self,
        cache: Option<&CodeDir>,
        hash: &[u8; 32],
        code: &[u8],
        view_bytes: u64,
    ) -> Result<(Arc<Code>, CodeSource), Failure> {
        if let Some(held) = self.loaded(hash, view_bytes) {
            return Ok((held, CodeSource::Memory));
        }
        let _metering = lock(&self.metering);
        if let Some(held) = self.loaded(hash, view_bytes) {
            return Ok((held, CodeSource::Memory));
        }
        let (bytes, source) = crate::metered(cache, hash, code, view_bytes)?;
        let mut kept = lock(&self.held);
        kept.retain(|_, codes| {
            codes.retain(|code| code.strong_count() > 0);
            !codes.is_empty()
        });
        let codes = kept.entry(*hash).or_default();
        if let Some(held) = held_code_for_view_byte_budget(codes, view_bytes) {
            if held.unloaded.load(Ordering::Acquire) {
                held.memory.set(bytes.len() as u64, None);
                *lock(&held.bytes) = Arc::from(bytes);
                held.unloaded.store(false, Ordering::Release);
            }
            return Ok((held, source));
        }
        let prepared = Code::new(crate::file_name(hash, view_bytes), *hash, view_bytes, bytes);
        codes.push(Arc::downgrade(&prepared));
        Ok((prepared, source))
    }

    pub(crate) fn held(&self, hash: &[u8; 32]) -> Option<Arc<Code>> {
        lock(&self.held)
            .get(hash)?
            .iter()
            .rev()
            .find_map(Weak::upgrade)
    }

    pub(crate) fn named(&self, name: &str) -> Option<Arc<Code>> {
        lock(&self.held)
            .values()
            .flatten()
            .filter_map(Weak::upgrade)
            .find(|code| code.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    mod memory;

    const VIEW: &str = r#"(module
        (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        (func (export "init"))
        (func (export "tick") (param i32 i32) (result i64) i64.const 0)
        (func (export "snapshot") (result i64) i64.const 0)
        (func (export "restore") (param i32 i32) (result i64) i64.const 0))"#;

    #[test]
    fn code_the_page_could_not_load_stays_for_every_seat_and_is_metered_again() {
        let dir = std::env::temp_dir().join(format!("host-jsc-code-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (hash, budget) = ([7; 32], 4 << 16);
        let file = dir.join(crate::file_name(&hash, budget));
        std::fs::write(&file, b"not wasm").unwrap();
        let cache = CodeDir::open(dir.clone(), crate::suffix());
        let code = wat::parse_str(VIEW).unwrap();
        let codes = Codes::default();

        let (failing, source) = codes.prepare(Some(&cache), &hash, &code, budget).unwrap();
        assert_eq!(source, CodeSource::Disk);
        assert_eq!(memory::bytes(&failing.name), b"not wasm".len() as u64);
        let (other, source) = codes.prepare(Some(&cache), &hash, &code, budget).unwrap();
        assert_eq!(source, CodeSource::Memory);
        assert!(Arc::ptr_eq(&failing, &other));

        failing.not_loaded(Some(&cache));
        drop(failing);
        assert!(!file.exists(), "the corrupt file was kept");
        let seated = codes.held(&hash).expect("the other seat lost its code");
        assert!(Arc::ptr_eq(&seated, &other));
        assert!(
            codes.named(&other.name).is_some(),
            "the page is not served it"
        );

        let (again, source) = codes.prepare(Some(&cache), &hash, &code, budget).unwrap();
        assert_eq!(
            source,
            CodeSource::Cold,
            "the failing seat got the bytes back"
        );
        assert!(Arc::ptr_eq(&again, &other), "two codes for one hash");
        let metered = view_meter::meter(&code, budget).unwrap();
        assert_eq!(memory::bytes(&other.name), metered.len() as u64);
        assert_eq!(&*other.bytes(), &metered[..]);
        assert_eq!(
            std::fs::read(&file).unwrap(),
            metered,
            "the good code is not kept"
        );
        let (_, source) = codes.prepare(Some(&cache), &hash, &code, budget).unwrap();
        assert_eq!(source, CodeSource::Memory);

        drop((seated, other, again));
        assert!(codes.held(&hash).is_none());
        let _gone = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn code_prepared_under_another_memory_setting_stays_for_its_holder() {
        let code = wat::parse_str(VIEW).unwrap();
        let (hash, codes) = ([9; 32], Codes::default());
        let (old, _) = codes.prepare(None, &hash, &code, 4 << 16).unwrap();
        let (new, source) = codes.prepare(None, &hash, &code, 8 << 16).unwrap();
        assert_eq!(source, CodeSource::Cold);
        assert!(!Arc::ptr_eq(&old, &new));
        assert!(Arc::ptr_eq(&codes.held(&hash).unwrap(), &new));
        assert!(Arc::ptr_eq(&codes.named(&old.name).unwrap(), &old));
        let (again, source) = codes.prepare(None, &hash, &code, 4 << 16).unwrap();
        assert_eq!(source, CodeSource::Memory);
        assert!(Arc::ptr_eq(&again, &old));

        drop(new);
        let held = codes.held(&hash).expect("the old code's holder lost it");
        assert!(Arc::ptr_eq(&held, &old));
        drop((held, again, old));
        assert!(codes.held(&hash).is_none());
    }
}
