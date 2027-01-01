//! The browser's services: kept files in IndexedDB, a WebCrypto device key, sealed secrets, the page's banners, its file
//! dialogs, its passkey touch, its memory as the page reads it, and a throwaway key that signs queries.

mod artifacts;
mod banners;
mod code;
pub mod disk;
mod files;
mod grammars;
mod keeping;
mod key;
mod passkeys;
pub mod secrets;

use crate::node::ReadsLink;
use crate::shell::Shell;
pub use banners::{bannered, hear, permission};
use ducktape_host::contract::{
    ArtifactFrames, Artifacts, Banners, CodeStore, Dirs, Files, KeyKind, KeyLevel, KeyRefusal,
    KeyStorage, Lending, Limits, MintInvite, Minted, NetworkKeys, NewWindow, OsFacts, OsServices,
    Passkeys, Preload, Secrets, TabHistory, Videos,
};
use ducktape_host::locale::{Phrase, Spoken, Tongue};
use ducktape_host::memory::{Figure, OsMemory};
use ducktape_web_store::{idb, turns::UNGRANTED};
use noded_client::fs::Disk;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use wasm_bindgen::{JsCast as _, JsValue};

static SPOKEN: Spoken = Spoken::new();

thread_local! {
    static TOUCH_FIRST: Option<web_sys::MediaQueryList> =
        (crate::node::page().match_media("(pointer: coarse)")).ok().flatten();
}

/// The language the shell speaks, for what the page says in elements of its own.
pub(crate) fn tongue() -> Tongue {
    SPOKEN.now()
}

pub struct WebOs {
    dirs: Dirs,
    disk: Box<dyn Disk>,
    reads: Option<ReadsLink>,
    reader: Arc<dyn noded_client::Signer>,
    shell: Shell,
}

impl WebOs {
    pub fn new(disk: Box<dyn Disk>, reads: Option<ReadsLink>, shell: Shell) -> Self {
        let root = PathBuf::from("/web");
        let given = reads.as_ref().and_then(|link| link.seed);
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
            reads,
            reader: Arc::new(reader_key(given.unwrap_or_else(thrown_away))),
            shell,
        }
    }
}

/// The secrets the page keeps, none where the browser seals nothing.
pub fn kept_secrets() -> Option<&'static dyn Secrets> {
    let sealing = crate::node::page().is_secure_context();
    sealing.then_some(&secrets::WebSecrets as &dyn Secrets)
}

fn thrown_away() -> [u8; 32] {
    use rand::RngCore as _;
    let mut seed = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut seed);
    seed
}

fn reader_key(seed: [u8; 32]) -> commonware_cryptography::ed25519::PrivateKey {
    use commonware_codec::{Copying, DecodeExt as _};
    commonware_cryptography::ed25519::PrivateKey::decode(Copying(seed.as_slice()))
        .expect("any 32 bytes are a seed")
}

/// Why the browser refused: in the shell's words where it has them, else in the browser's own.
pub(crate) fn said(error: &JsValue) -> Phrase {
    match idb::name_of(error).as_str() {
        _ if idb::is_full(error) => phrase!(browser_has_no_storage_left),
        idb::OUTDATED => phrase!(newer_ducktape_is_open),
        UNGRANTED => phrase!(browser_ended_lock_it_did),
        _ => Phrase::as_is(ducktape_web_store::said(error)),
    }
}

/// [`said`], to a log.
pub(crate) fn logged(error: &JsValue) -> String {
    said(error).english().to_string()
}

pub(crate) fn touch_is_the_primary_pointer() -> bool {
    TOUCH_FIRST.with(|asked| asked.as_ref().is_some_and(|asked| asked.matches()))
}

impl WebOs {
    fn chain_of(&self, keyring: &str) -> Result<String, KeyRefusal> {
        noded_client::keyring::chain(&*self.disk, &self.dirs.remotes, keyring)
            .map_err(|error| KeyRefusal::Broken(phrase!(this_browser_cant_tell_which, error)))
    }
}

impl OsServices for WebOs {
    fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    fn disk(&self) -> &dyn Disk {
        &*self.disk
    }

    fn network_keys(&self, keyring: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>> {
        let chain = self.chain_of(keyring);
        Box::pin(async move {
            let chain = chain?;
            Ok(NetworkKeys {
                classical: key::open_classical(&chain).await?,
                moved: key::held(&chain).await?,
                password_locked: false,
            })
        })
    }

    fn make_device_key(
        &self,
        keyring: &str,
    ) -> rt::Fut<'static, Result<Arc<dyn noded_client::Signer>, KeyRefusal>> {
        let chain = self.chain_of(keyring);
        Box::pin(async move {
            let chain = chain?;
            key::made(&chain).await
        })
    }

    fn keeps_keys(&self) -> rt::Fut<'static, bool> {
        keeping::says_so()
    }

    fn asked_to_keep_keys(&self) -> rt::Fut<'static, bool> {
        keeping::asked()
    }

    fn key_storage(&self, _keyring: &str, _kind: KeyKind) -> Result<KeyStorage, KeyRefusal> {
        Ok(KeyStorage {
            sealed: false,
            level: KeyLevel::Browser,
        })
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        kept_secrets().filter(|_| !self.reads_only())
    }

    fn lending(&self) -> Option<&dyn Lending> {
        static LENT: LazyLock<push::LentIn> =
            LazyLock::new(|| push::LentIn(Arc::new(push::Secrets)));
        self.secrets().map(|_| &*LENT as &dyn Lending)
    }

    fn code(&self) -> &dyn CodeStore {
        &code::WebCode
    }

    fn tab_history(&self) -> Option<&dyn TabHistory> {
        Some(&crate::tab_history::TabList)
    }

    fn videos(&self) -> Option<&dyn Videos> {
        Some(&Movies)
    }

    fn reader(&self) -> Arc<dyn noded_client::Signer> {
        self.reader.clone()
    }

    fn reads_only(&self) -> bool {
        self.reads.is_some()
    }

    fn open_web_page(&self, url: &str) -> bool {
        open_in_a_tab_of_its_own(url);
        true
    }

    fn open_window(&self, address: &str) -> NewWindow {
        ducktape_app::open_web_window(address, |address| {
            let hash = self.reads.as_ref().map_or("", |link| &link.hash);
            open_in_a_tab_of_its_own(&format!("{}{hash}", crate::page::page_of(address)))
        })
    }

    fn banners(&self) -> &dyn Banners {
        &banners::WebBanners
    }
    fn files(&self) -> Option<&dyn Files> {
        Some(&files::WebFiles)
    }

    fn artifacts(&self) -> Option<&dyn Artifacts> {
        Some(&artifacts::WebArtifacts)
    }

    fn artifact_frames(&self) -> Option<&dyn ArtifactFrames> {
        (self.shell == Shell::Desk).then_some(&artifacts::WebArtifacts as &dyn ArtifactFrames)
    }

    fn passkeys(&self) -> Option<&dyn Passkeys> {
        Some(&passkeys::WebPasskeys)
    }

    fn starts_over(&self) -> bool {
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

    fn grammar(
        &self,
        file: &str,
    ) -> rt::Fut<'static, std::io::Result<std::borrow::Cow<'static, [u8]>>> {
        Box::pin(grammars::read(file.to_owned()))
    }

    fn speaks(&self, tongue: Tongue) {
        SPOKEN.tell(tongue);
        let root = crate::node::page()
            .document()
            .and_then(|document| document.document_element());
        if let Some(root) = root {
            let _ = root.set_attribute("lang", tongue.language());
        }
        crate::reader::speak();
    }

    fn tongue(&self) -> Tongue {
        tongue()
    }

    fn facts(&self) -> OsFacts {
        OsFacts {
            mac_modifiers: false,
            touch_first: touch_is_the_primary_pointer(),
            os_edits_touched_text: false,
            tells_the_keyboard_ahead: false,
            device_label: "Browser",
            device_noun: crate::sentences::browser,
            local_network_page: None,
            floats: false,
            draws_the_title_bar: false,
            motion: ducktape_host::motion::IOS,
            os_asks_notices: true,
            notices_show_in_front: false,
            feeds_wait_to_be_shown: false,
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

    fn mint_invite(&self, _: MintInvite) -> Option<Minted> {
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
        let keyring = noded_client::keyring::bind(&*os.disk, &os.dirs.remotes, "tabs", 1, &genesis);
        let keyring = keyring.await.expect("bound");
        let key = os.make_device_key(&keyring).await.expect("a key");
        key.public_key()
    }

    #[wasm_bindgen_test]
    fn a_full_browser_and_a_newer_tab_are_said_in_the_shells_words() {
        let named = |name| web_sys::DomException::new_with_message_and_name("commit", name);
        let full = said(&named("QuotaExceededError").unwrap());
        assert_eq!(
            full.said(Tongue::brought("ko")),
            "이 브라우저에 Ducktape가 쓸 저장 공간이 남아 있지 않습니다."
        );
        let outdated = said(&idb::outdated());
        assert_eq!(
            outdated.said(Tongue::brought("ko")),
            "다른 탭에서 이보다 새 버전의 Ducktape를 사용 중입니다. 계속하려면 이 탭을 새로 고치세요."
        );
        let ungranted = said(&named(UNGRANTED).unwrap());
        assert_ne!(ungranted.said(Tongue::brought("ko")), "commit");
    }

    #[wasm_bindgen_test]
    async fn two_tabs_binding_one_name_to_two_chains_seat_two_keys() {
        key::tests::on_the_pages_own_workers();
        idb::open().await.expect("IndexedDB opens");
        let tab = async || {
            let mirror = disk::WebDisk::load().await.expect("a mirror");
            WebOs::new(Box::new(mirror), None, Shell::Desk)
        };
        let (first_tab, second_tab) = (tab().await, tab().await);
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
