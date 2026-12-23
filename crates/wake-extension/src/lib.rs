//! The iOS `Wake` notification service extension's library (`phone/ios/Wake`): what a push says, by its
//! letter alone and with its notice's words read from its own network (`crates/wake`), over the items
//! `phone/ios/WakeStore.swift` keeps, behind three C functions.
#[cfg(any(target_os = "ios", test))]
use std::ffi::CString;
#[cfg(target_os = "ios")]
use std::ffi::c_char;
#[cfg(any(target_os = "ios", test))]
use wake::{Items, Woken};

#[cfg(any(target_os = "ios", test))]
fn said(woken: &Woken) -> Option<CString> {
    CString::new(serde_json::to_string(woken).ok()?).ok()
}

#[cfg(any(target_os = "ios", test))]
fn opened(items: &dyn Items, wake: &str, languages: &str) -> Option<CString> {
    said(&futures::executor::block_on(wake::opened(
        items, wake, languages,
    )))
}

#[cfg(any(target_os = "ios", test))]
fn woken(items: &dyn Items, wake: &str, languages: &str) -> Option<CString> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    said(&runtime.block_on(wake::woken(items, wake, languages)))
}

#[cfg(target_os = "ios")]
pub mod ios {
    use ducktape_locale::{Phrase, phrase};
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

    static KEPT: wake::OneByOne<WakeStore> = wake::OneByOne::new(WakeStore);

    struct WakeStore;

    impl wake::Store for WakeStore {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
            let name = c_string(name)?;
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

        fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
            let name = c_string(name)?;
            // SAFETY: `name` and `value` live for the call, and `length` is `value`'s.
            said(unsafe { ducktape_wake_item_set(name.as_ptr(), value.as_ptr(), value.len()) })
        }
    }

    fn c_string(name: &str) -> Result<CString, Phrase> {
        CString::new(name).map_err(|error| refused(&error.to_string()))
    }

    fn refused(why: &str) -> Phrase {
        phrase(
            format!("this device's store refused: {why}"),
            format!("이 기기의 저장소가 거부했습니다: {why}"),
        )
    }

    fn said(error: *mut c_char) -> Result<(), Phrase> {
        if error.is_null() {
            return Ok(());
        }
        // SAFETY: non-null, from `strdup`: NUL-terminated and ours to free.
        let sentence = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: allocated by `strdup` (malloc), freed once, here.
        unsafe { free(error.cast()) };
        Err(refused(&sentence))
    }

    /// The two texts of a call, and what `says` them.
    ///
    /// # Safety
    /// `wake` and `languages` are NUL-terminated strings alive for the call.
    unsafe fn answered(
        wake: *const c_char,
        languages: *const c_char,
        says: fn(&dyn wake::Items, &str, &str) -> Option<CString>,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let (wake, languages) = unsafe { (CStr::from_ptr(wake), CStr::from_ptr(languages)) };
        let (wake, languages) = (wake.to_string_lossy(), languages.to_string_lossy());
        says(&KEPT, &wake, &languages).map_or(null_mut(), CString::into_raw)
    }

    /// # Safety
    /// `wake` and `languages` are NUL-terminated strings alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_opened(
        wake: *const c_char,
        languages: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        unsafe { answered(wake, languages, super::opened) }
    }

    /// # Safety
    /// `wake` and `languages` are NUL-terminated strings alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_woken(
        wake: *const c_char,
        languages: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        unsafe { answered(wake, languages, super::woken) }
    }
}

/// # Safety
/// `text` is null or came from one of the two functions above, and is freed once.
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_wake_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: the caller's contract above.
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Phrase;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Shelf(Mutex<HashMap<String, Vec<u8>>>);

    impl wake::Store for Shelf {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
            Ok(self.0.lock().unwrap().get(name).cloned())
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
            let value = value.to_vec();
            self.0.lock().unwrap().insert(name.to_owned(), value);
            Ok(())
        }
    }

    #[test]
    fn a_push_nothing_here_opens_is_still_said() {
        for says in [opened, woken] {
            let kept = wake::OneByOne::<Shelf>::default();
            let said = says(&kept, "AAAA", "ko-KR,en").unwrap();
            let said: serde_json::Value = serde_json::from_slice(said.as_bytes()).unwrap();
            assert_eq!(
                (&said["kind"], &said["title"]),
                (&"unread".into(), &"Ducktape".into())
            );
            assert_eq!(
                said["body"],
                "이 기기에서 열지 못한 알림이 왔습니다. Ducktape를 열어 확인하세요."
            );
            assert!(
                kept.store.0.lock().unwrap().is_empty(),
                "a push no network sent was marked"
            );
        }
    }
}
