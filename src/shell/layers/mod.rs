//! The layers one OS window stacks: each a view of its own over the
//! shell's entities, cached where it can be.

mod artifact_pane;
mod carried;
mod chrome;
#[cfg(test)]
mod chrome_tests;
mod dot;
mod empty_pane;
mod fields;
mod halo_log_pane;
mod help_pane;
mod hung;
mod launcher;
mod memory_pane;
mod overlays;
mod panes;
mod root;
#[cfg(test)]
mod root_tests;
#[cfg(test)]
mod still_tests;
mod teardown;
#[cfg(test)]
pub(super) mod tests;
mod toast;

pub(super) use artifact_pane::ArtifactPane;
pub(super) use carried::CarriedLayer;
pub(super) use chrome::{
    BAR, Chrome, Inset, NETWORK_RAIL, SIDEBAR, chrome_inset, sidebar_width_of, tab_label,
    view_inset,
};
pub(super) use dot::StatusDot;
#[cfg(test)]
pub(super) use empty_pane::CONTEXT;
pub(super) use empty_pane::EmptyPane;
pub(super) use halo_log_pane::HaloLogPane;
pub(super) use help_pane::HelpPane;
pub(super) use launcher::{LAUNCHER_SIZE, LauncherLayer};
pub(super) use memory_pane::MemoryPane;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use overlays::Kept;
pub(super) use overlays::{OverlayLayer, dialog_size};
#[cfg(test)]
pub(super) use panes::STRIP;
pub(super) use panes::{PaneLayer, TITLE, tabs_fitting, view_body};
pub(super) use root::WindowRoot;
pub(super) use toast::{Column, Notices};
