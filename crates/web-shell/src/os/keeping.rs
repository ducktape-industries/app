//! Whether this browser keeps what the page stores until the person clears it: it says so (`persisted`), or is asked to
//! (`persist`), which asks the person or judges by itself, once per load of the page.

use std::cell::RefCell;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::{JsFuture, future_to_promise};
use web_sys::StorageManager;

thread_local! {
    static ASKED: RefCell<Option<js_sys::Promise>> = const { RefCell::new(None) };
}

fn storage() -> StorageManager {
    crate::node::page().navigator().storage()
}

pub(super) fn says_so() -> rt::Fut<'static, bool> {
    Box::pin(async { yes(storage().persisted()).await })
}

pub(super) fn asked() -> rt::Fut<'static, bool> {
    let promised = ASKED.with_borrow_mut(|asked| {
        let ask = || {
            let storage = storage();
            future_to_promise(async move { Ok(promised(&storage).await.into()) })
        };
        asked.get_or_insert_with(ask).clone()
    });
    Box::pin(async move {
        let answer = JsFuture::from(promised).await;
        answer.is_ok_and(|promised| promised.is_truthy())
    })
}

async fn promised(storage: &StorageManager) -> bool {
    yes(storage.persisted()).await || yes(storage.persist()).await
}

async fn yes(asked: Result<js_sys::Promise, JsValue>) -> bool {
    let Ok(answer) = asked else {
        return false;
    };
    let answer = JsFuture::from(answer).await;
    answer.is_ok_and(|answer| answer.is_truthy())
}

#[cfg(test)]
mod tests {
    use super::promised;
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_test::wasm_bindgen_test;

    async fn answers(storage: &str) -> (bool, u32) {
        let storage = js_sys::eval(&format!("({storage})")).expect("a storage");
        let kept = promised(storage.unchecked_ref()).await;
        let asked = js_sys::Reflect::get(&storage, &"asked".into()).expect("read");
        (kept, asked.as_f64().unwrap_or_default() as u32)
    }

    #[wasm_bindgen_test]
    async fn the_browser_is_asked_to_keep_the_keys_unless_it_already_does() {
        let browser = |persisted: bool, persist: &str| {
            format!(
                "{{ asked: 0, persisted: async () => {persisted}, \
                 persist() {{ this.asked += 1; return {persist}; }} }}"
            )
        };
        let grants = "Promise.resolve(true)";
        assert_eq!(answers(&browser(true, grants)).await, (true, 0));
        assert_eq!(answers(&browser(false, grants)).await, (true, 1));
        let refuses = browser(false, "Promise.resolve(false)");
        assert_eq!(answers(&refuses).await, (false, 1));
        let fails = browser(false, "Promise.reject(new TypeError())");
        assert_eq!(answers(&fails).await, (false, 1));
        assert_eq!(answers("{}").await, (false, 0), "a page with no storage");
    }
}
