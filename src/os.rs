//! The desktop's OS services: the one impl of the host core's interface
//! file (`ducktape_host::contract`). Directories by the platform's own
//! convention (`backend::app_dirs`), banners through the freedesktop
//! notifications service or macOS's notification centre, invites minted
//! with the key of the node this machine runs (`backend::invite`), and
//! the throwaway key that signs a query while no key is seated. The
//! updater's own notice ([`post_host`], [`withdraw_host`]) is the
//! desktop's too.

use crate::backend::device_key::{NO_NETWORK, Prompt};
use ducktape_host::contract::{
    Banners, Dirs, Inbound, KeyKind, KeyRefusal, KeyStorage, LOCAL_NETWORK_ON_A_MAC, Lending,
    Limits, MintInvite, Minted, NetworkKeys, OsFacts, OsServices, Passkeys, PersonKeys, Preload,
    Secrets, Signal, SoftKeyboard,
};
use ducktape_host::locale::{Phrase, Spoken, Tongue};
use ducktape_host::runtime::notify::{Click, Notice, OpensIn, Settings};
use gpui_kit::Window;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, OnceLock};

// Each platform module exposes `post(&Notice, click: Option<Click>) -> raised`,
// `withdraw(chain, tags)` and `withdraw_host()`. All block on OS calls; a view's run
// only through `notify::in_order` under the view's program, on the blocking
// pool, and the host's on a thread of their own, in the order they were asked:
// macOS holds the first until the person allows notices. A click on a banner
// goes to the host as `Signal::BannerClick(click, activation)` through `Inbound`.
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(not(target_os = "macos"))]
mod freedesktop;
#[cfg(not(target_os = "macos"))]
use freedesktop as platform;
mod memory;
#[cfg(target_os = "macos")]
mod trackpad;

/// What this device's key is labelled on the account it joins.
pub(crate) const DEVICE_LABEL: &str = "Desktop";

static INBOUND: OnceLock<Inbound> = OnceLock::new();
static SPOKEN: Spoken = Spoken::new();

/// The language the shell speaks, for what is said off its window thread.
pub(crate) fn tongue() -> Tongue {
    SPOKEN.now()
}

/// Where the OS's events go once the host started (`host::start`'s
/// `Inbound`): the desktop feeds banner clicks.
pub(crate) fn install_inbound(inbound: Inbound) {
    let _ = INBOUND.set(inbound);
    #[cfg(target_os = "macos")]
    macos::start();
}

/// A banner clicked, from the OS's own thread: into the host through the
/// one inbound channel.
fn clicked(click: Click, activation: Option<String>) {
    match INBOUND.get() {
        Some(inbound) => inbound.send(Signal::BannerClick(click, activation)),
        None => {
            tracing::error!(target: "ducktape::app", reason = "no_host", "a banner was clicked before the host started")
        }
    }
}

/// The actions a banner's press comes back as: the banner itself, and a
/// call's two buttons. The button for another place comes back as that
/// place's own word ([`OpensIn::word`]).
const DEFAULT: &str = "default";
const ANSWER: &str = "answer";
const DECLINE: &str = "decline";

/// What the banner that opens `click` opens by `action`; none for one that
/// opens nothing.
pub(crate) fn pressed(click: Click, action: &str) -> Option<Click> {
    match (action, OpensIn::of(action)) {
        (DEFAULT | ANSWER, _) => Some(click),
        (_, Some(place)) => Some(click.opened_in(place)),
        (_, None) => None,
    }
}

pub(crate) struct DesktopOs {
    dirs: Dirs,
    reader: Arc<dyn noded_client::Signer>,
}

impl DesktopOs {
    /// This user's directories, by the platform's rule; a home that cannot
    /// be resolved is the error that names the variable to set.
    pub(crate) fn new() -> Result<Self, String> {
        let cache = crate::backend::cache_dir()?;
        // the AX door file: `$XDG_RUNTIME_DIR/ducktape`, else the cache
        // (never the state directory, `~/Library/Logs` on macOS, where
        // support bundles collect)
        let runtime = match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
            Some(dir) => PathBuf::from(dir).join("ducktape"),
            None => cache.join("runtime"),
        };
        // the door file's token is written there plainly: the directory is
        // this user's alone
        private_dir(&runtime).map_err(|error| format!("{}: {error}", runtime.display()))?;
        Ok(Self {
            dirs: Dirs {
                config: crate::backend::config_dir()?,
                data: crate::backend::data_dir()?,
                runtime,
                // no view ships with the app: every one comes off the
                // connected node. A view developer's DUCKTAPE_VIEWS_DIR
                // supplies files in their place, and app.log says so for
                // each one it supplies
                views_override: std::env::var_os("DUCKTAPE_VIEWS_DIR").map(Into::into),
                // the keyring directories, one per chain in `remotes/` under the
                // ducktape home: the one source `backend::key_dir` reads too
                remotes: ducktape_home::remotes(&ducktape_home::root()?),
                cache,
            },
            reader: Arc::new(reader_key()),
        })
    }
}

/// A directory only this user may enter, made if missing.
pub(crate) fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// The updater's own notice: up if the device's banners are on, a click
/// opening Settings › Updates. One stands for the install, whichever of its
/// processes raised it: a newer one takes its place, and [`withdraw_host`]
/// takes it down.
pub(crate) fn post_host(notice: Notice) {
    in_turn(move || {
        let raised = Settings::load().banners && platform::post(&notice, Some(Click::Updates));
        tracing::debug!(target: "ducktape::update", event = "app_update_notice", raised);
    });
}

/// The updater's notice down, whichever process raised it.
pub(crate) fn withdraw_host() {
    in_turn(platform::withdraw_host);
}

type HostBanner = Box<dyn FnOnce() + Send>;

fn in_turn(banner: impl FnOnce() + Send + 'static) {
    static ASKED: OnceLock<std::sync::mpsc::Sender<HostBanner>> = OnceLock::new();
    let asked = ASKED.get_or_init(|| {
        let (asked, banners) = std::sync::mpsc::channel::<HostBanner>();
        std::thread::spawn(move || banners.into_iter().for_each(|banner| banner()));
        asked
    });
    let _ = asked.send(Box::new(banner));
}

/// A key of this process's own, never kept: what signs a query while no
/// key is seated.
fn reader_key() -> commonware_cryptography::ed25519::PrivateKey {
    use commonware_codec::{Copying, DecodeExt as _};
    use rand::RngCore as _;
    let mut seed = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut seed);
    commonware_cryptography::ed25519::PrivateKey::decode(Copying(seed.as_slice()))
        .expect("32 random bytes decode")
}

#[cfg(feature = "av")]
struct Movies;

#[cfg(feature = "av")]
impl ducktape_host::contract::Videos for Movies {
    fn open(
        &self,
        name: &str,
        bytes: std::sync::Arc<dyn ducktape_av::MovieBytes>,
        paused: bool,
        fit: gpui_kit::ObjectFit,
        cx: &mut gpui_kit::App,
    ) -> gpui_kit::Entity<ducktape_av::Movie> {
        use gpui_kit::AppContext as _;
        cx.new(|cx| ducktape_av::Movie::new(bytes, name, paused, fit, cx))
    }
}

fn opened_in_turn<T: Send + 'static>(
    keyring: &str,
    open: impl FnOnce(&str, &Prompt) -> Result<T, Phrase> + Send + 'static,
) -> rt::Fut<'static, Result<T, KeyRefusal>> {
    let keyring = keyring.to_owned();
    Box::pin(async move {
        let _one_question_at_a_time = crate::backend::device_key::turn().await;
        let standing = Prompt::standing();
        match rt::task::blocking(move || open(&keyring, &standing)).await {
            Ok(Ok(opened)) => Ok(opened),
            Ok(Err(sentence)) => Err(KeyRefusal::Denied(sentence)),
            Err(_) => Err(KeyRefusal::Broken(phrase!(opening_this_devices_key_did))),
        }
    })
}

impl OsServices for DesktopOs {
    fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    fn disk(&self) -> &dyn noded_client::fs::Disk {
        &noded_client::fs::Native
    }

    fn network_keys(&self, keyring: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>> {
        opened_in_turn(keyring, crate::backend::device_key::open_all)
    }

    fn network_keys_unasked(
        &self,
        keyring: &str,
    ) -> rt::Fut<'static, Result<Option<NetworkKeys>, KeyRefusal>> {
        opened_in_turn(keyring, crate::backend::device_key::open_unasked)
    }

    /// A Mac asks for Touch ID, and another desktop to unlock its keyring.
    fn keys_may_ask(&self) -> bool {
        !crate::backend::device_key::file_only()
    }

    fn make_device_key(
        &self,
        keyring: &str,
    ) -> rt::Fut<'static, Result<Arc<dyn noded_client::Signer>, KeyRefusal>> {
        opened_in_turn(keyring, crate::backend::device_key::make)
    }

    fn would_keep_a_key(&self) -> rt::Fut<'static, Result<(), KeyRefusal>> {
        opened_in_turn(NO_NETWORK, crate::backend::device_key::would_keep)
    }

    fn keys_locked(&self) {
        Prompt::end_standing();
    }

    /// Asked without Touch ID (`backend::device_key::level`).
    fn key_storage(&self, keyring: &str, kind: KeyKind) -> Result<KeyStorage, KeyRefusal> {
        Ok(KeyStorage {
            sealed: false,
            level: crate::backend::device_key::level(keyring, kind).map_err(KeyRefusal::Denied)?,
        })
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        Some(&crate::backend::secrets::DesktopSecrets)
    }

    /// Beside what a Mac's widgets read, for they word notices with the app closed. Nothing else on a desktop does.
    fn lending(&self) -> Option<&dyn Lending> {
        static LENT: LazyLock<push::LentIn> = LazyLock::new(|| {
            #[cfg(unix)]
            if let Some(kept) = crate::widgets::kept() {
                return push::LentIn(kept);
            }
            push::LentIn::while_it_runs()
        });
        Some(&*LENT)
    }

    fn person_keys(&self) -> Option<&dyn PersonKeys> {
        #[cfg(unix)]
        return crate::shelf::person_keys().map(|keys| keys as &dyn PersonKeys);
        #[cfg(not(unix))]
        return None;
    }

    fn passkeys(&self) -> Option<&dyn Passkeys> {
        Some(&crate::backend::auth_page::AuthPage)
    }

    #[cfg(feature = "av")]
    fn videos(&self) -> Option<&dyn ducktape_host::contract::Videos> {
        ducktape_av::PLAYS_VIDEO.then_some(&Movies as &dyn ducktape_host::contract::Videos)
    }

    #[cfg(unix)]
    fn local_node(&self) -> Option<&dyn ducktape_host::contract::LocalNode> {
        crate::backend::local_node::on_this_computer()
    }

    #[cfg(unix)]
    fn computer(&self) -> Option<&dyn ducktape_host::teardown::Computer> {
        let teardown = &crate::backend::teardown::THIS_COMPUTER;
        crate::backend::local_node::on_this_computer()
            .map(|_| teardown as &dyn ducktape_host::teardown::Computer)
    }

    fn menu_bar(&self) -> bool {
        cfg!(any(target_os = "macos", target_os = "linux"))
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn halos(&self) -> Option<&dyn ducktape_host::contract::Halos> {
        crate::backend::halos::here()
    }

    #[cfg(unix)]
    fn login_item(&self) -> Option<&dyn ducktape_host::contract::LoginItem> {
        Some(&crate::backend::login_item::AT_LOGIN_ITEM)
    }

    fn reader(&self) -> Arc<dyn noded_client::Signer> {
        self.reader.clone()
    }

    fn banners(&self) -> &dyn Banners {
        &DesktopBanners
    }

    fn soft_keyboard(&self, _: &Window, _: SoftKeyboard) {}

    fn speaks(&self, tongue: Tongue) {
        SPOKEN.tell(tongue);
        #[cfg(target_os = "macos")]
        macos::speaks();
    }

    fn tongue(&self) -> Tongue {
        tongue()
    }

    fn facts(&self) -> OsFacts {
        OsFacts {
            mac_modifiers: cfg!(target_os = "macos"),
            touch_first: false,
            os_edits_touched_text: false,
            tells_the_keyboard_ahead: false,
            device_label: DEVICE_LABEL,
            device_noun: crate::sentences::computer,
            local_network_page: cfg!(target_os = "macos").then_some(LOCAL_NETWORK_ON_A_MAC),
            floats: true,
            draws_the_title_bar: cfg!(target_os = "macos"),
            motion: ducktape_host::motion::POINTER,
            os_asks_notices: cfg!(target_os = "macos"),
            notices_show_in_front: true,
            feeds_wait_for_screen: false,
        }
    }

    fn limits(&self) -> Limits {
        Limits {
            loaders: std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
            preload: Preload::Compile,
            // wasmtime runs in this process: an instance dies with the app
            revives: false,
            snapshot_to_disk: true,
        }
    }

    /// By the validator node of this network the machine runs; none such refuses inside `mint`.
    fn mint_invite(&self, ask: MintInvite) -> Option<Minted> {
        let client = ask.client.clone();
        Some(Box::pin(async move {
            let invite = crate::backend::invite::mint(&client, ask.ttl_days).await?;
            Ok(view_wire::methods::Invite {
                invite,
                notes: Vec::new(),
            })
        }))
    }

    #[cfg(target_os = "macos")]
    fn feels(&self, haptic: view_wire::methods::Haptic) -> bool {
        trackpad::feels(haptic)
    }

    #[cfg(target_os = "macos")]
    fn haptic(&self, haptic: view_wire::methods::Haptic) {
        trackpad::play(haptic);
    }

    fn memory(&self, regions: bool) -> Option<ducktape_host::memory::OsMemory> {
        memory::read(regions)
    }

    /// No desktop OS bounds the process, so the device's physical memory.
    fn memory_limit(&self) -> Option<u64> {
        memory::physical()
    }
}

/// The desktop's banners: the platform module's.
struct DesktopBanners;

impl Banners for DesktopBanners {
    fn post(&self, notice: &Notice, click: Option<Click>) -> bool {
        platform::post(notice, click)
    }

    fn withdraw(&self, chain: &str, tags: &[String]) {
        platform::withdraw(chain, tags)
    }
}
