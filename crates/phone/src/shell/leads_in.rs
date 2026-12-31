//! How Add a device gets the address to the new device: scan it, copy it, or share it.
use super::Root;
use super::join::{self, Kind};
use super::look::{self, Palette};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::qr::Qr;
use gpui_kit::{Context, Div, ParentElement as _, Styled as _, div, px};

/// `link` as a code that another device's camera reads, in the middle of the sheet.
pub(super) fn scanned(id: &'static str, link: &str, side: f32, palette: Palette) -> Div {
    let plate = div()
        .flex_none()
        .border_1()
        .border_color(palette.border())
        .child(Qr::new(id, link.to_owned(), px(side)));
    div().flex().justify_center().child(plate)
}

/// Copies `link`, and hands it to the system for the person to send where they choose, on a system that has such a sheet.
pub(super) fn handed_on(
    [copy, share]: [&'static str; 2],
    link: &str,
    palette: Palette,
    cx: &Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let button = |id: &'static str, label: Words, icon: &'static str| {
        join::button(id, label, Kind::Secondary, Some(icon), false, palette).flex_1()
    };
    let copied = link.to_owned();
    let copy = button(copy, say!(t, copy), "icons/copy.svg")
        .on_press(cx.listener(move |root, _, _, cx| root.copy(&copied, cx)));
    let share = crate::os::share_sheet().map(|shares| {
        let sent = link.to_owned();
        button(share, say!(t, share_dots), "icons/share-2.svg")
            .on_press(move |_, _, _| shares(&sent))
    });
    let both = div().flex().gap(px(look::gap::SM));
    let both = match palette.stacked() {
        true => both.flex_col(),
        false => both,
    };
    both.child(copy).children(share)
}
