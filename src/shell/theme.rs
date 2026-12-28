//! The product theme is the host core's (`ducktape_host::theme`); what is
//! the desktop's alone is the room macOS's traffic lights take where the app
//! draws under them.

pub(crate) use ducktape_host::theme::{FAMILY_MONO, FAMILY_UI, configure_native_theme};

pub(super) fn traffic_lights(window: &gpui_kit::Window) -> Option<f32> {
    let drawn_under_them = ducktape_host::contract::os().facts().draws_the_title_bar;
    (drawn_under_them && !window.is_fullscreen()).then_some(78. / window.zoom())
}
