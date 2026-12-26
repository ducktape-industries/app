//! A newer page than the one running: on each return to the tab and each return online the page's own index is
//! read again, and once it imports another build of this script the host's update notice goes up, whose row
//! loads the page again (`OsServices::take_update`).

use ducktape_host::locale::{Both, Words};
use ducktape_host::session::Shared;
use futures::StreamExt as _;
use gpui_kit::App;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

const SCRIPT: &str = "ducktape_web_shell.";

pub(crate) const READY: Both<&'static str> =
    Both::new("A new Ducktape is ready.", "새 Ducktape가 준비됐습니다.");

pub(crate) const TAKE_IT: Both<&'static str> =
    Both::new("Reload to update.", "새로 고치면 업데이트됩니다.");

pub(crate) fn follow(shared: Shared, cx: &mut App) {
    let page = crate::node::page();
    let Some(document) = page.document() else {
        return;
    };
    let Some(running) = running_build(&document) else {
        return;
    };
    let (tell, mut told) = futures::channel::mpsc::unbounded::<()>();
    let shown = Closure::<dyn Fn()>::new({
        let tell = tell.clone();
        let watched = document.clone();
        move || {
            if watched.visibility_state() == web_sys::VisibilityState::Visible {
                let _ = tell.unbounded_send(());
            }
        }
    });
    let online = Closure::<dyn Fn()>::new(move || {
        let _ = tell.unbounded_send(());
    });
    let heard = [
        document
            .add_event_listener_with_callback("visibilitychange", shown.as_ref().unchecked_ref()),
        page.add_event_listener_with_callback("online", online.as_ref().unchecked_ref()),
    ];
    for unheard in heard.into_iter().filter_map(Result::err) {
        web_sys::console::error_2(&"a newer page is not looked for".into(), &unheard);
    }
    shown.forget();
    online.forget();
    cx.spawn(async move |cx| {
        while told.next().await.is_some() {
            let newer = served_build().await.is_some_and(|served| served != running);
            if newer {
                cx.update(|cx| announce(&shared, cx));
                break;
            }
        }
    })
    .detach();
}

fn announce(shared: &Shared, cx: &mut App) {
    let at = ducktape_host::runtime::notify::wall();
    ducktape_host::runtime::notify::center().lock().post_host(
        READY.into(),
        TAKE_IT.into(),
        "update",
        at,
    );
    shared
        .notifications
        .update(cx, |notifications, cx| notifications.refresh(cx));
    let said = Both::each(|t| Words::joined([READY.said(t), TAKE_IT.said(t)], " "));
    shared.toast.update(cx, |toast, cx| toast.done(said, cx));
    cx.refresh_windows();
}

pub(crate) fn running_build(document: &web_sys::Document) -> Option<String> {
    let script = document.query_selector("script[type=module]").ok()??;
    build_in(&script.text_content()?)
}

async fn served_build() -> Option<String> {
    let init = web_sys::RequestInit::new();
    init.set_cache(web_sys::RequestCache::NoCache);
    let index = format!("{}/", crate::page::PAGE_PATH);
    let fetched = crate::node::page().fetch_with_str_and_init(&index, &init);
    let answer: web_sys::Response = JsFuture::from(fetched).await.ok()?.dyn_into().ok()?;
    if !answer.ok() {
        return None;
    }
    let text = JsFuture::from(answer.text().ok()?).await.ok()?;
    build_in(&text.as_string()?)
}

fn build_in(index: &str) -> Option<String> {
    let from = index.find(SCRIPT)?;
    let named = &index[from..];
    let to = named.find(".js")? + ".js".len();
    Some(named[..to].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[wasm_bindgen_test::wasm_bindgen_test]
    fn the_build_is_the_script_the_index_imports() {
        let index = r#"<script type="module">import init from "/app/ducktape_web_shell.8462581c64174051.js"; init();</script>"#;
        assert_eq!(
            build_in(index).as_deref(),
            Some("ducktape_web_shell.8462581c64174051.js")
        );
        assert_eq!(
            build_in("import init from \"/app/ducktape_web_shell.js\";").as_deref(),
            Some("ducktape_web_shell.js")
        );
        assert_eq!(build_in("<html></html>"), None);
    }
}
