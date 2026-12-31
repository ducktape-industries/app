//! The launcher's account screens: name a new account, or add this device
//! to one that exists through a passkey (`passkey_waiting`) or another
//! device (`link_waiting`). See launcher.rs for key vs account.

use super::super::super::entities::{Account, Progress, Session, WayBack};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, closing, row, step_rows};
use crate::a11y::Control as _;
use ducktape_host::letters::Lettered as _;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{ComingIn, Linking, Uninvited};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use noded_client::join::said;

const LINK_WAITING: Phrase = crate::sentences::on_device_already_signed_in;

impl LauncherLayer {
    pub(super) fn account_step(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let account = self.account.read(cx).get();
        if account.passkey_waiting {
            return self.passkey_waiting(window, cx);
        }
        if account.link != Linking::Off {
            return self.link_waiting(window, cx);
        }
        if let Some(uninvited) = self.account.read(cx).uninvited(t) {
            return self.uninvited(uninvited, window, cx);
        }
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let problem = self.told_at_the_account_step(cx);
        let name = self.fields.name.input(
            "create-account-name",
            TextField {
                label: say!(t, account_name),
                hint: None,
                private: false,
                error: problem.clone(),
                step: TITLE,
            },
            cx,
        );
        let focused = self.fields.name.focused(window, cx);
        let passkeys = self.account.read(cx).offers_passkeys();
        let passkey_first = self.account.read(cx).passkey_first();
        let told = self.account.read(cx).told_before_a_new_account(t);
        let below = match problem {
            None => ink::note(
                "account-name-note",
                told.unwrap_or_else(|| say!(t, account_number_is_given_when)),
                ink.muted,
            )
            .into_any_element(),
            Some(problem) => alert("create-account-error", problem, &ink),
        };
        let busy = account.busy;
        let typed = self.fields.name.state.read(cx).value().trim().to_owned();
        let creating = Vec::from_iter(busy.then(|| {
            row(
                say!(t, creating_typed, typed),
                say!(t, signed_by_this_device_network),
                Progress::Running,
            )
        }));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(field(
                "account-name-label",
                say!(t, name),
                sans(400, TITLE)
                    .child(field_box(name, focused, false, 56., &ink).set_in(TITLE.pointer()))
                    .into_any_element(),
                Some(below),
                &ink,
            ))
            .children(step_rows(&creating, &ink, t));
        let (plain, with_passkey) = match passkey_first {
            true => (Kind::Secondary, Kind::Primary),
            false => (Kind::Primary, Kind::Secondary),
        };
        let create = ink::button(
            "create-account",
            match (busy, passkey_first) {
                (true, _) => say!(t, creating),
                (false, true) => say!(t, create_without_passkey),
                (false, false) => say!(t, create_account),
            },
            plain,
            self.with_field(&self.fields.name, Account::create_submit),
            Press::busy(busy),
            &ink,
        );
        let passkey = ink::button(
            "passkey-create",
            say!(t, create_with_passkey),
            with_passkey,
            self.with_field(&self.fields.name, Account::passkey_create),
            busy,
            &ink,
        );
        let now = busy.then(|| say!(t, creating_typed, typed));
        let join = self.already_on_an_account(&ink, cx);
        let may_wait = account.coming_in == ComingIn::Done;
        self.frame(
            LauncherScreen {
                id: "account-step",
                caption: self.node_caption(cx),
                now,
                footer: Footer {
                    links: Vec::from_iter(may_wait.then(|| self.not_now(&ink, cx))),
                    actions: match (passkeys, passkey_first) {
                        (false, _) => vec![create],
                        (true, true) => vec![create, passkey],
                        (true, false) => vec![passkey, create],
                    },
                    ..Footer::default()
                },
                label: say!(t, account),
                headline: say!(t, what_should_people_call_you),
                lead: Some({
                    let network = &self.session.read(cx).get().network;
                    say!(t, your_account_is_name_beside, network)
                }),
                body: vec![form.into_any_element(), join],
            },
            window,
            cx,
        )
    }

    fn already_on_an_account(&self, ink: &Ink, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let passkeys = self.account.read(cx).offers_passkeys();
        let from_another_device = match self.account.read(cx).told_before_codes(t) {
            Some(why) => ink::note("before-codes", why, ink.muted).into_any_element(),
            None => link_running(
                "link-device",
                say!(t, add_this_device_from_another),
                self.on_account(Account::link_start),
                false,
                ink,
            ),
        };
        closing(
            [
                Some(
                    sans(500, BODY)
                        .child(words("join-question", {
                            let network = &self.session.read(cx).get().network;
                            say!(t, already_have_account_on_network, network)
                        }))
                        .into_any_element(),
                ),
                Some(from_another_device),
                Some(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(5.))
                        .child(ink::note("join-or-use", say!(t, or_use), ink.muted))
                        .when(passkeys, |ways| {
                            ways.child(link_named(
                                "passkey-sign-in",
                                say!(t, a_passkey),
                                say!(t, use_passkey),
                                self.on_account(Account::passkey_sign_in),
                                ink,
                            ))
                            .child(ink::note(
                                "join-or",
                                say!(t, or),
                                ink.muted,
                            ))
                        })
                        .child(link_named(
                            "recover",
                            say!(t, recovery_words_in_text),
                            say!(t, use_recovery_words),
                            self.on_account(Account::recover_show),
                            ink,
                        ))
                        .into_any_element(),
                ),
            ]
            .into_iter()
            .flatten(),
            ink,
        )
        .id("join-account")
        .control(Role::Group, say!(t, already_have_account))
        .into_any_element()
    }

    fn uninvited(&self, uninvited: Uninvited, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let problem = self.told_at_the_account_step(cx);
        let refused = problem.map(|problem| alert("create-account-error", problem, &ink));
        let open = uninvited.opens_here.then(|| {
            ink::button(
                "open-invite",
                say!(t, open_invite),
                Kind::Primary,
                self.on_session(Session::disconnect),
                false,
                &ink,
            )
        });
        let join = self.already_on_an_account(&ink, cx);
        self.frame(
            LauncherScreen {
                id: "uninvited",
                caption: self.node_caption(cx),
                now: None,
                footer: self.back_to_networks(None, None, open, t),
                label: say!(t, account),
                headline: uninvited.title,
                lead: Some(uninvited.about),
                body: refused.into_iter().chain([join]).collect(),
            },
            window,
            cx,
        )
    }

    fn told_at_the_account_step(&self, cx: &App) -> Option<Words> {
        let account = self.account.read(cx).get();
        let told = (self.session.read(cx).get()).told_at_the_account_step(account);
        (!told.is_empty()).then(|| told.said(Tongue::of(cx)))
    }

    fn not_now(&self, ink: &Ink, cx: &App) -> AnyElement {
        link_running(
            "create-account-later",
            say!(Tongue::of(cx), not_now),
            self.on_account(Account::create_later),
            true,
            ink,
        )
    }

    fn passkey_waiting(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let passkey = [row(
            say!(t, your_passkey_in_browser),
            say!(t, this_screen_moves_on_when),
            Progress::Running,
        )];
        self.frame(
            LauncherScreen {
                id: "passkey-waiting",
                caption: self.node_caption(cx),
                now: Some(say!(t, passkey_in_your_browser)),
                footer: Footer {
                    back: Some((
                        "passkey-cancel",
                        say!(t, cancel),
                        Box::new(self.leaves(WayBack::Passkey)),
                    )),
                    nudge: Some(say!(t, closed_browser_cancel_then_choose)),
                    ..Footer::default()
                },
                label: say!(t, account_passkey),
                headline: say!(t, continue_in_your_browser),
                lead: Some(say!(t, your_browser_asks_for_your)),
                body: step_rows(&passkey, &ink, t).collect(),
            },
            window,
            cx,
        )
    }

    fn link_waiting(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let account = self.account.read(cx).get();
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let fingerprint = noded_client::hex::hex_decode(account.signer_key())
            .map(|key| noded_client::join::fingerprint(&key))
            .unwrap_or_default();
        let ended = matches!(account.link, Linking::Ended(..));
        let color = if ended { ink.muted } else { ink.ink };
        let big = |id: &'static str, name: Words, text: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(tag(SharedString::from(format!("{id}-tag")), name, &ink))
                .child(crate::a11y::whole(
                    mono(400, LARGE)
                        .text_color(color)
                        .id(id)
                        .control(Role::Label, Words::as_is(text.clone()))
                        .child(text),
                ))
        };
        let network = self.session.read(cx).get().network.clone();
        let (now, caption) = match account.link {
            Linking::Asking => (say!(t, getting_code), say!(t, from_network_itself, network)),
            _ => (
                say!(t, waiting_for_approval),
                say!(t, on_device_already_signed_in_to, network),
            ),
        };
        let approval = [row(now.clone(), caption, Progress::Running)];
        let code = match account.link.code() {
            "" => None,
            code => Some(code.to_owned()),
        };
        let copy = code.clone().filter(|_| !ended).map(|code| {
            ink::copy_button("link-code-copy", say!(t, copy), code, &ink).into_any_element()
        });
        let body = vec![
            div()
                .flex()
                .gap(px(40.))
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(12.))
                        .child(big(
                            "link-code",
                            say!(t, code),
                            code.unwrap_or_else(|| "…".into()),
                        ))
                        .children(copy),
                )
                .child(big("link-fingerprint", say!(t, this_device), fingerprint))
                .into_any_element(),
            div()
                .children((!ended).then(|| div().children(step_rows(&approval, &ink, t))))
                .into_any_element(),
            crate::a11y::live(
                sans(400, SECONDARY)
                    .text_color(ink.muted)
                    .id("link-waiting-status"),
                Role::Status,
                accesskit::Live::Polite,
                LINK_WAITING.said(t),
            )
            .child(LINK_WAITING.said(t))
            .into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .children(
                    (account.link.why()).map(|why| alert("link-error", said(why).said(t), &ink)),
                )
                .children(ended.then(|| {
                    div().flex().child(button(
                        "link-new-code",
                        say!(t, new_code),
                        Kind::Primary,
                        self.on_account(Account::link_again),
                        false,
                        &ink,
                    ))
                }))
                .into_any_element(),
        ];
        self.frame(
            LauncherScreen {
                id: "link-waiting",
                caption: self.node_caption(cx),
                now: (!ended).then_some(now),
                footer: Footer {
                    back: Some((
                        "link-back",
                        say!(t, back),
                        Box::new(self.leaves(WayBack::Link)),
                    )),
                    nudge: (!ended).then(|| say!(t, moves_on_by_itself_once)),
                    ..Footer::default()
                },
                label: say!(t, account_another_device),
                headline: say!(t, approve_this_device),
                lead: None,
                body,
            },
            window,
            cx,
        )
    }
}
