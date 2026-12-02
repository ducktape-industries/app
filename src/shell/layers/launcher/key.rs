//! The launcher's key screen: this device's key opening, locked, failed, or
//! behind a password from before. See launcher.rs for key vs account.

use super::super::super::entities::{Account, Progress, Screen, Session};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, progress, row, step_rows};
use crate::a11y::Named as _;
use ducktape_host::backend::KeySeat;
use gpui_kit::*;

impl LauncherLayer {
    pub(super) fn unlock(&self, window: &mut Window, cx: &App) -> AnyElement {
        let (session, account) = (self.session.read(cx).get(), self.account.read(cx).get());
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let network = &session.network;
        let failed = !account.error.is_empty();
        let password_kept = account.key == KeySeat::Password;
        let locked = account.key == KeySeat::Locked;
        let (label, headline, lead) = match (password_kept, locked, failed) {
            (true, _, _) => (
                format!("{network} · locked"),
                format!("Sign in to {network}"),
                Some(
                    "This device's key still has a password from before. Type it once; the system keeps the key after that.",
                ),
            ),
            (false, true, _) => (
                format!("{network} · locked"),
                format!("Sign in to {network}"),
                None,
            ),
            (false, false, true) => (
                "Key".to_owned(),
                "The key didn't open".to_string(),
                Some("The system holds this device's key and didn't hand it over."),
            ),
            (false, false, false) => (
                "Key".to_owned(),
                "Opening this device's key…".to_string(),
                Some(
                    "It signs what you write, and the system keeps it: no password, nothing to write down.",
                ),
            ),
        };
        let other_chain = session.other_chain.then(|| {
            ink::note(
                "words",
                format!(
                    "This is a different network also called {network}. It gets its own key on this device."
                ),
                ink.muted,
            )
            .id("other-chain")
            .role_named_by_id(Role::Note)
            .into_any_element()
        });
        let password = password_kept.then(|| {
            let input = self.fields.password.input(
                "password",
                TextField {
                    label: "Password".into(),
                    private: false,
                    error: failed.then(|| account.error.clone()),
                    size: 15.,
                },
                cx,
            );
            let focused = self.fields.password.focused(window, cx);
            let border = match failed {
                true => ink.danger,
                false => ink.field,
            };
            field(
                "password-label",
                "Password for this device's key",
                field_box(input, focused, border, 44., &ink).into_any_element(),
                failed.then(|| alert("unlock-error", account.error.clone(), &ink)),
                &ink,
            )
            .into_any_element()
        });
        let busy = account.busy;
        let no_key_seated = account.signer_key().is_empty();
        let opening = !(password_kept || locked || failed);
        let awaiting = matches!(
            *self.screen.read(cx).get(),
            Screen::Unlock { awaiting: true }
        );
        let key_row = |progress| {
            row(
                "This device's key",
                "Waiting for the system to hand it over",
                progress,
            )
        };
        let account_row = |progress| {
            row(
                format!("Your account on {network}"),
                "The node says whether this key has one",
                progress,
            )
        };
        let opening_steps = match (opening, awaiting) {
            (false, _) => Vec::new(),
            (true, false) => vec![key_row(Progress::Running), account_row(Progress::Waiting)],
            (true, true) => vec![key_row(Progress::Done), account_row(Progress::Running)],
        };
        let primary = match (password_kept || locked, failed) {
            (true, _) => Some("Unlock"),
            (false, true) => Some("Try again"),
            (false, false) => no_key_seated.then_some("Unlock"),
        }
        .map(|text| {
            ink::button(
                "unlock",
                text,
                Kind::Primary,
                self.with_field(&self.fields.password, crate::shell::sign_in::unlock),
                busy,
                &ink,
            )
        });
        let loose_error =
            (failed && !password_kept).then(|| alert("unlock-error", account.error.clone(), &ink));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(other_chain)
            .children(password)
            .children(loose_error)
            .children(opening.then(|| progress("Signing in", &opening_steps, &ink)))
            .children(step_rows(&opening_steps, &ink));
        let browse = link_running(
            "browse",
            "Read without a key",
            self.on_account(Account::browse_without_key),
            true,
            &ink,
        );
        let now = match (opening, awaiting) {
            (false, _) => None,
            (true, false) => Some("Waiting for the system".to_owned()),
            (true, true) => Some(format!("Your account on {network}")),
        };
        self.frame(
            LauncherScreen {
                id: "sign-in",
                caption: self.node_caption(cx),
                now,
                footer: Footer {
                    back: Some((
                        "disconnect",
                        "Other networks",
                        Box::new(self.on_session(Session::disconnect)),
                    )),
                    links: vec![browse],
                    nudge: (opening && primary.is_none())
                        .then(|| "This screen moves on by itself.".into()),
                    actions: primary.into_iter().collect(),
                },
                label,
                headline,
                lead: lead.map(str::to_owned),
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }
}
