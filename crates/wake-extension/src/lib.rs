//! The iOS `Wake` notification service extension's library (`phone/ios/Wake`): a push's wake worded as
//! the notice it names from its own network (`wake::woken`), over the items `phone/ios/WakeStore.swift`
//! keeps, behind two C functions; nothing comes back when nothing is worded.

use std::ffi::{CString, c_char};

#[cfg(any(target_os = "ios", test))]
fn shown(items: &dyn wake::Items, wake: &str) -> Option<CString> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let shown = runtime.block_on(wake::woken(items, wake))?;
    CString::new(serde_json::to_string(&shown).ok()?).ok()
}

#[cfg(target_os = "ios")]
pub mod ios {
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::ptr::null_mut;

    unsafe extern "C" {
        fn ducktape_wake_item_get(
            name: *const c_char,
            value: *mut *mut u8,
            length: *mut usize,
        ) -> *mut c_char;
        fn ducktape_wake_item_set(
            name: *const c_char,
            value: *const u8,
            length: usize,
        ) -> *mut c_char;
        fn free(pointer: *mut c_void);
    }

    struct Store;

    impl wake::Items for Store {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
            let name = CString::new(name).map_err(|error| error.to_string())?;
            let mut value: *mut u8 = null_mut();
            let mut length = 0usize;
            // SAFETY: `name` lives for the call; Swift writes `value` and `length` once.
            said(unsafe { ducktape_wake_item_get(name.as_ptr(), &mut value, &mut length) })?;
            if value.is_null() {
                return Ok(None);
            }
            // SAFETY: non-null, `length` bytes from `malloc`, ours to read and free.
            let kept = unsafe { std::slice::from_raw_parts(value, length) }.to_vec();
            // SAFETY: allocated by `malloc`, freed once, here.
            unsafe { free(value.cast()) };
            Ok(Some(kept))
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), String> {
            let name = CString::new(name).map_err(|error| error.to_string())?;
            // SAFETY: `name` and `value` live for the call, and `length` is `value`'s.
            said(unsafe { ducktape_wake_item_set(name.as_ptr(), value.as_ptr(), value.len()) })
        }
    }

    fn said(error: *mut c_char) -> Result<(), String> {
        if error.is_null() {
            return Ok(());
        }
        // SAFETY: non-null, from `strdup`: NUL-terminated and ours to free.
        let sentence = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: allocated by `strdup` (malloc), freed once, here.
        unsafe { free(error.cast()) };
        Err(sentence)
    }

    #[unsafe(no_mangle)]
    #[allow(
        clippy::missing_safety_doc,
        reason = "a C entry point the Wake extension alone calls, its contract in phone/ios/Wake/Wake.h"
    )]
    pub unsafe extern "C" fn ducktape_wake_compose(wake: *const c_char) -> *mut c_char {
        if wake.is_null() {
            return null_mut();
        }
        // SAFETY: the extension passes the push's `wake` field as a NUL-terminated string alive for this call.
        let Ok(wake) = unsafe { CStr::from_ptr(wake) }.to_str() else {
            return null_mut();
        };
        super::shown(&Store, wake).map_or(null_mut(), CString::into_raw)
    }
}

#[unsafe(no_mangle)]
#[allow(
    clippy::missing_safety_doc,
    reason = "a C entry point the Wake extension alone calls, its contract in phone/ios/Wake/Wake.h"
)]
pub unsafe extern "C" fn ducktape_wake_free(text: *mut c_char) {
    if text.is_null() {
        return;
    }
    // SAFETY: text came from `ducktape_wake_compose`'s `CString::into_raw`, and the extension frees it once.
    drop(unsafe { CString::from_raw(text) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Kept(RefCell<HashMap<String, Vec<u8>>>);

    impl wake::Items for Kept {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.0.borrow().get(name).cloned())
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), String> {
            self.0.borrow_mut().insert(name.to_owned(), value.to_vec());
            Ok(())
        }
    }

    #[test]
    fn a_wake_no_record_opens_shows_nothing_and_marks_nothing() {
        let kept = Kept::default();
        assert!(wake::Items::set(&kept, wake::RECORDS, b"[]").is_ok());
        assert!(shown(&kept, "AAAA").is_none());
        assert_eq!(kept.0.borrow().len(), 1);
    }

    #[test]
    fn records_that_do_not_read_or_are_not_kept_show_nothing() {
        let kept = Kept::default();
        assert!(shown(&kept, "AAAA").is_none());
        assert!(wake::Items::set(&kept, wake::RECORDS, b"not records").is_ok());
        assert!(shown(&kept, "AAAA").is_none());
    }
}
