//! The native shell: every OS window the app opens, and everything drawn
//! in one that is not a program's view. Nothing a network decides is here.
//!
//! The shell's state is its entities (`entities`): app-wide ones
//! (`Session`, `Account`, `Rail`, `Windows`, …) and one set per window,
//! each written by its own methods. Each OS window's root is a
//! `layers::WindowRoot`, a thin gpui view laying the window's layers out
//! as siblings: the launcher (connect, key, account, recovery screens;
//! `layers::LauncherLayer`) until sign-in, then the desk: the menu bar
//! (`layers::Chrome`), the panes floating under it (`layers::PaneLayer`),
//! the open dialog (⌘K, Settings, "Add a device…": `layers::OverlayLayer`),
//! the node's breath (`layers::StatusDot`) and what the window says
//! (`layers::Notices`). `launch::run` makes the entities and opens the
//! console; from there on, input calls an entity method, the method
//! compares and notifies, and only the layers observing what moved draw.

use crate::ui::layout::{self, PaneMessage};

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
mod fixtures;
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
pub(crate) use fixtures::render_tree_fixture;
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
mod live;
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
pub(crate) use live::Live;
pub(crate) mod address;
pub(crate) mod entities;
mod figure;
mod halo_log;
mod help;
pub(crate) mod launcher_shortcut;
pub(crate) use help::chords;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn kept_restore(
    window: &gpui_kit::Window,
    cx: &gpui_kit::App,
) -> Option<crate::ax::Restore> {
    layers::Kept::of(window, cx)
        .map(|kept| Box::new(move |cx: &mut gpui_kit::App| kept.restore(cx)) as crate::ax::Restore)
}
pub(crate) mod boot;
#[cfg(not(target_arch = "wasm32"))]
mod busy;
mod ink;
mod keys;
#[cfg(not(target_arch = "wasm32"))]
mod launch;
mod layers;
mod layouts;
#[cfg_attr(target_arch = "wasm32", path = "shell/sign_in_web.rs")]
mod sign_in;
pub(in crate::shell) use layers::WindowRoot;
#[cfg(test)]
mod first_frame_tests;
mod pane_drag;
mod pane_hold;
#[cfg(test)]
mod pane_hold_tests;
mod panes;
#[cfg(test)]
pub(in crate::shell) mod panes_tests;
mod screens;
#[cfg(test)]
mod screens_tests;
mod status_bar;
mod windows;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Launch {
    pub(crate) args: Vec<String>,
    pub(crate) activation: Option<String>,
    pub(crate) notice: Option<NoticeRow>,
}

/// The argument the OS's login item launches the app with.
pub(crate) const AT_LOGIN: &str = "--at-login";

impl Launch {
    /// The OS opened the app at login: it starts its nodes and shows no window.
    pub(crate) fn at_login(&self) -> bool {
        self.args.iter().any(|arg| arg == AT_LOGIN)
    }
}

/// A row of a chain's notification log, opened as a click on its banner opens it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct NoticeRow {
    pub(crate) chain: String,
    pub(crate) row: u64,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use launch::run;
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
pub(crate) use launch::run_live;
mod spin;
mod spoken;
mod theme;

#[cfg(not(target_arch = "wasm32"))]
use crate::fonts::BUNDLED_FACES;

#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
const EMOJI_FACE: &[u8] = include_bytes!("../assets/fonts/NotoColorEmoji.ttf");
#[cfg(not(target_arch = "wasm32"))]
use theme::configure_native_theme;

pub(crate) use crate::runtime::WindowKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowKind {
    Console,
    View { program: &'static str },
    Dialog(crate::shell::entities::Overlay),
}

pub(crate) fn chord_label(key: &str) -> String {
    let mac = keys::mac_labels();
    let (shift, key) = match key.strip_prefix('⇧') {
        Some(key) => (true, key),
        None => (false, key),
    };
    let held = keys::held_label(keys::kept_by_a_browser(key));
    match (mac, shift) {
        (true, false) => format!("{held}{key}"),
        (true, true) => format!("{held}⇧{key}"),
        (false, false) => format!("{held}{key}"),
        (false, true) => format!("{held}Shift {}", key.replace('↩', "Enter")),
    }
}
