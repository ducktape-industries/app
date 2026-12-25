//! The launcher's key screen: this device's key opening, locked, failed, or
//! behind a password from before. See launcher.rs for key vs account, and
//! away.rs for the screen while the network, not this device, keeps it waiting.

use super::super::super::entities::{Progress, Screen, Session, waited};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, progress, row, step_rows};
use crate::a11y::Named as _;
use ducktape_host::backend::KeySeat;
use ducktape_host::locale::Tongue;
use gpui_kit::*;

impl LauncherLayer {
    pub(super) fn unlock(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let (session, account) = (self.session.read(cx).get(), self.account.read(cx).get());
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let network = &session.network;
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
                t.says(format!("{network} · locked"), format!("{network} · 잠김")),
                t.says(format!("Sign in to {network}"), format!("{network}에 로그인")),
                Some(
                    t.says("This device's key still has a password from before. Type it once; the system keeps the key after that.", "이 기기의 키에 예전 비밀번호가 아직 있습니다. 한 번 입력하면 그 뒤로는 시스템이 키를 보관합니다."),
                ),
            ),
            (false, true, _) => (
                t.says(format!("{network} · locked"), format!("{network} · 잠김")),
                t.says(format!("Sign in to {network}"), format!("{network}에 로그인")),
                None,
            ),
            (false, false, true) => (
                t.says("Key", "키"),
                t.says("The key didn't open", "키가 열리지 않았습니다"),
                Some(t.says("The system holds this device's key and didn't hand it over.", "시스템이 이 기기의 키를 가지고 있지만 넘겨주지 않았습니다.")),
            ),
            (false, false, false) => (
                t.says("Key", "키"),
                t.says("Opening this device's key", "이 기기의 키를 여는 중"),
                Some(
                    t.says("It signs what you write, and the system keeps it: no password, nothing to write down.", "내가 쓰는 것에 서명하고 시스템이 보관합니다. 비밀번호도, 적어 둘 것도 없습니다."),
                ),
            ),
        };
        let other_chain = session.other_chain.then(|| {
            ink::note(
                "words",
                t.says(
                    format!("This is a different network also called {network}. It gets its own key on this device."),
                    format!("이름이 같은 다른 {network} 네트워크입니다. 이 기기에서 따로 키를 받습니다."),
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
                    label: t.says("Password for this device's key", "이 기기 키의 비밀번호"),
                    hint: None,
                    private: false,
                    error: failed.then(|| account.error.of(t).clone()),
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
                t.says("Password for this device's key", "이 기기 키의 비밀번호"),
                field_box(input, focused, border, 44., &ink).into_any_element(),
                failed.then(|| alert("unlock-error", account.error.of(t).clone(), &ink)),
                &ink,
            )
            .into_any_element()
        });
        let busy = account.busy;
        let no_key_seated = account.signer_key().is_empty();
        let opening = !(password_kept || locked || failed);
        let key_row = |progress| {
            row(
                t.says("This device's key", "이 기기의 키"),
                t.says(
                    "Waiting for the system to hand it over",
                    "시스템이 넘겨주기를 기다리는 중",
                ),
                progress,
            )
        };
        let account_row = |progress| {
            row(
                t.says(
                    format!("Your account on {network}"),
                    format!("{network}의 내 계정"),
                ),
                t.says(
                    "The node says whether this key has one",
                    "이 키에 계정이 있는지 노드가 알려 줍니다",
                ),
                progress,
            )
        };
        let opening_steps = match (opening, awaiting) {
            (false, _) => Vec::new(),
            (true, false) => vec![key_row(Progress::Running), account_row(Progress::Waiting)],
            (true, true) => vec![key_row(Progress::Done), account_row(Progress::Running)],
        };
        let primary = match (password_kept || locked, failed) {
            (true, _) => Some(t.says("Unlock", "잠금 해제")),
            (false, true) => Some(t.says("Try again", "다시 시도")),
            (false, false) => no_key_seated.then(|| t.says("Unlock", "잠금 해제")),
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
        let loose_error = (failed && !password_kept)
            .then(|| alert("unlock-error", account.error.of(t).clone(), &ink));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(other_chain)
            .children(password)
            .children(loose_error)
            .children(opening.then(|| {
                progress(
                    t.says("Signing in", "로그인하는 중"),
                    &opening_steps,
                    &ink,
                    t,
                )
            }))
            .children(step_rows(&opening_steps, &ink, t));
        let now = match (opening, awaiting) {
            (false, _) => None,
            (true, false) => Some(t.says("Waiting for the system", "시스템을 기다리는 중")),
            (true, true) => Some(t.says(
                format!("Your account on {network}"),
                format!("{network}의 내 계정"),
            )),
        };
        self.frame(
            LauncherScreen {
                id: "sign-in",
                caption: self.node_caption(cx),
                now,
                footer: Footer {
                    back: Some((
                        "disconnect",
                        t.says("Networks", "네트워크"),
                        Box::new(self.on_session(Session::disconnect)),
                    )),
                    links: vec![self.browse(&ink, t)],
                    nudge: (opening && primary.is_none()).then(|| {
                        t.says(
                            "This screen moves on by itself.",
                            "이 화면은 저절로 넘어갑니다.",
                        )
                    }),
                    actions: primary.into_iter().collect(),
                },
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
