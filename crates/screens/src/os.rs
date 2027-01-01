//! The computer or phone a screen is drawn for: what the renderer asks a shell. A picture has no person
//! behind it, so it keeps no file, holds no key and raises no notice.
use abi::Scheme;
use ducktape_host::contract::{
    self, Banners, Dirs, KeyKind, KeyLevel, KeyRefusal, KeyStorage, Limits, MintInvite, Minted,
    NetworkKeys, OsFacts, OsServices, Preload, Secrets,
};
use ducktape_host::locale::{Phrase, Tongue};
use ducktape_host::motion;
use ducktape_host::runtime::notify::{Click, Notice};
use noded_client::fs::{Disk, Native};
use noded_client::{SignError, Signer};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

const NOBODY: &str = "a picture has nobody to ask";

pub struct Still {
    dirs: Dirs,
    touch: AtomicBool,
}

static STILL: LazyLock<Arc<Still>> = LazyLock::new(|| {
    let nowhere = PathBuf::new;
    Arc::new(Still {
        dirs: Dirs {
            cache: nowhere(),
            config: nowhere(),
            data: nowhere(),
            remotes: nowhere(),
            runtime: nowhere(),
            views_override: None,
        },
        touch: AtomicBool::new(false),
    })
});

/// The screens drawn from now on are a phone's, or a computer's.
pub fn draws_for(touch: bool) {
    STILL.touch.store(touch, Ordering::Relaxed);
    contract::install(STILL.clone());
}

fn nobody() -> KeyRefusal {
    KeyRefusal::NoStore(Phrase::as_is(NOBODY))
}

impl OsServices for Still {
    fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    fn disk(&self) -> &dyn Disk {
        &Native
    }

    fn network_keys(&self, _: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>> {
        Box::pin(std::future::ready(Err(nobody())))
    }

    fn make_device_key(&self, _: &str) -> rt::Fut<'static, Result<Arc<dyn Signer>, KeyRefusal>> {
        Box::pin(std::future::ready(Err(nobody())))
    }

    fn key_storage(&self, _: &str, _: KeyKind) -> Result<KeyStorage, KeyRefusal> {
        Ok(KeyStorage {
            sealed: false,
            level: KeyLevel::File,
        })
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        None
    }

    fn reader(&self) -> Arc<dyn Signer> {
        Arc::new(Nobody)
    }

    fn banners(&self) -> &dyn Banners {
        &Nobody
    }

    fn tongue(&self) -> Tongue {
        Tongue::ENGLISH
    }

    fn facts(&self) -> OsFacts {
        let touch = self.touch.load(Ordering::Relaxed);
        OsFacts {
            mac_modifiers: false,
            touch_first: touch,
            os_edits_touched_text: false,
            tells_the_keyboard_ahead: false,
            device_label: "Picture",
            device_noun: Phrase::as_is(if touch { "phone" } else { "computer" }),
            local_network_page: None,
            floats: !touch,
            draws_the_title_bar: false,
            motion: if touch { motion::IOS } else { motion::POINTER },
            os_asks_notices: true,
            notices_show_in_front: false,
            feeds_wait_to_be_shown: false,
        }
    }

    fn limits(&self) -> Limits {
        Limits {
            loaders: 1,
            preload: Preload::Compile,
            revives: false,
            snapshot_to_disk: false,
        }
    }

    fn mint_invite(&self, _: MintInvite) -> Option<Minted> {
        None
    }
}

struct Nobody;

impl Signer for Nobody {
    fn scheme(&self) -> Scheme {
        Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        vec![0; 32]
    }

    fn sign<'a>(&'a self, _: &'a [u8], _: &'a [u8]) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        Box::pin(std::future::ready(Err(SignError(Phrase::as_is(NOBODY)))))
    }
}

impl Banners for Nobody {
    fn post(&self, _: &Notice, _: Option<Click>) -> bool {
        false
    }

    fn withdraw(&self, _: &str, _: &[String]) {}
}
