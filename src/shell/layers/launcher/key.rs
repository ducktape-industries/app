//! The launcher's key screen: this device's key opening, locked, failed, or
//! behind a password from before. See launcher.rs for key vs account, and
//! away.rs for the screen while the network, not this device, keeps it waiting.

use super::super::super::entities::{Progress, Screen, waited};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, progress, row, step_rows};
use crate::a11y::Named as _;
use ducktape_host::backend::KeySeat;
use ducktape_host::locale::Tongue;
use gpui_kit::*;

impl LauncherLayer {
    fn link_ended(&self, network: &str, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let [headline, lead] = ducktape_host::session::link_ended(network, t);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let again = ink::button(
            "link-again",
            say!(t, try_again),
            Kind::Primary,
            |_| _ = ducktape_host::contract::os().starts_over(),
            false,
            &ink,
        );
        let screen = LauncherScreen {
            id: "link-ended",
            caption: self.node_caption(cx),
            now: None,
            footer: Footer {
                actions: vec![again],
                ..Footer::default()
            },
            label: say!(t, link),
            headline,
            lead: Some(lead),
            body: Vec::new(),
        };
        self.frame(screen, window, cx)
    }

    pub(super) fn unlock(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let (session, account) = (self.session.read(cx).get(), self.account.read(cx).get());
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let network = &session.network;
        if account.reads_only {
            return self.link_ended(network, window, cx);
        }
        let awaiting = matches!(
            *self.screen.read(cx).get(),
            Screen::Unlock { awaiting: true }
        );
        if let Some(on) = waited(&account.key, &session.link, awaiting) {
            return self.waiting(on, window, cx);
        }
        let failed = !account.error.is_empty();
        let password_kept = account.key == KeySeat::Password;
        let locked = account.key == KeySeat::Locked;
        let (label, headline, lead) = match (password_kept, locked, failed) {
            (true, _, _) => (
                say!(t, network_locked, network),
                say!(t, sign_in_to_network, network),
                Some(say!(t, this_devices_key_still_has)),
            ),
            (false, true, _) => (
                say!(t, network_locked, network),
                say!(t, sign_in_to_network, network),
                None,
            ),
            (false, false, true) => (
                say!(t, key),
                say!(t, key_didnt_open),
                Some(say!(t, system_holds_this_devices_key)),
            ),
            (false, false, false) => (
                say!(t, key),
                say!(t, opening_this_devices_key),
                Some(say!(t, it_signs_what_you_write)),
            ),
        };
        let other_chain = session.other_chain.then(|| {
            ink::note(
                "words",
                say!(t, this_is_different_network_also, network),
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
                    label: say!(t, password_for_this_devices_key),
                    hint: None,
                    private: false,
                    error: failed.then(|| account.error.said(t)),
                    size: 15.,
                },
                cx,
            );
            let focused = self.fields.password.focused(window, cx);
            field(
                "password-label",
                say!(t, password_for_this_devices_key),
                field_box(input, focused, failed, 44., &ink).into_any_element(),
                failed.then(|| alert("unlock-error", account.error.said(t), &ink)),
                &ink,
            )
            .into_any_element()
        });
        let busy = account.busy;
        let no_key_seated = account.signer_key().is_empty();
        let opening = !(password_kept || locked || failed);
        let key_row = |progress| {
            let waits_for = match progress {
                Progress::Done => say!(t, system_handed_it_over),
                _ => say!(t, waiting_for_system_to_hand),
            };
            row(say!(t, this_devices_key), waits_for, progress)
        };
        let account_row = |progress| {
            row(
                say!(t, your_account_on_network, network),
                say!(t, node_says_whether_this_key),
                progress,
            )
        };
        let opening_steps = match (opening, awaiting) {
            (false, _) => Vec::new(),
            (true, false) => vec![key_row(Progress::Running), account_row(Progress::Waiting)],
            (true, true) => vec![key_row(Progress::Done), account_row(Progress::Running)],
        };
        let primary = match (password_kept || locked, failed) {
            (true, _) => Some(say!(t, unlock)),
            (false, true) => Some(say!(t, try_again)),
            (false, false) => no_key_seated.then(|| say!(t, unlock)),
        }
        .map(|text| {
            ink::button(
                "unlock",
                text,
                Kind::Primary,
                self.with_field(&self.fields.password, crate::shell::sign_in::unlock),
                Press::busy(busy),
                &ink,
            )
        });
        let loose_error =
            (failed && !password_kept).then(|| alert("unlock-error", account.error.said(t), &ink));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(other_chain)
            .children(password)
            .children(loose_error)
            .children(opening.then(|| progress(say!(t, signing_in), &opening_steps, &ink, t)))
            .children(step_rows(&opening_steps, &ink, t));
        let now = match (opening, awaiting) {
            (false, _) => None,
            (true, false) => Some(say!(t, waiting_for_system)),
            (true, true) => Some(say!(t, your_account_on_network, network)),
        };
        let nudge = (opening && primary.is_none()).then(|| say!(t, this_screen_moves_on_by));
        self.frame(
            LauncherScreen {
                id: "sign-in",
                caption: self.node_caption(cx),
                now,
                footer: self.back_to_networks(self.browse(&ink, cx), nudge, primary, t),
                label,
                headline,
                lead,
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }
}
