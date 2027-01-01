//! The one Rust library of the iOS extensions and the Mac's, over the items `phone/ios/WakeStore.swift` keeps:
//! `phone/ios/Wake` asks what a push says with who said it and its pictures, `phone/ios/Widgets`, which
//! `packaging/widgets` builds for the Mac too, what stands at a glance and how far along one thing is, read from its own
//! network (`crates/wake`), and what a card of the lock screen draws.
#[cfg(all(target_vendor = "apple", not(test)))]
use std::ffi::c_char;
#[cfg(any(target_vendor = "apple", test))]
use std::ffi::{CStr, CString};
#[cfg(any(target_vendor = "apple", test))]
use std::path::Path;
#[cfg(any(target_vendor = "apple", test))]
use wake::{Asks, Items};

#[cfg(any(target_vendor = "apple", test))]
fn said(said: &impl serde::Serialize) -> Option<CString> {
    CString::new(serde_json::to_string(said).ok()?).ok()
}

#[cfg(any(target_vendor = "apple", test))]
fn waited<T>(work: impl Future<Output = T>) -> Option<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    Some(runtime.block_on(work))
}

#[cfg(any(target_vendor = "apple", test))]
fn opened(items: &dyn Items, wake: &str, languages: &str) -> Option<CString> {
    said(&futures::executor::block_on(wake::opened(
        items, wake, languages,
    )))
}

#[cfg(any(target_vendor = "apple", test))]
fn bannered(items: &dyn Items, id: &str) -> Option<CString> {
    CString::new(futures::executor::block_on(wake::bannered(items, id))?).ok()
}

#[cfg(any(target_vendor = "apple", test))]
fn message(items: &dyn Items, wake: &str, languages: &str, folder: &str, stands: &dyn Fn(&CStr)) {
    let told = |message: &wake::Message| {
        if let Some(message) = said(message) {
            stands(&message);
        }
    };
    waited(wake::message(
        items,
        wake,
        languages,
        Path::new(folder),
        &told,
    ));
}

#[cfg(any(target_vendor = "apple", test))]
fn glance(
    items: &dyn Items,
    folder: &str,
    chain: Option<&str>,
    rows: u8,
    languages: &str,
) -> Option<CString> {
    let asks = match chain {
        None => Asks::Nobody,
        Some("") => Asks::Every,
        Some(chain) => Asks::One(chain),
    };
    let glance = wake::glance(items, Path::new(folder), asks, rows, languages);
    said(&waited(glance)?)
}

#[cfg(any(target_vendor = "apple", test))]
fn followed(items: &dyn Items, folder: &str, named: &str, languages: &str) -> Option<CString> {
    let now = wake::followed(items, Path::new(folder), named, languages);
    said(&waited(now)??)
}

#[cfg(any(target_vendor = "apple", test))]
fn card(card: &str, at: u32, words: &str) -> Option<CString> {
    said(&wake::drawn(card, at, words)?)
}

#[cfg(all(target_vendor = "apple", not(test)))]
pub mod apple {
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::ptr::null_mut;
    use wake::swift::Swift;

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
    }

    // SAFETY: `phone/ios/WakeStore.swift`'s two functions, which keep the contract, are linked beside this library.
    static KEPT: wake::OneByOne<Swift> =
        wake::OneByOne::new(unsafe { Swift::new(ducktape_wake_item_get, ducktape_wake_item_set) });

    /// # Safety
    /// `wake` and `languages` are NUL-terminated strings alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_opened(
        wake: *const c_char,
        languages: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let (wake, languages) = unsafe { (CStr::from_ptr(wake), CStr::from_ptr(languages)) };
        let (wake, languages) = (wake.to_string_lossy(), languages.to_string_lossy());
        super::opened(&KEPT, &wake, &languages).map_or(null_mut(), CString::into_raw)
    }

    /// # Safety
    /// `id` is a NUL-terminated string alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_bannered(id: *const c_char) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let id = unsafe { CStr::from_ptr(id) }.to_string_lossy();
        super::bannered(&KEPT, &id).map_or(null_mut(), CString::into_raw)
    }

    /// # Safety
    /// `wake`, `languages` and `folder` are NUL-terminated strings alive for the call, and `stands` takes `context` on
    /// this thread before the call returns.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_message(
        wake: *const c_char,
        languages: *const c_char,
        folder: *const c_char,
        stands: extern "C" fn(*const c_char, *mut c_void),
        context: *mut c_void,
    ) {
        // SAFETY: the caller's contract above.
        let asked = unsafe {
            [
                CStr::from_ptr(wake),
                CStr::from_ptr(languages),
                CStr::from_ptr(folder),
            ]
        };
        let [wake, languages, folder] = asked.map(CStr::to_string_lossy);
        let told = |message: &CStr| stands(message.as_ptr(), context);
        super::message(&KEPT, &wake, &languages, &folder, &told);
    }

    /// # Safety
    /// `folder` and `languages` are NUL-terminated strings alive for the call, and so is `chain` where it is not null.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_glance(
        folder: *const c_char,
        chain: *const c_char,
        rows: u8,
        languages: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let (folder, languages) = unsafe { (CStr::from_ptr(folder), CStr::from_ptr(languages)) };
        let (folder, languages) = (folder.to_string_lossy(), languages.to_string_lossy());
        // SAFETY: the caller's contract above.
        let chain = (!chain.is_null()).then(|| unsafe { CStr::from_ptr(chain) }.to_string_lossy());
        super::glance(&KEPT, &folder, chain.as_deref(), rows, &languages)
            .map_or(null_mut(), CString::into_raw)
    }

    /// # Safety
    /// `folder`, `named` and `languages` are NUL-terminated strings alive for the call.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn ducktape_wake_followed(
        folder: *const c_char,
        named: *const c_char,
        languages: *const c_char,
    ) -> *mut c_char {
        // SAFETY: the caller's contract above.
        let asked = unsafe {
            [
                CStr::from_ptr(folder),
                CStr::from_ptr(named),
                CStr::from_ptr(languages),
            ]
        };
        let [folder, named, languages] = asked.map(CStr::to_string_lossy);
        super::followed(&KEPT, &folder, &named, &languages).map_or(null_mut(), CString::into_raw)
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
#[cfg(all(target_vendor = "apple", not(test)))]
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
    fn a_device_on_no_network_has_nothing_at_a_glance() {
        let kept = wake::OneByOne::<Shelf>::default();
        for chain in [None, Some(""), Some("net#00000001")] {
            let said = glance(&kept, "", chain, 3, "ko").unwrap();
            let said: serde_json::Value = serde_json::from_slice(said.as_bytes()).unwrap();
            assert_eq!(
                said,
                serde_json::json!({ "joined": "no", "panels": [], "uses": [], "highlight": null })
            );
        }
        assert_eq!(
            followed(&kept, "", "net#00000001 33 25 @org/task/7", "ko"),
            None
        );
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
            "tongue": "ko",
        });
        let drawn = card(&kept.to_string(), 1, "").unwrap();
        let drawn: serde_json::Value = serde_json::from_slice(drawn.as_bytes()).unwrap();
        let link = drawn["link"].as_str().unwrap();
        assert!(link.starts_with("duck://"), "{link}");
        let frames = drawn["drawn"].as_object().unwrap().keys();
        let frames: Vec<&str> = frames.map(String::as_str).collect();
        let every = ["card", "medium", "sign", "small", "strip", "tail"];
        assert_eq!(frames, every);
        let sign = serde_json::json!({
            "ground": null,
            "piece": { "is": "face", "who": { "name": "tech", "picture": "", "agent": true }, "side": 22 },
        });
        assert_eq!(drawn["drawn"]["sign"], sign);
        let tail = serde_json::json!({
            "is": "words",
            "text": "2/2",
            "style": { "size": 14, "bold": true, "ink": { "tone": "accent", "own": null }, "lines": 1 },
        });
        assert_eq!(drawn["drawn"]["tail"]["piece"], tail);
        let older = &drawn["highlight"];
        assert!(older.is_null(), "a card an app before the highlight put up");
        assert_eq!(card("{}", 1, ""), None);
    }

    #[test]
    fn a_push_whose_notice_the_app_bannered_is_told_which_banner() {
        let kept = wake::OneByOne::<Shelf>::default();
        let banners = [("net#00000001/7".to_owned(), "0a1b".to_owned())].into();
        futures::executor::block_on(wake::leaves(&kept, &banners)).unwrap();
        let banner = bannered(&kept, "net#00000001/7");
        assert_eq!(banner.as_deref(), Some(c"0a1b"));
        assert_eq!(bannered(&kept, "net#00000001/8"), None);
    }

    #[test]
    fn a_push_nothing_here_opens_is_still_said() {
        let kept = wake::OneByOne::<Shelf>::default();
        let read = |text: &CStr| serde_json::from_slice(text.to_bytes()).unwrap();
        let said: serde_json::Value = read(&opened(&kept, "AAAA", "ko-KR,en").unwrap());
        assert_eq!(
            (&said["kind"], &said["title"]),
            (&"unread".into(), &"Ducktape".into())
        );
        assert_eq!(
            said["body"],
            "이 기기에서 열지 못한 알림이 왔습니다. Ducktape를 열어 확인하세요."
        );
        let stood = Mutex::new(Vec::new());
        message(&kept, "AAAA", "ko-KR,en", "", &|text| {
            stood.lock().unwrap().push(read(text));
        });
        let message = serde_json::json!({ "said": said, "who": null, "picture": "", "logo": "" });
        assert_eq!(*stood.lock().unwrap(), [message]);
        assert!(
            kept.store.0.lock().unwrap().is_empty(),
            "a push no network sent was marked"
        );
    }
}
