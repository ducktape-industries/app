//! What leads others to the network in hand, in a sheet that the row under its name opens: its link or its web address as
//! a code to scan, to copy and to send, who gets in by it, and the two things that let somebody in. "Add a device" shows
//! and hands on what brings a device here in the same way.

use super::join::{self, Kind};
use super::look::{self, Palette, Spoken as _};
use super::sheet::{self, Sheet};
use super::{Root, runtime};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::qr::Qr;
use ducktape_host::runtime::menus::Page;
use ducktape_host::session::LeadsIn;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, IntoElement as _, ParentElement as _, Styled as _,
    div, px,
};

const CODE: f32 = 220.;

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

impl Root {
    pub(super) fn leads_in(&self, cx: &App) -> LeadsIn {
        let shared = &self.shared;
        LeadsIn::of(
            shared.session.read(cx).get(),
            shared.known.read(cx).get(),
            shared.account.read(cx).get(),
            shared.rail.read(cx).placed(),
        )
    }

    pub(super) fn show_leads_in(&mut self, cx: &mut Context<Self>) {
        self.shut_networks(cx);
        self.show(Sheet::LeadsIn, cx);
    }

    pub(super) fn leads_in_sheet(
        &self,
        palette: Palette,
        cx: &Context<Self>,
    ) -> (Words, AnyElement) {
        let t = Tongue::of(cx);
        let shown = self.leads_in(cx);
        let part = div()
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .px(px(look::GUTTER))
            .py(px(look::gap::LG));
        let about = |role, said: Words| {
            palette
                .text(role, FontWeight::NORMAL, palette.muted())
                .says("leads-in/about", said)
        };
        let (title, way_there) = match shown.way_there.lead() {
            Some(lead) => {
                let link = palette
                    .text(look::SECONDARY, FontWeight::MEDIUM, palette.foreground())
                    .font_family(ducktape_host::fonts::FAMILY_MONO)
                    .says("leads-in/link", Words::as_is(lead.to.clone()));
                let words = div()
                    .flex()
                    .flex_col()
                    .gap(px(look::gap::SM))
                    .text_center()
                    .child(link)
                    .child(about(look::SECONDARY, lead.does(t)));
                let ids = ["leads-in/copy", "leads-in/share"];
                let part = part
                    .child(scanned("leads-in/code", &lead.to, CODE, palette))
                    .child(words)
                    .child(handed_on(ids, &lead.to, palette, cx));
                (lead.title(t), part)
            }
            None => {
                let (none_known, instead) = shown.without_a_lead(t);
                let instead = instead.map(|said| about(look::SECONDARY, said));
                (none_known, part.children(instead))
            }
        };
        let row = |id: &'static str, icon, label| sheet::row(id, Some(icon), label, None, palette);
        let own = shown.adds_a_device.then(|| {
            let label = say!(t, add_another_device_of_yours);
            row("leads-in/add-device", "icons/smartphone.svg", label)
                .on_press(cx.listener(|root, _, window, cx| root.show_approve(window, cx)))
        });
        let others = shown.invites.map(|page| {
            row(
                "leads-in/invite",
                "icons/user-plus.svg",
                say!(t, invite_someone),
            )
            .on_press(cx.listener(move |root, _, _, cx| root.open_page(page, cx)))
        });
        let ways_in: Vec<_> = own.into_iter().chain(others).collect();
        let ways_in = (!ways_in.is_empty()).then(|| {
            div()
                .border_t_1()
                .border_color(palette.border())
                .children(ways_in)
        });
        let content = div()
            .flex()
            .flex_col()
            .child(sheet::title(title.clone(), palette))
            .child(way_there)
            .children(ways_in);
        (title, content.into_any_element())
    }

    /// A page of a view, in place of the sheet that names it.
    fn open_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.close_sheet(cx);
        let chain = self.shared.session.read(cx).get().chain.clone();
        if let Some(link) = runtime::link_to(&chain, page.program, Some(page.route)) {
            self.open_link(&link, cx);
        }
    }
}
