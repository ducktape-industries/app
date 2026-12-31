//! "Add a device…": what the new device opens to come here, as a QR code and to copy, beside the field for the code it
//! then shows, so that nobody goes to another screen for either; then approving it, and its coming onto the account. A
//! row each leads on to who doesn't come in this way: a computer without the app, and somebody else.

use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::super::way_in::way_in;
use super::{OverlayLayer, dialog_fit, scrim};
use crate::a11y::Control as _;
use crate::runtime::menus::Page;
use crate::shell::entities::{Account, DialogShown, Overlay};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::qr::Qr;
use ducktape_host::session::{Adding, Approving};
use gpui_kit::*;
use noded_client::join::said;

/// As wide as its two steps side by side, and as one of them alone.
const WIDE: f32 = 660.;
const NARROW: f32 = 440.;
const TALL: f32 = 520.;
const MIDDLING: f32 = 440.;
const LOW: f32 = 300.;
const CODE: f32 = 200.;

pub(super) const SIZE: (f32, f32) = (WIDE, TALL);

/// What one step of it shows, and how much room that takes.
struct Step {
    title: Words,
    body: AnyElement,
    wide: f32,
    tall: f32,
}

impl OverlayLayer {
    pub(super) fn approve(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx).asking();
        let Some(DialogShown::Approve(adding)) = self.states(cx).map(|states| states.shown) else {
            return div().into_any_element();
        };
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let step = match &adding.account.approve {
            Approving::Code(_) => self.brings_and_types(&adding, &ink, t, window, cx),
            Approving::Found(fingerprint, _) => self.compares(&adding, fingerprint, &ink, t),
            Approving::Sent(fingerprint) => self.waits(fingerprint, &ink, t),
            Approving::Added => self.is_in(&adding.network, &ink, t),
        };
        let inset = self.inset(window, cx);
        // every later step has a button that leaves it
        let shuts = matches!(adding.account.approve, Approving::Code(_)) && !inset.alone;
        let (top, tall) = dialog_fit(self.room(window).1, inset, step.tall, 84.);
        scrim(
            "approve",
            Role::Dialog,
            say!(t, add_device),
            Overlay::Approve,
            &self.overlays,
            &self.modal,
            inset,
            &ink,
            |card| {
                let card = match inset.alone {
                    true => card.size_full(),
                    false => (card.mt(px(top)).max_h(px(tall)))
                        .w(px(step.wide))
                        .max_w_full()
                        .self_start(),
                };
                let body = crate::a11y::scrolls(
                    div()
                        .id("approve/body")
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll(),
                    Role::Group,
                    say!(t, add_device),
                    ink.ink,
                );
                let title = sans(500, TITLE)
                    .min_w_0()
                    .child(ink::words("approve-title", step.title));
                let head = div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(title)
                    .children(shuts.then(|| self.approve_shuts(&ink, t)));
                let body = body
                    .gap(px(20.))
                    .p(px(24.))
                    .child(head)
                    .child(div().flex_shrink_0().child(step.body));
                card.child(body).into_any_element()
            },
        )
    }

    /// What brings the new device here beside the field for the code it shows; the field alone where nothing does.
    fn brings_and_types(
        &self,
        adding: &Adding,
        ink: &Ink,
        t: Tongue,
        window: &mut Window,
        cx: &App,
    ) -> Step {
        let Some(brings) = &adding.brings else {
            let how = ink::note("approve-instruction", adding.by_an_invite(t), ink.muted);
            let body = stacked()
                .child(how)
                .child(self.types_the_code(adding, ink, t, window, cx))
                .children(self.other_ways_in(adding, ink, t));
            return Step {
                title: say!(t, add_device),
                body: body.into_any_element(),
                wide: NARROW,
                tall: MIDDLING,
            };
        };
        let step = |id: &'static str, said: Words| sans(500, BODY).child(ink::words(id, said));
        let opens = stacked()
            .gap(px(14.))
            .child(step("approve/opens", say!(t, open_this_on_new_device)))
            .child(ink::plate(
                Qr::new("approve/link", brings.opens.clone(), px(CODE)),
                ink,
            ))
            .child(div().flex().child(copy_button(
                "approve/copy-link",
                say!(t, copy_link),
                brings.opens.clone(),
                ink,
            )))
            .child(ink::note(
                "approve-instruction",
                (brings.by_address(t)).unwrap_or_else(|| say!(t, point_camera_or_paste_link)),
                ink.muted,
            ));
        let device = ducktape_host::contract::os().facts().device_noun.said(t);
        let alone = adding.is_the_one_device.then(|| {
            div()
                .mt(px(8.))
                .flex()
                .items_start()
                .gap(px(10.))
                .child(ink::icon("icons/smartphone.svg", ink.muted))
                .child(ink::note(
                    "approve/only-here",
                    say!(t, only_this_computer_lets_devices_in, device),
                    ink.muted,
                ))
        });
        let types = stacked()
            .gap(px(14.))
            .child(step("approve/types", say!(t, then_type_code_it_shows)))
            .child(self.types_the_code(adding, ink, t, window, cx))
            .children(alone);
        let is_wide = self.room(window).0 - self.inset(window, cx).left >= WIDE;
        let steps = match is_wide {
            true => div()
                .flex()
                .child(opens.flex_1().min_w_0().pr(px(24.)))
                .child(
                    types
                        .flex_1()
                        .min_w_0()
                        .pl(px(24.))
                        .border_l_1()
                        .border_color(ink.line),
                ),
            false => stacked().gap(px(24.)).child(opens).child(types),
        };
        let body = stacked()
            .gap(px(20.))
            .child(steps)
            .children(self.other_ways_in(adding, ink, t));
        Step {
            title: say!(t, add_device),
            body: body.into_any_element(),
            wide: WIDE,
            tall: TALL,
        }
    }

    fn types_the_code(
        &self,
        adding: &Adding,
        ink: &Ink,
        t: Tongue,
        window: &mut Window,
        cx: &App,
    ) -> Div {
        let failed = why(adding, t);
        let error = (failed.clone()).map(|error| alert("approve-error", error, ink));
        let field = TextField {
            label: say!(t, code),
            hint: None,
            private: false,
            error: failed,
            step: BODY,
        };
        let code = self.approve_code.input("approve-code", field, cx);
        let focused = self.approve_code.focused(window, cx);
        let (typed, account) = (self.approve_code.state.clone(), self.account.clone());
        let next = button(
            "approve-find",
            say!(t, next),
            Kind::Primary,
            move |cx| {
                let code = typed.read(cx).value().to_string();
                account.update(cx, |account, cx| account.approve_find(code, cx))
            },
            Press::busy(adding.account.busy),
            ink,
        );
        stacked()
            .gap(px(12.))
            .child(
                field_box(code, focused, false, 44., ink)
                    .font_family(super::super::super::theme::FAMILY_MONO),
            )
            .children(error)
            .child(acts().child(next))
    }

    /// Who comes in another way, each with where that is done.
    fn other_ways_in(&self, adding: &Adding, ink: &Ink, t: Tongue) -> Option<Div> {
        let computer = adding.adds_a_computer.map(|page| {
            way_in(
                "approve/add-computer",
                say!(t, computer_without_the_app),
                Some(say!(t, one_line_adds_a_server)),
                say!(t, get_the_line_dots),
                self.leaves_for(page),
                ink,
            )
        });
        let others = adding.invites.map(|page| {
            way_in(
                "approve/invite",
                say!(t, someone_else),
                Some(say!(t, they_come_in_with_their_own)),
                say!(t, invite_someone_dots),
                self.leaves_for(page),
                ink,
            )
        });
        let ways: Vec<_> = computer.into_iter().chain(others).collect();
        let ruled = || stacked().gap(px(10.)).border_t_1().border_color(ink.line);
        (!ways.is_empty()).then(|| ruled().pt(px(16.)).children(ways))
    }

    fn leaves_for(&self, page: Page) -> impl Fn(&mut App) + 'static {
        let (windows, net) = (self.app.windows.clone(), self.net.clone());
        let key = self.key;
        let closes = self.closes_approve();
        move |cx: &mut App| {
            closes(cx);
            windows.update(cx, |windows, cx| {
                if !windows.open_menu_card(key, &net, page.program, Some(page.route), cx) {
                    windows.open_place(page.program, Some(page.route), &net, cx)
                }
            })
        }
    }

    fn compares(&self, adding: &Adding, fingerprint: &str, ink: &Ink, t: Tongue) -> Step {
        let account = self.account.clone();
        let approve = button(
            "approve-confirm",
            say!(t, approve),
            Kind::Primary,
            move |cx| account.update(cx, Account::approve_confirm),
            Press::busy(adding.account.busy),
            ink,
        );
        let error = why(adding, t).map(|error| alert("approve-error", error, ink));
        let body = stacked()
            .child(ink::note(
                "approve-instruction",
                say!(t, approve_only_if_new_device),
                ink.muted,
            ))
            .child(print(fingerprint))
            .children(error)
            .child(
                acts()
                    .child(self.leaves(say!(t, cancel), Kind::Secondary, ink))
                    .child(approve),
            );
        Step::low(say!(t, add_device), body)
    }

    fn waits(&self, fingerprint: &str, ink: &Ink, t: Tongue) -> Step {
        let account = self.account.clone();
        let again = button(
            "approve-again",
            say!(t, type_code_again),
            Kind::Secondary,
            move |cx| account.update(cx, Account::approve_again),
            false,
            ink,
        );
        let waiting = ink::words("approve-waiting", say!(t, waiting_for_new_device));
        let waiting = div()
            .flex()
            .items_center()
            .justify_between()
            .py(px(12.))
            .border_t_1()
            .border_b_1()
            .border_color(ink.line)
            .child(sans(500, BODY).child(waiting))
            .child(ink::spinner("approve-waiting-spinner", ink.ink));
        let body = stacked()
            .child(ink::note(
                "approve-instruction",
                say!(t, approved_new_device_joins_by),
                ink.muted,
            ))
            .child(print(fingerprint))
            .child(waiting)
            .child(
                acts()
                    .child(self.leaves(say!(t, close), Kind::Secondary, ink))
                    .child(again),
            );
        Step::low(say!(t, add_device), body)
    }

    fn is_in(&self, network: &str, ink: &Ink, t: Tongue) -> Step {
        let [title, opens] = Approving::added(network, t);
        let body = stacked()
            .child(ink::note("approve-instruction", opens, ink.muted))
            .child(acts().child(self.leaves(say!(t, done), Kind::Primary, ink)));
        Step::low(title, body)
    }

    fn leaves(&self, says: Words, kind: Kind, ink: &Ink) -> AnyElement {
        button(
            "approve-cancel",
            says,
            kind,
            self.closes_approve(),
            false,
            ink,
        )
    }

    fn closes_approve(&self) -> impl Fn(&mut App) + 'static {
        let overlays = self.overlays.clone();
        move |cx: &mut App| overlays.update(cx, |overlays, cx| overlays.close(Overlay::Approve, cx))
    }

    fn approve_shuts(&self, ink: &Ink, t: Tongue) -> impl IntoElement {
        let (close, surface) = (self.closes_approve(), ink.surface);
        crate::a11y::keyboard(
            div()
                .id("approve-close")
                .control(Role::Button, say!(t, close))
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(ink.muted)
                .hover(move |style| style.bg(surface))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    close(cx)
                })
                .child(gpui_kit::component::Icon::new(gpui_kit::assets::IconName::X).size(px(16.))),
            ink.ink,
        )
    }
}

impl Step {
    fn low(title: Words, body: Div) -> Self {
        Self {
            title,
            body: body.into_any_element(),
            wide: NARROW,
            tall: LOW,
        }
    }
}

fn why(adding: &Adding, t: Tongue) -> Option<Words> {
    let why = adding.account.approve.why();
    why.map(|why| said(why).said(t))
}

fn stacked() -> Div {
    div().flex().flex_col().gap(px(18.))
}

fn acts() -> Div {
    div().flex().flex_wrap().justify_end().gap(px(8.))
}

fn print(fingerprint: &str) -> impl IntoElement {
    crate::a11y::whole(
        mono(400, LARGE)
            .id("approve-fingerprint")
            .control(Role::Label, Words::as_is(fingerprint.to_owned()))
            .child(fingerprint.to_owned()),
    )
}
