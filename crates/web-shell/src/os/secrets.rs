//! This browser's secrets as the host reads them (`contract::Secrets`), kept by `ducktape-web-store`; one the browser refused
//! to keep is told to the person, as a refused file is.

use ducktape_host::contract::{KeyRefusal, Secrets};
use ducktape_host::disk::Why;
use ducktape_web_store::idb;
use ducktape_web_store::secrets::{self, Unread};
use std::path::Path;
use wasm_bindgen::JsValue;

pub struct WebSecrets;

impl Secrets for WebSecrets {
    fn get(&self, name: &str) -> rt::Fut<'static, Result<Option<Vec<u8>>, KeyRefusal>> {
        let name = name.to_owned();
        Box::pin(async move { secrets::get(&name).await.map_err(unread) })
    }

    fn set(&self, name: &str, value: Option<Vec<u8>>) -> rt::Fut<'static, Result<(), KeyRefusal>> {
        let name = name.to_owned();
        Box::pin(async move {
            let landed = secrets::set(&name, value.as_deref()).await;
            match &landed {
                Ok(()) => ducktape_host::disk::kept(Path::new(&name)),
                Err(error) => ducktape_host::disk::refused(Path::new(&name), why(error)),
            }
            landed.map_err(refused)
        })
    }
}

fn why(error: &JsValue) -> Why {
    match idb::is_full(error) {
        true => Why::Full,
        false => Why::Said(super::said(error)),
    }
}

fn unread(unread: Unread) -> KeyRefusal {
    match unread {
        Unread::Refused(error) => refused(error),
        Unread::Broken(error) => KeyRefusal::Broken(super::faulted(
            "A secret this browser keeps does not open",
            "이 브라우저에 보관한 비밀 값이 열리지 않습니다",
            &error,
        )),
    }
}

fn refused(error: JsValue) -> KeyRefusal {
    KeyRefusal::Denied(super::faulted(
        "This browser's key store refused",
        "이 브라우저의 키 저장소가 거부했습니다",
        &error,
    ))
}

#[cfg(test)]
mod tests {
    use super::WebSecrets;
    use ducktape_host::contract::{KeyRefusal, Secrets as _};
    use ducktape_web_store::idb;
    use js_sys::Uint8Array;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn a_secret_that_does_not_open_is_refused_and_never_reads_as_none() {
        let name = "view-secret:t:aa01:chat:cut_2fshort";
        let cut = Uint8Array::from(&[7u8; 40][..]);
        idb::put(idb::SEALED, name, Some(&cut)).await.expect("put");
        let read = WebSecrets.get(name).await;
        assert!(matches!(read, Err(KeyRefusal::Broken(_))), "{read:?}");
    }
}
