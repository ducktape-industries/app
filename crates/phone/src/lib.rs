//! The phone shell: the blind host core in one full-screen window.
//!
//! - [`os`]: what the phone gives the host (`contract::OsServices`): the
//!   app container's directories, this device's key, the safe area and the
//!   software keyboard, the facts and limits of a phone. ONE file names the
//!   OS, with an arm for iOS (`os/ios`), which is also where its launcher
//!   enters (the C ABI `main`).
//! - [`key`]: this device's key in the OS key store, the Expo build's own
//!   store (`phone/ios/DeviceKeyStore.swift`)
//!   under the Expo build's aliases, so a phone that ran the Expo app keeps
//!   its key and its account.
//! - [`assets`]: gpui-kit's catalog with its Lucide icons at the Expo
//!   build's stroke.
//! - [`shell`]: the window: the stack (Home, Open, Notifications and
//!   Account under a tab bar; a program on top, its view seated full screen
//!   with the shell's controls in its title row), the sheets over it (its menu, the
//!   consent sheet), Back, the links the OS hands over, memory pressure.
//! - [`device`]: this phone as the registrar of `ducktape-push` needs it:
//!   where a provider reaches it, whether its notices show, and the store a
//!   push is opened with. [`ringing`]: a push as the launchers hear it, and a
//!   ring it brought until it is over, answered or left.
//!
//! Nothing here names a user program; the host decides what runs.

#[macro_use(phrase, say)]
extern crate ducktape_locale as _;

pub mod assets;
#[cfg(not(target_arch = "wasm32"))]
mod device;
pub mod key;
mod links;
pub mod os;
#[cfg(any(target_os = "ios", test))]
mod ringing;
pub mod shell;

pub use ducktape_artifact_fence::{
    CONTENT_SECURITY_POLICY as artifact_content_security_policy,
    framed_policy as artifact_framed_policy, webkit_content_rules as artifact_content_rules,
};

ducktape_locale::sentences!();
