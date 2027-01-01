//! "Add a device", a sheet: what brings the new device here, as a code to scan and to send, over the field for the code
//! it then shows; its key's fingerprint to compare, the approval, the wait until that device is on the account, and that
//! it is. The host runs the flow (`Account::approve_find`, `approve_confirm`, `approve_again`); the sheet draws what it
//! holds.

use super::field::{Field, Under};
use super::join::{self, Kind};
use super::look::{self, Labelled as _, Palette, Spoken as _};
use super::{Root, leads_in, sheet};
use ducktape_host::a11y;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::loading_circle;
use ducktape_host::session::{Adding, Approving, Shared};
use ducktape_host::soft_keyboard;
use ducktape_host::text_input::TextInput;
use gpui_kit::accesskit::Live;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Autocapitalize, Context, Div, Entity, FontWeight,
    InteractiveElement as _, ParentElement as _, Role, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, TextInputConfiguration, Window,
    div, px,
};

const CODE: f32 = 190.;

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
    adding: &Adding,
    code: &Entity<InputState>,
    focused: bool,
    page: &ScrollHandle,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx).asking();
    let account = &adding.account;
    let busy = account.busy;
    let problem = account
        .approve
        .why()
        .map(|why| noded_client::join::said(why).said(t));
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
    let step = |id: &'static str, said: Words| {
        palette
            .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
            .says(id, said)
    };
    let done = matches!(account.approve, Approving::Sent(_) | Approving::Added);
    let body = match account.approve.clone() {
        Approving::Code(_) => {
            let mut next = join::button(
                "approve/next",
                say!(t, next),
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
                label: say!(t, code),
                placeholder: None,
                mono: true,
                focused,
                required: true,
                private: false,
                under: problem.map_or(Under::Nothing, Under::Refused),
            };
            let field = div()
                .relative()
                .child(field.drawn(palette, cx))
                .children(focused.then(|| look::asks_for_the_whole_of_its_box(page)));
            let body = match &adding.brings {
                Some(brings) => body
                    .child(step("approve/opens", say!(t, open_this_on_new_device)))
                    .child(leads_in::scanned(
                        "approve/link",
                        &brings.opens,
                        CODE,
                        palette,
                    ))
                    .child(said(
                        (brings.by_address(t))
                            .unwrap_or_else(|| say!(t, point_camera_or_send_link)),
                    ))
                    .child(leads_in::handed_on(
                        ["approve/copy-link", "approve/share-link"],
                        &brings.opens,
                        palette,
                        cx,
                    ))
                    .child(
                        step("approve/types", say!(t, then_type_code_it_shows))
                            .pt(px(look::gap::XS)),
                    ),
                None => body.child(said(adding.by_an_invite(t))),
            };
            body.child(field).child(next.w_full())
        }
        Approving::Found(fingerprint, _) => {
            let mut approve = join::button(
                "approve/confirm",
                say!(t, approve),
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
            body.child(said(say!(t, approve_only_if_new_device)))
                .child(boxed(fingerprint, palette, t))
                .children(problem.map(|problem| join::notice("approve/failure", problem, palette)))
                .child(approve.w_full())
        }
        Approving::Sent(fingerprint) => {
            let account = shared.account.clone();
            let again = join::button(
                "approve/again",
                say!(t, type_code_again),
                Kind::Secondary,
                None,
                false,
                palette,
            )
            .on_press(move |_, _, cx| {
                account.update(cx, |account, cx| account.approve_again(cx));
            });
            let waiting = say!(t, waiting_for_new_device);
            body.child(said(say!(t, approved_new_device_joins_by)))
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
        Approving::Added => {
            let [is_in, opens] = Approving::added(&adding.network, t);
            let is_in = a11y::live(
                palette
                    .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                    .id("approve/added"),
                Role::Status,
                Live::Polite,
                is_in.clone(),
            )
            .debug_selector(|| "approve/added".to_owned())
            .child(is_in);
            let words = div()
                .flex()
                .flex_col()
                .gap(px(look::gap::XS))
                .child(is_in)
                .child(said(opens));
            body.child(words)
        }
    };
    let cancel = join::button(
        "approve/cancel",
        match done {
            true => say!(t, close),
            false => say!(t, cancel),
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
        .child(sheet::title(say!(t, add_device), palette))
        .child(body.child(div().flex().justify_center().child(cancel)))
}

fn boxed(fingerprint: String, palette: Palette, t: Tongue) -> Stateful<Div> {
    let drawn = say!(t, key_fingerprint_in_capitals);
    let name = say!(t, key_fingerprint);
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
                .text(look::SECONDARY, FontWeight::MEDIUM, palette.muted())
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .child(drawn),
        )
        .child(
            palette
                .text(look::LARGE, FontWeight::MEDIUM, palette.foreground())
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .child(fingerprint),
        )
}
