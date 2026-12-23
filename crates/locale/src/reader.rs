//! The reader's languages, most wanted first, and the one of them the app speaks to them.

use crate::Tongue;
use gpui_kit::{App, Global};

/// The language chosen in Settings, else the OS's; the shell's to set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Languages(pub Vec<String>);

impl Global for Languages {}

pub fn languages(cx: &App) -> Vec<String> {
    cx.try_global::<Languages>()
        .map(|languages| languages.0.clone())
        .unwrap_or_default()
}

impl Tongue {
    pub fn of(cx: &App) -> Self {
        Self::among(languages(cx))
    }
}
