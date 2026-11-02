//! The layers one OS window stacks: each a view of its own over the
//! shell's entities, cached where it can be.

mod artifact_pane;
mod chrome;
#[cfg(test)]
mod chrome_tests;
mod dot;
mod empty_pane;
mod fields;
mod guide_pane;
mod help_pane;
mod launcher;
mod memory_pane;
mod overlays;
mod panes;
mod root;
#[cfg(test)]
mod root_tests;
#[cfg(test)]
pub(super) mod tests;
mod toast;

pub(super) use artifact_pane::ArtifactPane;
#[cfg(test)]
pub(super) use chrome::SIDEBAR;
pub(super) use chrome::{BAR, Chrome, Inset, chrome_inset, sidebar_width, tab_label};
pub(super) use dot::StatusDot;
pub(super) use empty_pane::{CHAT_READY, CONTEXT, EmptyPane};
pub(super) use guide_pane::GuidePane;
pub(super) use help_pane::HelpPane;
pub(super) use launcher::{LAUNCHER_SIZE, LauncherLayer};
pub(super) use memory_pane::MemoryPane;
#[cfg(any(test, feature = "ax-door"))]
pub(crate) use overlays::Kept;
pub(super) use overlays::{OverlayLayer, dialog_size};
#[cfg(test)]
pub(super) use panes::{BORDER, FILL_STRIP};
pub(super) use panes::{PaneLayer, PaneView, TITLE, view_body};
pub(super) use root::WindowRoot;
pub(super) use toast::ToastView;
