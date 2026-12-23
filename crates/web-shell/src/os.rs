//! The browser's services: kept files in IndexedDB, a WebCrypto device key, sealed secrets, the page's banners, its file
//! dialogs, its passkey touch, its memory as the page reads it, and a throwaway key that signs queries.

mod artifacts;
mod banners;
pub mod disk;
mod files;
mod keeping;
mod key;
mod passkeys;
pub mod secrets;
mod turns;

pub use banners::{ask_on_first_gesture, hear, permission};
use ducktape_host::contract::{
    ArtifactFrames, Artifacts, Banners, Dirs, Files, KeyKind, KeyLevel, KeyRefusal, KeyStorage,
    Limits, MintInvite, NetworkKeys, NewWindow, OsFacts, OsServices, Passkeys, Preload, Secrets,
    Videos,
};
use ducktape_host::memory::{Figure, OsMemory};
use ducktape_host::runtime::Answered;
use std::path::PathBuf;
use std::sync::Arc;
use wasm_bindgen::{JsCast as _, JsValue};

pub struct WebOs {
    dirs: Dirs,
    disk: disk::WebDisk,
    reader: Arc<dyn noded_client::Signer>,
}

impl WebOs {
    pub fn new(disk: disk::WebDisk) -> Self {
        let root = PathBuf::from("/web");
        Self {
            dirs: Dirs {
                cache: root.join("cache"),
                config: root.join("config"),
                data: root.join("data"),
                remotes: root.join("remotes"),
                runtime: root.join("runtime"),
                views_override: None,
            },
            disk,
            reader: Arc::new(reader_key()),
        }
    }
}

fn reader_key() -> commonware_cryptography::ed25519::PrivateKey {
    use commonware_codec::{Copying, DecodeExt as _};
    use rand::RngCore as _;
    let mut seed = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut seed);
    commonware_cryptography::ed25519::PrivateKey::decode(Copying(seed.as_slice()))
        .expect("32 random bytes decode")
}

/// Whether the browser says it has no storage left.
pub(crate) fn is_full(error: &JsValue) -> bool {
    crate::idb::name_of(error) == "QuotaExceededError"
}

pub(crate) fn said(error: &JsValue) -> String {
    if is_full(error) {
        return crate::page::words().full.to_owned();
    }
    js_sys::Reflect::get(error, &JsValue::from_str("message"))
        .ok()
        .and_then(|message| message.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

pub(crate) fn touch_is_the_primary_pointer() -> bool {
    crate::node::page()
        .match_media("(pointer: coarse)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}

impl WebOs {
    fn chain_of(&self, keyring: &str) -> Result<String, KeyRefusal> {
        noded_client::keyring::chain(&self.disk, &self.dirs.remotes, keyring).map_err(|error| {
            KeyRefusal::Broken(format!(
                "This browser can't tell which network its key is for: {error}"
            ))
        })
    }
}

impl OsServices for WebOs {
    fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    fn disk(&self) -> &dyn noded_client::fs::Disk {
        &self.disk
    }

    fn network_keys(&self, keyring: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>> {
        let chain = self.chain_of(keyring);
        Box::pin(async move {
            let chain = chain?;
            Ok(NetworkKeys {
                classical: key::open(&chain, key::KeyOpen::Held).await?,
                moved: key::open_moved(&chain, key::KeyOpen::Held).await?,
            })
        })
    }

    fn make_device_key(
        &self,
        keyring: &str,
        kind: KeyKind,
    ) -> rt::Fut<'static, Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal>> {
        let chain = self.chain_of(keyring);
        Box::pin(async move {
            let chain = chain?;
            match kind {
                KeyKind::Ed25519 => key::open(&chain, key::KeyOpen::Made).await,
                KeyKind::MlDsa65 => key::open_moved(&chain, key::KeyOpen::Made).await,
            }
        })
    }

    fn keeps_keys(&self) -> rt::Fut<'static, bool> {
        keeping::asked()
    }

    fn key_storage(&self, _keyring: &str, _kind: KeyKind) -> Result<KeyStorage, KeyRefusal> {
        Ok(KeyStorage {
            sealed: false,
            level: KeyLevel::Browser,
        })
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        let sealing = crate::node::page().is_secure_context();
        sealing.then_some(&secrets::WebSecrets as &dyn Secrets)
    }

    fn videos(&self) -> Option<&dyn Videos> {
        Some(&Movies)
    }

    fn reader(&self) -> Arc<dyn noded_client::Signer> {
        self.reader.clone()
    }

    fn open_web_page(&self, url: &str) -> bool {
        open_in_a_tab_of_its_own(url);
        true
    }

    fn open_window(&self, address: &str) -> NewWindow {
        ducktape_app::open_web_window(address, |address| {
            open_in_a_tab_of_its_own(&crate::page::page_of(address))
        })
    }

    fn banners(&self) -> &dyn Banners {
        &banners::WebBanners
    }
    fn files(&self) -> Option<&dyn Files> {
        Some(&files::WebFiles)
    }

    fn artifacts(&self) -> Option<&dyn Artifacts> {
        touch_is_the_primary_pointer().then_some(&artifacts::WebArtifacts as &dyn Artifacts)
    }

    fn artifact_frames(&self) -> Option<&dyn ArtifactFrames> {
        (!touch_is_the_primary_pointer()).then_some(&artifacts::WebArtifacts as &dyn ArtifactFrames)
    }

    fn passkeys(&self) -> Option<&dyn Passkeys> {
        Some(&passkeys::WebPasskeys)
    }

    fn take_update(&self) -> bool {
        crate::node::page().location().reload().is_ok()
    }

    fn memory(&self, _regions: bool) -> Option<OsMemory> {
        let shell = wasm_bindgen::memory()
            .unchecked_into::<js_sys::WebAssembly::Memory>()
            .buffer();
        let shell = js_sys::Reflect::get(&shell, &"byteLength".into())
            .ok()?
            .as_f64()? as u64;
        Some(OsMemory {
            figure: Figure::Footprint,
            bytes: shell + ducktape_host_web::seated_memory_bytes(),
            peak: None,
            heap: None,
            graphics: None,
            regions: None,
        })
    }

    fn memory_limit(&self) -> Option<u64> {
        let navigator = crate::node::page().navigator();
        let gib = js_sys::Reflect::get(&navigator, &"deviceMemory".into())
            .ok()?
            .as_f64()?;
        let bytes = gib * f64::from(1u32 << 30);
        (bytes >= 1.0).then_some(bytes as u64)
    }

    fn facts(&self) -> OsFacts {
        OsFacts {
            mac_modifiers: false,
            rss_unit: 1,
            touch_first: touch_is_the_primary_pointer(),
            os_edits_touched_text: false,
            device_label: "Browser",
            device_noun: "browser",
            local_network_page: None,
            one_layout: touch_is_the_primary_pointer(),
            floats: false,
            motion: ducktape_host::motion::IOS,
            os_asks_notices: true,
            feeds_follow_screen: false,
        }
    }

    fn limits(&self) -> Limits {
        Limits {
            loaders: (crate::node::page().navigator().hardware_concurrency() as usize).max(1),
            preload: Preload::Compile,
            revives: false,
            snapshot_to_disk: false,
        }
    }

    fn bundled_view(&self, _: &abi::BlobId) -> Option<Vec<u8>> {
        None
    }

    fn mint_invite(&self, _: MintInvite) -> Option<Answered> {
        None
    }
}

struct Movies;

impl Videos for Movies {
    fn open(
        &self,
        name: &str,
        bytes: Arc<dyn ducktape_av::MovieBytes>,
        paused: bool,
        fit: gpui_kit::ObjectFit,
        cx: &mut gpui_kit::App,
    ) -> gpui_kit::Entity<ducktape_av::Movie> {
        use gpui_kit::AppContext as _;
        cx.new(|cx| ducktape_av::Movie::new(bytes, name, paused, fit, cx))
    }
}

pub(crate) fn open_in_a_tab_of_its_own(url: &str) {
    let opened =
        crate::node::page().open_with_url_and_target_and_features(url, "_blank", "noopener");
    if let Err(error) = opened {
        web_sys::console::error_2(&format!("{url} did not open").into(), &error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    async fn seated(os: &WebOs, genesis: [u8; 32]) -> Vec<u8> {
        let keyring = noded_client::keyring::bind(&os.disk, &os.dirs.remotes, "tabs", 1, &genesis)
            .expect("bound");
        let key = os
            .make_device_key(&keyring, KeyKind::Ed25519)
            .await
            .expect("a key");
        key.expect("made").public_key()
    }

    #[wasm_bindgen_test]
    fn a_browser_with_no_storage_left_is_said_in_the_shells_words() {
        let full = web_sys::DomException::new_with_message_and_name("commit", "QuotaExceededError");
        assert_eq!(said(&full.unwrap()), crate::page::words().full);
    }

    #[wasm_bindgen_test]
    async fn two_tabs_binding_one_name_to_two_chains_seat_two_keys() {
        crate::idb::open().await.expect("IndexedDB opens");
        let first_tab = WebOs::new(disk::WebDisk::load().await.expect("a mirror"));
        let second_tab = WebOs::new(disk::WebDisk::load().await.expect("a mirror"));
        let first = seated(&first_tab, [1; 32]).await;
        let second = seated(&second_tab, [2; 32]).await;
        assert_ne!(first, second, "one key crossed two chains");
        assert_eq!(
            seated(&first_tab, [1; 32]).await,
            first,
            "a chain keeps its key"
        );
    }
}
