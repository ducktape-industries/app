//! What stands under the network's name, and over the list of networks where the bar has one: what leads any device to
//! this network, as a QR code and to copy, who gets in by it, and the two things that let somebody in.

use super::super::way_in::way_in;
use super::Chrome;
use crate::shell::entities::{Account, Overlay, Popover};
use crate::shell::ink::{self, BODY, Ink, SECONDARY, copyable, mono, sans, words};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::qr::Qr;
use ducktape_host::session::LeadsIn;
use gpui_kit::*;

const WIDE: f32 = 360.;
const CODE: f32 = 148.;

impl Chrome {
    pub(super) fn leads_in_card(
        &self,
        shown: &LeadsIn,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = self.leads_in(Overlay::Menu(Popover::LeadsIn), shown, ink, Tongue::of(cx));
        self.popover(Popover::LeadsIn, WIDE, body, ink, window, cx)
    }

    /// `menu` holds it, and closes as either way in opens.
    pub(super) fn leads_in(&self, menu: Overlay, shown: &LeadsIn, ink: &Ink, t: Tongue) -> Div {
        let title = |said: Words| sans(500, BODY).child(words("leads-in/title", said));
        let about = |said: Words| ink::note("leads-in/about", said, ink.muted);
        let part = || div().flex().flex_col().px(px(20.)).py(px(18.));
        let way_there = match shown.way_there.lead() {
            Some(lead) => {
                let link = copyable(
                    "leads-in/link",
                    Words::as_is(lead.to.clone()),
                    lead.to.clone(),
                    ink,
                );
                let code = Qr::new("leads-in/code", lead.to.clone(), px(CODE));
                part()
                    .gap(px(14.))
                    .child(title(lead.title(t)))
                    .child(ink::plate(code, ink))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(mono(400, SECONDARY).child(link.whole()))
                            .child(about(lead.does(t))),
                    )
            }
            None => {
                let (none_known, instead) = shown.without_a_lead(t);
                part()
                    .gap(px(8.))
                    .child(title(none_known))
                    .children(instead.map(about))
            }
        };
        let own = shown.adds_a_device.then(|| {
            way_in(
                "leads-in/add-device",
                say!(t, your_other_devices),
                None,
                say!(t, add_device_dots),
                self.adds_a_device(),
                ink,
            )
        });
        let others = shown.invites.map(|page| {
            let net = self.net.clone();
            let opens = self.on_windows(move |windows, cx| {
                windows.open_place(page.program, Some(page.route), &net, cx)
            });
            way_in(
                "leads-in/invite",
                say!(t, someone_else),
                None,
                say!(t, invite_someone_dots),
                self.closing(menu, opens),
                ink,
            )
        });
        let ways_in: Vec<_> = own.into_iter().chain(others).collect();
        let ways_in = (!ways_in.is_empty()).then(|| {
            part()
                .py(px(12.))
                .gap(px(8.))
                .border_t_1()
                .border_color(ink.line)
                .children(ways_in)
        });
        div().flex().flex_col().child(way_there).children(ways_in)
    }

    /// "Add a device" opened anew over the desk, in place of the menu that asks for it.
    pub(super) fn adds_a_device(&self) -> impl Fn(&mut App) + 'static {
        let open = self.overlaying(|overlays, cx| overlays.open(Overlay::Approve, cx));
        let forget = self.on_account(Account::approve_open);
        move |cx: &mut App| {
            open(cx);
            forget(cx);
        }
    }
}
