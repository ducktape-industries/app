//! The one Rust library of the iOS extensions, over the items `phone/ios/WakeStore.swift` keeps:
//! `phone/ios/Wake` asks what a push says, who said it and for its pictures, `phone/ios/Widgets` what stands at a
//! glance, each read from its own network (`crates/wake`), and what a card of the lock screen draws.
#[cfg(any(target_os = "ios", test))]
use std::ffi::CString;
#[cfg(target_os = "ios")]
use std::ffi::c_char;
#[cfg(any(target_os = "ios", test))]
use std::path::Path;
#[cfg(any(target_os = "ios", test))]
use wake::{Asks, Items};

#[cfg(any(target_os = "ios", test))]
fn said(said: &impl serde::Serialize) -> Option<CString> {
    CString::new(serde_json::to_string(said).ok()?).ok()
}

#[cfg(any(target_os = "ios", test))]
fn waited<T>(work: impl Future<Output = T>) -> Option<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    Some(runtime.block_on(work))
}

#[cfg(any(target_os = "ios", test))]
fn opened(items: &dyn Items, wake: &str, languages: &str) -> Option<CString> {
    said(&futures::executor::block_on(wake::opened(
        items, wake, languages,
    )))
}

#[cfg(any(target_os = "ios", test))]
fn woken(items: &dyn Items, wake: &str, languages: &str) -> Option<CString> {
    said(&waited(wake::woken(items, wake, languages))?)
}

#[cfg(any(target_os = "ios", test))]
fn who(items: &dyn Items, chain: &str, account: &str) -> Option<CString> {
    said(&waited(wake::who(items, chain, account.parse().ok()?))??)
}

#[cfg(any(target_os = "ios", test))]
fn picture(items: &dyn Items, chain: &str, spelled: &str, folder: &str) -> Option<CString> {
    let name = waited(wake::picture(items, chain, spelled, Path::new(folder)))??;
    CString::new(name).ok()
}

#[cfg(any(target_os = "ios", test))]
fn glance(items: &dyn Items, folder: &str, chain: Option<&str>, rows: u8) -> Option<CString> {
    let asks = match chain {
        None => Asks::Nobody,
        Some("") => Asks::Every,
        Some(chain) => Asks::One(chain),
    };
    said(&waited(wake::glance(items, Path::new(folder), asks, rows))?)
}

#[cfg(any(target_os = "ios", test))]
fn card(card: &str, at: u32, words: &str) -> Option<CString> {
    said(&wake::drawn(card, at, words)?)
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

    /// # Safety
    /// `chain` and `account` are NUL-terminated strings alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_who(
        chain: *const c_char,
        account: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let (chain, account) = unsafe { (CStr::from_ptr(chain), CStr::from_ptr(account)) };
        let (chain, account) = (chain.to_string_lossy(), account.to_string_lossy());
        super::who(&KEPT, &chain, &account).map_or(null_mut(), CString::into_raw)
    }

    /// # Safety
    /// `chain`, `spelled` and `folder` are NUL-terminated strings alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_picture(
        chain: *const c_char,
        spelled: *const c_char,
        folder: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let asked = unsafe {
            [
                CStr::from_ptr(chain),
                CStr::from_ptr(spelled),
                CStr::from_ptr(folder),
            ]
        };
        let [chain, spelled, folder] = asked.map(CStr::to_string_lossy);
        super::picture(&KEPT, &chain, &spelled, &folder).map_or(null_mut(), CString::into_raw)
    }

    /// # Safety
    /// `folder` is a NUL-terminated string alive for the call, and so is `chain` where it is not null.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_glance(
        folder: *const c_char,
        chain: *const c_char,
        rows: u8,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let folder = unsafe { CStr::from_ptr(folder) }.to_string_lossy();
        // SAFETY: the caller's contract above.
        let chain = (!chain.is_null()).then(|| unsafe { CStr::from_ptr(chain) }.to_string_lossy());
        super::glance(&KEPT, &folder, chain.as_deref(), rows).map_or(null_mut(), CString::into_raw)
    }

    /// # Safety
    /// `card` and `words` are NUL-terminated strings alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_card(
        card: *const c_char,
        at: u32,
        words: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let (card, words) = unsafe { (CStr::from_ptr(card), CStr::from_ptr(words)) };
        let (card, words) = (card.to_string_lossy(), words.to_string_lossy());
        super::card(&card, at, &words).map_or(null_mut(), CString::into_raw)
    }
}

/// # Safety
/// `text` is null or came from one of the functions above, and is freed once.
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
    fn a_device_on_no_network_has_nothing_at_a_glance_nobody_and_no_picture() {
        let kept = wake::OneByOne::<Shelf>::default();
        for chain in [None, Some(""), Some("net#00000001")] {
            let said = glance(&kept, "", chain, 3).unwrap();
            let said: serde_json::Value = serde_json::from_slice(said.as_bytes()).unwrap();
            assert_eq!(said, serde_json::json!({ "joined": "no", "panels": [] }));
        }
        assert_eq!(picture(&kept, "net#00000001", "00", ""), None);
        assert_eq!(who(&kept, "net#00000001", "5"), None);
    }

    #[test]
    fn a_card_is_drawn_from_what_it_carries_by_the_names_its_widget_reads() {
        let kept = serde_json::json!({
            "chain": "net#00000001",
            "address": "@org/task/7",
            "asks": [33, 25],
            "seed": "07".repeat(32),
            "title": "출시 노트 쓰기",
            "stages": ["읽기", "초안"],
            "who": { "account": 21, "name": "tech", "agent": true },
        });
        let drawn = card(&kept.to_string(), 1, "").unwrap();
        let drawn: serde_json::Value = serde_json::from_slice(drawn.as_bytes()).unwrap();
        let link = drawn["link"].as_str().unwrap();
        assert!(link.starts_with("duck://"), "{link}");
        let now = serde_json::json!({
            "title": "출시 노트 쓰기",
            "line": "",
            "who": { "account": 21, "name": "tech", "agent": true },
            "stages": [
                { "name": "읽기", "icon": "", "reached": true },
                { "name": "초안", "icon": "", "reached": true },
            ],
            "count": "2/2",
            "share": 0.75,
            "color": "",
            "lit": "",
            "icon": "",
            "since": null,
            "over": "",
            "link": link,
        });
        assert_eq!(drawn, now);
        assert_eq!(card("{}", 1, ""), None);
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
