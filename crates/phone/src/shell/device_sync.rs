//! Settings' Device sync section on a phone: this phone's name and relay, the devices it is
//! paired with, and both halves of pairing, drawn from `DeviceSync`'s `Shown` and written to it.

use super::look::{self, Palette};
use super::{Root, join};
use ducktape_host::a11y::Control as _;
use ducktape_host::backend::device_sync::DEFAULT_RELAY;
use ducktape_host::contract::Keyboard;
use ducktape_host::session::{DeviceSync, SyncShown};
use ducktape_host::text_input::TextInput;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Div, Entity, Focusable as _,
    FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

const RELAY_HINT: &str = "Your settings travel through this relay, encrypted with age for your devices alone. It holds each message only until the device it is for takes it. Anyone can run one.";

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Name,
    Relay,
    Code,
}

struct Typed {
    input: Entity<InputState>,
    keys: Entity<TextInput<InputMode>>,
}

pub(super) struct Fields {
    name: Typed,
    relay: Typed,
    code: Typed,
    refused: Option<&'static str>,
    seen: (String, String),
    approved: bool,
}

impl Fields {
    pub(super) fn new(
        sync: &Entity<DeviceSync>,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) -> (Self, Vec<Subscription>) {
        let mut heard = Vec::new();
        let name = typed(Field::Name, "This phone", window, cx, &mut heard);
        let relay = typed(Field::Relay, DEFAULT_RELAY, window, cx, &mut heard);
        let code = typed(Field::Code, "Paste a code", window, cx, &mut heard);
        heard.push(cx.observe_in(sync, window, |root, sync, window, cx| {
            root.sync.heard(&sync, window, cx)
        }));
        let mut fields = Self {
            name,
            relay,
            code,
            refused: None,
            seen: Default::default(),
            approved: false,
        };
        fields.heard(sync, window, cx);
        (fields, heard)
    }

    pub(super) fn keys(&self) -> Vec<AnyElement> {
        [&self.name, &self.relay, &self.code]
            .into_iter()
            .map(|typed| TextInput::element(&typed.keys).into_any_element())
            .collect()
    }

    fn heard(&mut self, sync: &Entity<DeviceSync>, window: &mut Window, cx: &mut App) {
        let shown = sync.read(cx).get();
        let seen = (shown.name.clone(), shown.relay.clone());
        if seen.0 != self.seen.0 {
            set(&self.name.input, seen.0.clone(), window, cx);
        }
        if seen.1 != self.seen.1 {
            set(&self.relay.input, seen.1.clone(), window, cx);
        }
        self.seen = seen;
        if std::mem::take(&mut self.approved) {
            set(&self.code.input, String::new(), window, cx);
        }
    }
}

fn typed(
    field: Field,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<Root>,
    heard: &mut Vec<Subscription>,
) -> Typed {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let keys = TextInput::new(&input, Default::default(), cx);
    heard.push(cx.subscribe_in(
        &input,
        window,
        move |root, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if field == Field::Code && root.sync.refused.take().is_some() {
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => match field {
                Field::Code => approve(root, cx),
                Field::Name | Field::Relay => moved(root, cx),
            },
            InputEvent::Focus => join::keyboard(window, Some(keyboard(field))),
            InputEvent::Blur => join::keyboard(window, None),
        },
    ));
    Typed { input, keys }
}

fn keyboard(field: Field) -> Keyboard {
    match field {
        Field::Relay => Keyboard {
            kind: view_wire::VirtualKeyboard::Url,
            secure: false,
        },
        Field::Name | Field::Code => Keyboard::default(),
    }
}

fn set(input: &Entity<InputState>, text: String, window: &mut Window, cx: &mut App) {
    if *input.read(cx).value() != *text {
        input.update(cx, |input, cx| input.set_value(text, window, cx));
    }
}

fn moved(root: &mut Root, cx: &mut Context<Root>) {
    let name = root.sync.name.input.read(cx).value().trim().to_owned();
    let relay = DeviceSync::relay_typed(root.sync.relay.input.read(cx).value().as_ref());
    let sync = root.shared.common.device_sync.clone();
    sync.update(cx, |sync, cx| sync.move_to(name, relay, cx));
}

fn approve(root: &mut Root, cx: &mut Context<Root>) {
    let code = root.sync.code.input.read(cx).value().trim().to_owned();
    let sync = root.shared.common.device_sync.clone();
    match sync.update(cx, |sync, cx| sync.approve(&code, cx)) {
        true => root.sync.approved = true,
        false => root.sync.refused = Some(DeviceSync::NOT_A_CODE),
    }
    cx.notify();
}

pub(super) fn section(
    fields: &Fields,
    shown: &SyncShown,
    window: &Window,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let focused = |typed: &Typed| typed.input.read(cx).focus_handle(cx).is_focused(window);
    let (name_focused, relay_focused, code_focused) = (
        focused(&fields.name),
        focused(&fields.relay),
        focused(&fields.code),
    );
    let off = shown.me.is_none();
    let (status, fault) = shown.status();
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(look::gap::SM))
        .py(px(look::gap::SM))
        .px(px(look::GUTTER))
        .child(head("THIS DEVICE", palette))
        .child(join::field(
            &fields.name.input,
            keyboard(Field::Name),
            "account/sync/name",
            "Name",
            false,
            name_focused,
            false,
            palette,
        ))
        .child(join::field(
            &fields.relay.input,
            keyboard(Field::Relay),
            "account/sync/relay",
            "Relay",
            true,
            relay_focused,
            false,
            palette,
        ))
        .child(said(RELAY_HINT, false, palette))
        .child(said(status, fault, palette))
        .children((shown.not_sent().into_iter()).map(|missed| said(missed, true, palette)))
        .child(head("DEVICES", palette));
    for card in &shown.members {
        let mine = shown.me.as_ref() == Some(&card.device);
        let listed = SyncShown::listed(&card.name).to_owned();
        let removed = card.device.clone();
        let remove = (!mine).then(|| {
            look::text(look::BODY, FontWeight::NORMAL, palette.danger())
                .id(SharedString::from(format!(
                    "account/sync/remove/{}",
                    card.device.0
                )))
                .control(Role::Button, format!("Remove {listed}"))
                .min_h(px(look::HIT))
                .flex()
                .items_center()
                .on_click(cx.listener(move |root, _, _, cx| {
                    let sync = root.shared.common.device_sync.clone();
                    sync.update(cx, |sync, cx| sync.remove(&removed, cx));
                }))
                .child("Remove")
        });
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(look::gap::SM))
                .py(px(look::gap::XS))
                .border_b_1()
                .border_color(palette.border())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            look::text(look::BODY, FontWeight::NORMAL, palette.foreground())
                                .truncate()
                                .child(listed),
                        )
                        .when(mine, |row| row.child(said("This device", false, palette))),
                )
                .children(remove),
        );
    }
    let approve_button = join::button(
        "account/sync/approve",
        "Approve".to_owned(),
        join::Kind::Primary,
        None,
        false,
        palette,
    )
    .when(off, |button| button.opacity(0.3))
    .when(!off, |button| {
        button.on_click(cx.listener(|root, _, _, cx| approve(root, cx)))
    });
    body = body
        .child(head("ADD A DEVICE", palette))
        .child(join::field(
            &fields.code.input,
            keyboard(Field::Code),
            "account/sync/code",
            "A new device's code",
            true,
            code_focused,
            fields.refused.is_some(),
            palette,
        ))
        .children(fields.refused.map(|refused| {
            look::text(look::CAPTION, FontWeight::NORMAL, palette.danger())
                .id("account/sync/refused")
                .control(Role::Alert, refused)
                .child(refused)
        }))
        .child(div().flex().child(approve_button))
        .child(head("JOIN YOUR OTHER DEVICES", palette));
    match shown.asking.clone() {
        Some(code) => {
            let copied = code.clone();
            body.child(said(
                "Approve this code on a device that already syncs. Its settings then replace this phone's.",
                false,
                palette,
            ))
            .child(
                look::text(look::SECONDARY, FontWeight::NORMAL, palette.foreground())
                    .font_family(ducktape_host::fonts::FAMILY_MONO)
                    .truncate()
                    .p(px(look::gap::SM))
                    .border_1()
                    .border_color(palette.border())
                    .child(code),
            )
            .child(
                div()
                    .flex()
                    .gap(px(look::gap::SM))
                    .child(
                        join::button(
                            "account/sync/copy",
                            "Copy".to_owned(),
                            join::Kind::Small,
                            None,
                            false,
                            palette,
                        )
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                        }),
                    )
                    .child(
                        join::button(
                            "account/sync/stop",
                            "Stop".to_owned(),
                            join::Kind::Small,
                            None,
                            false,
                            palette,
                        )
                        .on_click(cx.listener(|root, _, _, cx| {
                            let sync = root.shared.common.device_sync.clone();
                            sync.update(cx, |sync, cx| sync.stop_asking(cx));
                        })),
                    ),
            )
        }
        None => {
            let name = shown.name.clone();
            let show = join::button(
                "account/sync/show",
                "Show this device's code".to_owned(),
                join::Kind::Small,
                None,
                false,
                palette,
            )
            .when(off, |button| button.opacity(0.3))
            .when(!off, |button| {
                button.on_click(cx.listener(move |root, _, _, cx| {
                    let sync = root.shared.common.device_sync.clone();
                    let name = name.clone();
                    sync.update(cx, |sync, cx| sync.ask(name, cx));
                }))
            });
            body.child(div().flex().child(show)).child(said(
                "Approve the code on a device that already syncs.",
                false,
                palette,
            ))
        }
    }
}

fn head(words: &'static str, palette: Palette) -> Div {
    look::text(look::CAPTION, FontWeight::SEMIBOLD, palette.muted())
        .pt(px(look::gap::SM))
        .child(words)
}

fn said(words: impl Into<SharedString>, fault: bool, palette: Palette) -> Div {
    let tone = match fault {
        true => palette.danger(),
        false => palette.muted(),
    };
    look::text(look::CAPTION, FontWeight::NORMAL, tone).child(words.into())
}
