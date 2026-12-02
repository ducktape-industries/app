//! The launcher's account screens: name a new account, or add this device
//! to one that exists through a passkey (`passkey_waiting`) or another
//! device (`link_waiting`). See launcher.rs for key vs account.

use super::super::super::entities::{Account, Progress};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{LauncherLayer, LauncherScreen, buttons, closing, row, step_rows};
use crate::a11y::Control as _;
use gpui_kit::*;

const LINK_WAITING: &str = "On a device already signed in, open the account menu, choose \"Add a device…\" and type the code. Approve there only if it shows the same four-and-four. The code lasts five minutes.";

impl LauncherLayer {
    pub(super) fn account_step(&self, window: &mut Window, cx: &App) -> AnyElement {
        let account = self.account.read(cx).get();
        if account.passkey_waiting {
            return self.passkey_waiting(window, cx);
        }
        if !account.link_code.is_empty() {
            return self.link_waiting(window, cx);
        }
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let name = self.fields.name.input(
            "create-account-name",
            TextField {
                label: "Account name".into(),
                private: false,
                error: (!account.error.is_empty()).then(|| account.error.clone()),
                size: 22.,
            },
            cx,
        );
        let focused = self.fields.name.focused(window, cx);
        let below = match account.error.is_empty() {
            true => ink::note(
                "account-name-note",
                "The account number is given when it's created. Change the name later in Account.",
                ink.muted,
            )
            .into_any_element(),
            false => alert("create-account-error", account.error.clone(), &ink),
        };
        let busy = account.busy;
        let typed = self.fields.name.state.read(cx).value().trim().to_owned();
        let creating = Vec::from_iter(busy.then(|| {
            row(
                format!("Creating {typed}"),
                "Signed by this device; the network gives it a number",
                Progress::Running,
            )
        }));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(field(
                "account-name-label",
                "Name",
                sans(400, 22.)
                    .child(
                        field_box(name, focused, ink.field, 56., &ink).text_size(px(ink::fit(22.))),
                    )
                    .into_any_element(),
                Some(below),
                &ink,
            ))
            .child(
                buttons(
                    [
                        Some(ink::button(
                            "create-account",
                            match busy {
                                true => "Creating…",
                                false => "Create account",
                            },
                            Kind::Primary,
                            self.with_field(&self.fields.name, Account::create_submit),
                            Press::busy(busy),
                            &ink,
                        )),
                        Some(ink::button(
                            "passkey-create",
                            "Create with a passkey",
                            Kind::Secondary,
                            self.with_field(&self.fields.name, Account::passkey_create),
                            busy,
                            &ink,
                        )),
                        Some(link_running(
                            "create-account-later",
                            "Not now",
                            self.on_account(Account::create_later),
                            true,
                            &ink,
                        )),
                    ]
                    .into_iter()
                    .flatten(),
                )
                .items_center(),
            )
            .children(step_rows(&creating, &ink));
        let join = closing(
            [
                Some(
                    sans(500, 14.)
                        .child(words(
                            "join-question",
                            format!(
                                "Already have an account on {}?",
                                self.session.read(cx).get().network
                            ),
                        ))
                        .into_any_element(),
                ),
                Some(link_running(
                    "link-device",
                    "Add this device from another device",
                    self.on_account(Account::link_start),
                    false,
                    &ink,
                )),
                Some(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap(px(5.))
                        .child(ink::note("join-or-use", "Or use", ink.muted))
                        .child(link_running(
                            "passkey-sign-in",
                            "a passkey",
                            self.on_account(Account::passkey_sign_in),
                            true,
                            &ink,
                        ))
                        .child(ink::note("join-or", "or", ink.muted))
                        .child(link_running(
                            "recover",
                            "a recovery key",
                            self.on_account(Account::recover_show),
                            true,
                            &ink,
                        ))
                        .into_any_element(),
                ),
            ]
            .into_iter()
            .flatten(),
            &ink,
        )
        .id("join-account")
        .control(Role::Group, "Already have an account");
        self.frame(
            LauncherScreen {
                id: "account-step",
                tight: false,
                caption: self.node_caption(cx),
                back: None,
                label: "Account".into(),
                headline: "What should people call you?".into(),
                lead: Some(format!(
                "Your account is the name beside everything you write on {}. This device's key signs for it.",
                self.session.read(cx).get().network
            )),
                body: vec![form.into_any_element(), join.into_any_element()],
            },
            window,
            cx,
        )
    }

    fn passkey_waiting(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let links = closing(
            [link_running(
                "passkey-cancel",
                "Cancel",
                self.on_account(Account::passkey_cancel),
                false,
                &ink,
            )],
            &ink,
        );
        let passkey = [row(
            "Your passkey, in the browser",
            "This screen moves on when the browser answers",
            Progress::Running,
        )];
        self.frame(
            LauncherScreen {
                id: "passkey-waiting",
                tight: false,
                caption: self.node_caption(cx),
                back: None,
                label: "Account · passkey".into(),
                headline: "Continue in your browser".into(),
                lead: Some(
                    "Your browser asks for your passkey twice. If it is on your phone, choose the phone in that window."
                        .into(),
                ),
                body: step_rows(&passkey, &ink)
                    .chain(std::iter::once(links.into_any_element()))
                    .collect(),
            },
            window,
            cx,
        )
    }

    fn link_waiting(&self, window: &mut Window, cx: &App) -> AnyElement {
        let account = self.account.read(cx).get();
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let fingerprint = noded_client::hex::hex_decode(account.signer_key())
            .map(|key| noded_client::join::fingerprint(&key))
            .unwrap_or_default();
        let big = |id: &'static str, name: &'static str, text: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(tag(SharedString::from(format!("{id}-tag")), name, &ink))
                .child(crate::a11y::whole(
                    mono(400, 28.)
                        .id(id)
                        .control(Role::Label, text.clone())
                        .child(text),
                ))
        };
        let copy = {
            let code = account.link_code.clone();
            ink::button(
                "link-code-copy",
                "Copy",
                Kind::Small,
                move |cx: &mut App| cx.write_to_clipboard(ClipboardItem::new_string(code.clone())),
                false,
                &ink,
            )
        };
        let network = self.session.read(cx).get().network.clone();
        let approval = [row(
            "Waiting for approval",
            format!("On a device already signed in to {network}"),
            Progress::Running,
        )];
        let body = vec![
            div()
                .flex()
                .gap(px(40.))
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(12.))
                        .child(big("link-code", "Code", account.link_code.clone()))
                        .child(copy),
                )
                .child(big("link-fingerprint", "This device", fingerprint))
                .into_any_element(),
            div()
                .children(step_rows(&approval, &ink))
                .into_any_element(),
            crate::a11y::live(
                sans(400, 13.)
                    .line_height(px(13. * 1.55))
                    .text_color(ink.muted)
                    .id("link-waiting-status"),
                Role::Status,
                accesskit::Live::Polite,
                LINK_WAITING,
            )
            .child(LINK_WAITING)
            .into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .children(
                    (!account.error.is_empty())
                        .then(|| alert("link-error", account.error.clone(), &ink)),
                )
                .into_any_element(),
        ];
        self.frame(
            LauncherScreen {
                id: "link-waiting",
                tight: false,
                caption: self.node_caption(cx),
                back: Some((
                    "link-back",
                    "← Back",
                    Box::new(self.on_account(Account::link_cancel)),
                )),
                label: "Account · another device".into(),
                headline: "Approve this device".into(),
                lead: None,
                body,
            },
            window,
            cx,
        )
    }
}
