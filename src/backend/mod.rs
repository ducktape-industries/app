//! What crosses the process boundary and only the desktop runs, over the
//! host core's shared half (`ducktape_host::backend`, re-exported whole):
//! this device's per-network key in the OS store ([`device_key`]) and the
//! key directory it falls back to ([`key_dir`]); a passkey's touch
//! ([`auth_page`] through [`loopback`]) onto an account; invites minted with the key of the node
//! this machine runs ([`invite`]); the desktop's own directories
//! ([`app_dirs`]: the platform rule behind `Dirs`); with feature `call`,
//! Cisco's OpenH264 binary fetched onto this machine ([`openh264`]);
//! `ducktape-app send`, one transaction from the terminal ([`send`]); this computer's halo of
//! each network the app is in, run inside the app on macOS and Linux ([`halos`]), and the log they write
//! ([`halo_log`]).

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod app_dirs;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod auth_page;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod convert;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod device_key;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) mod halo_log;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) mod halos;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod invite;
#[cfg(not(target_arch = "wasm32"))]
mod key_dir;
#[cfg(unix)]
pub(crate) mod local_node;
#[cfg(unix)]
pub(crate) mod login_item;
#[cfg(not(target_arch = "wasm32"))]
mod loopback;
#[cfg(all(feature = "call", target_os = "linux"))]
pub(crate) mod openh264;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod secrets;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod send;
#[cfg(unix)]
pub(crate) mod teardown;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use app_dirs::{
    app_log_files, app_log_path, cache_dir, config_dir, config_is_default, data_dir, profile_dirs,
    profile_names,
};
pub(crate) use ducktape_host::backend::*;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use key_dir::{key_exists, keystore_root, open_password_locked};

/// The home folder ducktape keeps its files under was not found.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn no_home(error: String) -> ducktape_host::locale::Phrase {
    ducktape_host::locale::phrase(
        format!("Ducktape's folder on this computer could not be found: {error}"),
        format!("이 컴퓨터에서 Ducktape 폴더를 찾지 못했습니다: {error}"),
    )
}
