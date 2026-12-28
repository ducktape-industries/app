//! "Add a device", a sheet over the Account tab: the new device's code typed, its key's fingerprint
//! to compare, the approval, and the wait until that device is on the account. The host runs the flow
//! (`Account::approve_find`, `approve_confirm`, `approve_again`); the sheet draws what it holds.

use super::field::{Field, Under};
use super::join::{self, Kind};
use super::look::{self, Labelled as _, Palette, Spoken as _};
use super::{Root, sheet};
use ducktape_host::a11y;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::loading_circle;
use ducktape_host::session::{AccountState, Approving, Shared};
use ducktape_host::soft_keyboard;
use ducktape_host::text_input::TextInput;
use gpui_kit::accesskit::Live;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Autocapitalize, Context, Div, Entity, FontWeight,
    InteractiveElement as _, ParentElement as _, Role, Stateful, StatefulInteractiveElement as _,
    Styled as _, Subscription, TextInputConfiguration, Window, div, px,
};

/// The code field and what its keys do: a keystroke takes the host's
/// refusal down, return is Next, focus raises the keyboard.
pub fn field(
    window: &mut Window,
    cx: &mut Context<Root>,
) -> (
    Entity<InputState>,
    Entity<TextInput<InputMode>>,
    Subscription,
) {
    let code = cx.new(|cx| InputState::new(window, cx));
    let keys = TextInput::new(&code, keyboard(), cx);
    let heard = cx.subscribe_in(
        &code,
        window,
        |root, code, event: &InputEvent, window, cx| match event {
            InputEvent::Change => root
                .shared
                .account
                .update(cx, |account, cx| account.clear_error(cx)),
            InputEvent::PressEnter { .. } => find(&root.shared, code, cx),
            InputEvent::Focus => soft_keyboard::raise(code.entity_id(), Default::default(), window),
            InputEvent::Blur => soft_keyboard::let_go(code.entity_id(), window, cx),
        },
    );
    (code, keys, heard)
}

fn keyboard() -> TextInputConfiguration {
    TextInputConfiguration {
        autocapitalize: Autocapitalize::Characters,
        ..TextInputConfiguration::default()
    }
}

fn find(shared: &Shared, code: &Entity<InputState>, cx: &mut App) {
    let typed = code.read(cx).value().to_string();
    shared
        .account
        .update(cx, |account, cx| account.approve_find(typed, cx));
}

pub fn content(
    shared: &Shared,
    account: &AccountState,
    code: &Entity<InputState>,
    focused: bool,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let busy = account.busy;
    let problem = account
        .approve
        .why()
        .map(|why| noded_client::join::said(why).of(t).clone());
    let said = |words: Words| {
        palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .says("approve/how", words)
    };
    let body = div()
        .flex()
        .flex_col()
        .gap(px(look::gap::LG))
        .pt(px(look::gap::BLOCK))
        .px(px(look::GUTTER))
        .pb(px(look::gap::SM));
    let done = matches!(account.approve, Approving::Sent(_));
    let body = match account.approve.clone() {
        Approving::Code(_) => {
            let mut next = join::button(
                "approve/next",
                t.says("Next", "다음"),
                Kind::Primary,
                None,
                busy,
                palette,
            );
            if !busy {
                let (shared, code) = (shared.clone(), code.clone());
                next = next.on_press(move |_, _, cx| find(&shared, &code, cx));
            }
            let field = Field {
                input: code,
                keys: Default::default(),
                id: "approve/code",
                label: t.says("Code", "코드"),
                placeholder: None,
                mono: true,
                focused,
                required: true,
                private: false,
                under: problem.map_or(Under::Nothing, Under::Refused),
            };
            body.child(said(t.says(
                "On the new device, choose \"Add this device from another device\" (on a phone, \
                 \"Add this phone from another device\"). Type the code it shows.",
                "새 기기에서 \"다른 기기에서 이 기기 추가\"(휴대폰에서는 \"다른 기기에서 이 휴대폰 추가\")를 \
                 고르고, 거기 나온 코드를 입력하세요.",
            )))
            .child(field.drawn(palette, cx))
            .child(next.w_full())
        }
        Approving::Found(fingerprint, _) => {
            let mut approve = join::button(
                "approve/confirm",
                t.says("Approve", "승인"),
                Kind::Primary,
                None,
                busy,
                palette,
            );
            if !busy {
                let account = shared.account.clone();
                approve = approve.on_press(move |_, _, cx| {
                    account.update(cx, |account, cx| account.approve_confirm(cx));
                });
            }
            body.child(said(t.says(
                "Approve only if the new device shows these same characters. It can then write \
                 as your account.",
                "새 기기에 똑같은 글자가 보일 때만 승인하세요. 승인하면 그 기기가 내 계정으로 쓸 수 있습니다.",
            )))
            .child(boxed(fingerprint, palette, t))
            .children(problem.map(|problem| join::notice("approve/failure", problem, palette)))
            .child(approve.w_full())
        }
        Approving::Sent(fingerprint) => {
            let account = shared.account.clone();
            let again = join::button(
                "approve/again",
                t.says("Type the code again", "코드 다시 입력"),
                Kind::Secondary,
                None,
                false,
                palette,
            )
            .on_press(move |_, _, cx| {
                account.update(cx, |account, cx| account.approve_again(cx));
            });
            let waiting = t.says("Waiting for the new device", "새 기기를 기다리는 중");
            body.child(said(t.says(
                "Approved. The new device joins by itself. If it says the code does not match, \
                 type the code again.",
                "승인했습니다. 새 기기는 저절로 들어옵니다. 새 기기에 코드가 맞지 않는다고 나오면 \
                 코드를 다시 입력하세요.",
            )))
            .child(boxed(fingerprint, palette, t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(look::gap::SM))
                    .child(loading_circle(px(16.), palette.muted()))
                    .child(
                        a11y::live(
                            palette
                                .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                                .id("approve/waiting"),
                            Role::Status,
                            Live::Polite,
                            waiting.clone(),
                        )
                        .debug_selector(|| "approve/waiting".to_owned())
                        .child(waiting),
                    ),
            )
            .child(again.w_full())
        }
    };
    let cancel = join::button(
        "approve/cancel",
        match done {
            true => t.says("Close", "닫기"),
            false => t.says("Cancel", "취소"),
        },
        Kind::Quiet,
        None,
        false,
        palette,
    )
    .on_press(cx.listener(|root, _, _, cx| root.close_sheet(cx)));
    div()
        .flex()
        .flex_col()
        .child(sheet::title(t.says("Add a device", "기기 추가"), palette))
        .child(body.child(div().flex().justify_center().child(cancel)))
}

fn boxed(fingerprint: String, palette: Palette, t: Tongue) -> Stateful<Div> {
    let drawn = t.says("KEY FINGERPRINT", "키 지문");
    let name = t.says("Key fingerprint", "키 지문");
    div()
        .id("approve/fingerprint")
        .label(Words::joined(
            [name, Words::as_is(fingerprint.clone())],
            ", ",
        ))
        .aria_description(look::spelled(&fingerprint))
        .debug_selector(|| "approve/fingerprint".to_owned())
        .flex()
        .flex_col()
        .gap(px(look::gap::LG))
        .p(px(look::gap::BLOCK))
        .border_1()
        .border_color(palette.border_strong())
        .child(
            palette
                .text(look::EYEBROW, FontWeight::MEDIUM, palette.muted())
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .child(drawn),
        )
        .child(
            palette
                .text(look::DISPLAY, FontWeight::MEDIUM, palette.foreground())
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .child(fingerprint),
        )
}
