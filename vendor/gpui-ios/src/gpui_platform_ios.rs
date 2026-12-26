#![cfg(target_os = "ios")]
//! Native iOS platform support for GPUI.
//!
//! This crate connects GPUI to UIKit, CoreText, and Metal through the shared
//! Apple renderer. It owns iOS application lifecycle, windowing, native
//! text input, safe-area and keyboard insets, and raw touch delivery.

pub mod ios;

pub use ios::{IosPlatform, current_platform};

/// The foreground color used by the iOS status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusBarContentStyle {
    /// Light status-bar content for dark backgrounds.
    Light,
    /// Dark status-bar content for light backgrounds.
    #[default]
    Dark,
}

/// The software keyboard a text field opens with ([`ios::set_keyboard`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Keyboard {
    /// The keys it shows.
    pub kind: KeyboardKind,
    /// What is typed is a secret: no suggestions, no third-party keyboard.
    pub secure: bool,
    /// The field's app hears `paste:` itself and takes a copied picture there, so the edit menu
    /// offers Paste for one as it does for text.
    pub takes_pictures: bool,
}

/// Where the focused text field sits and where its text is drawn, in window coordinates
/// ([`ios::set_text_frame`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextFrame {
    /// The field's box: the text view takes touches over it.
    pub field: gpui::Bounds<gpui::Pixels>,
    /// The box its text is drawn in, which moves with the field's own scroll.
    pub text: gpui::Bounds<gpui::Pixels>,
}

/// The keys a software keyboard shows (UIKit's `UIKeyboardType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyboardKind {
    /// Letters.
    #[default]
    Text,
    /// Digits.
    Numeric,
    /// Digits and a decimal point.
    Decimal,
    /// A phone number.
    Tel,
    /// An email address.
    Email,
    /// A web address.
    Url,
    /// A search.
    Search,
}

/// A standard edit action UIKit asked of the focused text field ([`ios::on_edit`]), which the app
/// applies as the field's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditItem {
    /// `cut:`.
    Cut,
    /// `copy:`.
    Copy,
    /// `paste:`.
    Paste,
}
