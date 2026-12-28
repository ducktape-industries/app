//! The launcher's account screens: name a new account, or add this device
//! to one that exists through a passkey (`passkey_waiting`) or another
//! device (`link_waiting`). See launcher.rs for key vs account.

use super::super::super::entities::{Account, Progress, Session, WayBack};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, closing, row, step_rows};
use crate::a11y::Control as _;
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::session::{Linking, Uninvited};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use noded_client::join::said;

const LINK_WAITING: Both<&str> = Both::new(
    "On a device already signed in, open the account menu, choose \"Add a device…\" and type the code. Approve there only if it shows the same four-and-four.",
    "이미 로그인된 기기에서 계정 메뉴를 열고 \"기기 추가…\"를 고른 뒤 코드를 입력하세요. 같은 네 자리·네 자리가 보일 때만 그 기기에서 승인하세요.",
);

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
        let name = self.fields.name.input(
            "create-account-name",
            TextField {
                label: t.says("Account name", "계정 이름"),
                hint: None,
                private: false,
                error: (!account.error.is_empty()).then(|| account.error.of(t).clone()),
                size: 22.,
            },
            cx,
        );
        let focused = self.fields.name.focused(window, cx);
        let passkeys = self.account.read(cx).offers_passkeys();
        let passkey_first = self.account.read(cx).passkey_first();
        let told = self.account.read(cx).told_before_a_new_account(t);
        let below = match account.error.is_empty() {
            true => ink::note(
                "account-name-note",
                told.unwrap_or_else(|| {
                    t.says(
                        "The account number is given when it's created.",
                        "계정 번호는 만들 때 정해집니다.",
                    )
                }),
                ink.muted,
            )
            .into_any_element(),
            false => alert("create-account-error", account.error.of(t).clone(), &ink),
        };
        let busy = account.busy;
        let typed = self.fields.name.state.read(cx).value().trim().to_owned();
        let creating = Vec::from_iter(busy.then(|| {
            row(
                t.says(format!("Creating {typed}"), format!("{typed} 만드는 중")),
                t.says(
                    "Signed by this device; the network gives it a number",
                    "이 기기가 서명하고, 네트워크가 번호를 줍니다",
                ),
                Progress::Running,
            )
        }));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(field(
                "account-name-label",
                t.says("Name", "이름"),
                sans(400, 22.)
                    .child(field_box(name, focused, false, 56., &ink).text_size(px(ink::fit(22.))))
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
                (true, _) => t.says("Creating", "만드는 중"),
                (false, true) => t.says("Create without a passkey", "패스키 없이 만들기"),
                (false, false) => t.says("Create account", "계정 만들기"),
            },
            plain,
            self.with_field(&self.fields.name, Account::create_submit),
            Press::busy(busy),
            &ink,
        );
        let passkey = ink::button(
            "passkey-create",
            t.says("Create with a passkey", "패스키로 만들기"),
            with_passkey,
            self.with_field(&self.fields.name, Account::passkey_create),
            busy,
            &ink,
        );
        let now = busy.then(|| t.says(format!("Creating {typed}"), format!("{typed} 만드는 중")));
        let join = self.already_on_an_account(&ink, cx);
        self.frame(
            LauncherScreen {
                id: "account-step",
                caption: self.node_caption(cx),
                now,
                footer: Footer {
                    links: vec![self.not_now(&ink, cx)],
                    actions: match (passkeys, passkey_first) {
                        (false, _) => vec![create],
                        (true, true) => vec![create, passkey],
                        (true, false) => vec![passkey, create],
                    },
                    ..Footer::default()
                },
                label: t.says("Account", "계정"),
                headline: t.says("What should people call you?", "사람들이 나를 뭐라고 부를까요?"),
                lead: Some({
                    let network = &self.session.read(cx).get().network;
                    t.says(
                        format!("Your account is the name beside everything you write on {network}. This device's key signs for it."),
                        format!("계정은 {network}에 내가 쓰는 모든 것 옆에 붙는 이름입니다. 이 기기의 키가 계정을 대신해 서명합니다."),
                    )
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
                t.says(
                    "Add this device from another device",
                    "다른 기기에서 이 기기 추가",
                ),
                self.on_account(Account::link_start),
                false,
                ink,
            ),
        };
        closing(
            [
                Some(
                    sans(500, 14.)
                        .child(words("join-question", {
                            let network = &self.session.read(cx).get().network;
                            t.says(
                                format!("Already have an account on {network}?"),
                                format!("{network}에 이미 계정이 있나요?"),
                            )
                        }))
                        .into_any_element(),
                ),
                Some(from_another_device),
                Some(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap(px(5.))
                        .child(ink::note(
                            "join-or-use",
                            t.says("Or use", "다른 방법:"),
                            ink.muted,
                        ))
                        .when(passkeys, |ways| {
                            ways.child(link_named(
                                "passkey-sign-in",
                                t.says("a passkey", "패스키"),
                                t.says("Use a passkey", "패스키 사용"),
                                self.on_account(Account::passkey_sign_in),
                                ink,
                            ))
                            .child(ink::note(
                                "join-or",
                                t.says("or", "또는"),
                                ink.muted,
                            ))
                        })
                        .child(link_named(
                            "recover",
                            t.says("recovery words", "복구 단어"),
                            t.says("Use recovery words", "복구 단어 사용"),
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
        .control(
            Role::Group,
            t.says("Already have an account", "이미 계정이 있음"),
        )
        .into_any_element()
    }

    fn uninvited(&self, uninvited: Uninvited, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let error = &self.account.read(cx).get().error;
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let refused =
            (!error.is_empty()).then(|| alert("create-account-error", error.of(t).clone(), &ink));
        let open = uninvited.opens_here.then(|| {
            ink::button(
                "open-invite",
                t.says("Open an invite", "초대 열기"),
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
                footer: Footer {
                    links: vec![self.not_now(&ink, cx)],
                    actions: Vec::from_iter(open),
                    ..Footer::default()
                },
                label: t.says("Account", "계정"),
                headline: uninvited.title,
                lead: Some(uninvited.about),
                body: refused.into_iter().chain([join]).collect(),
            },
            window,
            cx,
        )
    }

    fn not_now(&self, ink: &Ink, cx: &App) -> AnyElement {
        link_running(
            "create-account-later",
            Tongue::of(cx).says("Not now", "나중에"),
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
            t.says("Your passkey, in the browser", "브라우저의 패스키"),
            t.says(
                "This screen moves on when the browser answers",
                "브라우저가 응답하면 이 화면이 넘어갑니다",
            ),
            Progress::Running,
        )];
        self.frame(
            LauncherScreen {
                id: "passkey-waiting",
                caption: self.node_caption(cx),
                now: Some(t.says("Passkey, in your browser", "브라우저의 패스키")),
                footer: Footer {
                    back: Some((
                        "passkey-cancel",
                        t.says("Cancel", "취소"),
                        Box::new(self.leaves(WayBack::Passkey)),
                    )),
                    nudge: Some(t.says("Closed the browser? Cancel, then choose the passkey again.", "브라우저를 닫았나요? 취소한 뒤 패스키를 다시 고르세요.")),
                    ..Footer::default()
                },
                label: t.says("Account · passkey", "계정 · 패스키"),
                headline: t.says("Continue in your browser", "브라우저에서 계속하세요"),
                lead: Some(
                    t.says("Your browser asks for your passkey twice. If it is on your phone, choose the phone in that window.", "브라우저가 패스키를 두 번 묻습니다. 패스키가 휴대폰에 있으면 그 창에서 휴대폰을 고르세요."),
                ),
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
                    mono(400, 28.)
                        .text_color(color)
                        .id(id)
                        .control(Role::Label, Words::as_is(text.clone()))
                        .child(text),
                ))
        };
        let network = self.session.read(cx).get().network.clone();
        let (now, caption) = match account.link {
            Linking::Asking => (
                t.says("Getting a code", "코드를 받는 중"),
                t.says(
                    format!("From {network} itself"),
                    format!("{network} 네트워크에서 바로"),
                ),
            ),
            _ => (
                t.says("Waiting for approval", "승인을 기다리는 중"),
                t.says(
                    format!("On a device already signed in to {network}"),
                    format!("{network}에 이미 로그인된 기기에서"),
                ),
            ),
        };
        let approval = [row(now.clone(), caption, Progress::Running)];
        let code = match account.link.code() {
            "" => None,
            code => Some(code.to_owned()),
        };
        let copy = code.clone().filter(|_| !ended).map(|code| {
            ink::copy_button("link-code-copy", t.says("Copy", "복사"), code, &ink)
                .into_any_element()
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
                            t.says("Code", "코드"),
                            code.unwrap_or_else(|| "…".into()),
                        ))
                        .children(copy),
                )
                .child(big(
                    "link-fingerprint",
                    t.says("This device", "이 기기"),
                    fingerprint,
                ))
                .into_any_element(),
            div()
                .children((!ended).then(|| div().children(step_rows(&approval, &ink, t))))
                .into_any_element(),
            crate::a11y::live(
                sans(400, 13.)
                    .line_height(px(13. * 1.55))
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
                    (account.link.why())
                        .map(|why| alert("link-error", said(why).of(t).clone(), &ink)),
                )
                .children(ended.then(|| {
                    div().flex().child(button(
                        "link-new-code",
                        t.says("New code", "새 코드"),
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
                        t.says("Back", "뒤로"),
                        Box::new(self.leaves(WayBack::Link)),
                    )),
                    nudge: (!ended).then(|| {
                        t.says(
                            "Moves on by itself once approved.",
                            "승인되면 저절로 넘어갑니다.",
                        )
                    }),
                    ..Footer::default()
                },
                label: t.says("Account · another device", "계정 · 다른 기기"),
                headline: t.says("Approve this device", "이 기기 승인"),
                lead: None,
                body,
            },
            window,
            cx,
        )
    }
}
