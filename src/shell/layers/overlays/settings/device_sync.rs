//! Settings › Device sync: this device's name and relay, the devices it is paired with, and both
//! halves of pairing, a new device's code approved here or this device's code shown.
use super::super::super::fields::{NativeInput, TextField};
use super::super::OverlayLayer;
use super::setting;
use crate::shell::ink::{self, Ink, mono, sans};
use ducktape_host::backend::device_sync::DEFAULT_RELAY;
use ducktape_host::session::{DeviceSync, SyncShown};
use gpui_kit::*;

const RELAY_HINT: &str = "Your settings travel through this relay, encrypted with age for your devices alone. It holds each message only until the device it is for takes it. Anyone can run one.";

pub(in crate::shell) struct Fields {
    name: NativeInput,
    relay: NativeInput,
    code: NativeInput,
    refused: Option<&'static str>,
    seen: (String, String),
    approved: bool,
    _heard: Subscription,
}

impl Fields {
    pub(in crate::shell) fn new(
        sync: &Entity<DeviceSync>,
        window: &mut Window,
        cx: &mut Context<OverlayLayer>,
    ) -> Self {
        let name = NativeInput::new(
            "This device",
            false,
            |_: &mut OverlayLayer, _, _| {},
            |this: &mut OverlayLayer, cx| this.sync_moved(cx),
            window,
            cx,
        );
        let relay = NativeInput::new(
            DEFAULT_RELAY,
            false,
            |_: &mut OverlayLayer, _, _| {},
            |this: &mut OverlayLayer, cx| this.sync_moved(cx),
            window,
            cx,
        );
        let code = NativeInput::new(
            "ducktape-sync:…",
            false,
            |this: &mut OverlayLayer, _, _| this.sync.refused = None,
            |this: &mut OverlayLayer, cx| this.sync_approve(cx),
            window,
            cx,
        );
        let _heard = cx.observe_in(sync, window, |this, sync, window, cx| {
            this.sync.heard(&sync, window, cx)
        });
        let mut fields = Self {
            name,
            relay,
            code,
            refused: None,
            seen: Default::default(),
            approved: false,
            _heard,
        };
        fields.heard(sync, window, cx);
        fields
    }

    fn heard(&mut self, sync: &Entity<DeviceSync>, window: &mut Window, cx: &mut App) {
        let shown = sync.read(cx).get();
        let seen = (shown.name.clone(), shown.relay.clone());
        if seen.0 != self.seen.0 {
            self.name.set(seen.0.clone(), window, cx);
        }
        if seen.1 != self.seen.1 {
            self.relay.set(seen.1.clone(), window, cx);
        }
        self.seen = seen;
        if std::mem::take(&mut self.approved) {
            self.code.wipe(window, cx);
        }
    }
}

impl OverlayLayer {
    fn sync_moved(&mut self, cx: &mut Context<Self>) {
        let name = self.sync.name.state.read(cx).value().trim().to_owned();
        let relay = DeviceSync::relay_typed(self.sync.relay.state.read(cx).value().as_ref());
        let sync = self.app.common.device_sync.clone();
        sync.update(cx, |sync, cx| sync.move_to(name, relay, cx));
    }

    fn sync_approve(&mut self, cx: &mut Context<Self>) {
        let code = self.sync.code.state.read(cx).value().trim().to_owned();
        let sync = self.app.common.device_sync.clone();
        match sync.update(cx, |sync, cx| sync.approve(&code, cx)) {
            true => self.sync.approved = true,
            false => self.sync.refused = Some(DeviceSync::NOT_A_CODE),
        }
        cx.notify();
    }

    pub(super) fn device_sync_page(
        &mut self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let Some(shown) = self.states(cx).map(|states| states.device_sync) else {
            return Vec::new();
        };
        let ink = *ink;
        let sync = self.app.common.device_sync.clone();
        let off = shown.me.is_none();
        let (status, fault) = shown.status();
        let name = boxed(
            &self.sync.name,
            "settings/sync/name",
            "Name",
            None,
            false,
            window,
            cx,
            &ink,
        );
        let relay = boxed(
            &self.sync.relay,
            "settings/sync/relay",
            "Relay",
            None,
            true,
            window,
            cx,
            &ink,
        );
        let mut rows = vec![
            head("THIS DEVICE", &ink),
            setting(
                "Name",
                "How your other devices list this one.",
                div().w(px(220.)).child(name),
                &ink,
            ),
            setting("Relay", RELAY_HINT, div().w(px(420.)).child(relay), &ink),
            ink::note("settings/sync/status", status, tone(fault, &ink)).py(px(12.)),
        ];
        rows.extend(
            shown
                .not_sent()
                .into_iter()
                .enumerate()
                .map(|(at, missed)| {
                    let id = SharedString::from(format!("settings/sync/not-sent/{at}"));
                    ink::note(id, missed, ink.danger).pb(px(12.))
                }),
        );
        rows.push(head("DEVICES", &ink));
        for card in &shown.members {
            let mine = shown.me.as_ref() == Some(&card.device);
            let remove = (!mine).then(|| {
                let (sync, removed) = (sync.clone(), card.device.clone());
                ink::button(
                    SharedString::from(format!("settings/sync/remove/{}", card.device.0)),
                    "Remove",
                    ink::Kind::Small,
                    move |cx: &mut App| sync.update(cx, |sync, cx| sync.remove(&removed, cx)),
                    false,
                    &ink,
                )
            });
            rows.push(member(&card.name, mine, remove, &ink));
        }
        rows.push(head("ADD A DEVICE", &ink));
        rows.push(self.add_a_device(off, &ink, window, cx));
        rows.push(head("JOIN YOUR OTHER DEVICES", &ink));
        rows.push(join(&shown, &sync, off, &ink));
        rows
    }

    fn add_a_device(&self, off: bool, ink: &Ink, window: &Window, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let refused = self.sync.refused;
        let code = boxed(
            &self.sync.code,
            "settings/sync/code",
            "A new device's code",
            refused,
            true,
            window,
            cx,
            ink,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .py(px(12.))
            .child(hint(
                "On the new device, open Device sync and choose Show this device's code, then paste the code here.",
                ink,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(div().flex_1().min_w_0().child(code))
                    .child(ink::button(
                        "settings/sync/approve",
                        "Approve",
                        ink::Kind::Small,
                        move |cx: &mut App| this.update(cx, |this, cx| this.sync_approve(cx)),
                        off,
                        ink,
                    )),
            )
            .children(refused.map(|said| ink::alert("settings/sync/refused", said.to_owned(), ink)))
    }
}

#[allow(clippy::too_many_arguments, reason = "one field of the page")]
fn boxed(
    input: &NativeInput,
    key: &'static str,
    label: &'static str,
    refused: Option<&'static str>,
    mono_face: bool,
    window: &Window,
    cx: &App,
    ink: &Ink,
) -> Div {
    let field = input.input(
        key,
        TextField {
            label: label.into(),
            private: false,
            error: refused.map(str::to_owned),
            size: 13.,
        },
        cx,
    );
    let border = match refused {
        Some(_) => ink.danger,
        None => ink.field,
    };
    let boxed = ink::field_box(field, input.focused(window, cx), border, 32., ink);
    match mono_face {
        true => boxed.font_family(crate::shell::theme::FAMILY_MONO),
        false => boxed,
    }
}

fn join(shown: &SyncShown, sync: &Entity<DeviceSync>, off: bool, ink: &Ink) -> Div {
    match shown.asking.clone() {
        Some(code) => {
            let (copied, stopped) = (code.clone(), sync.clone());
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .py(px(12.))
                .child(hint(
                    "Approve this code on a device that already syncs. Its settings then replace this device's.",
                    ink,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            mono(400, 12.)
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .p(px(12.))
                                .border_1()
                                .border_color(ink.line)
                                .bg(ink.surface)
                                .text_color(ink.ink)
                                .child(code),
                        )
                        .child(ink::button(
                            "settings/sync/copy",
                            "Copy",
                            ink::Kind::Small,
                            move |cx: &mut App| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                            },
                            false,
                            ink,
                        ))
                        .child(ink::button(
                            "settings/sync/stop",
                            "Stop",
                            ink::Kind::Small,
                            move |cx: &mut App| stopped.update(cx, |sync, cx| sync.stop_asking(cx)),
                            false,
                            ink,
                        )),
                )
        }
        None => {
            let (asked, name) = (sync.clone(), shown.name.clone());
            div()
                .flex()
                .items_center()
                .gap(px(24.))
                .py(px(12.))
                .child(
                    hint(
                        "A new device shows a code that a device already syncing approves.",
                        ink,
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(ink::button(
                    "settings/sync/show",
                    "Show this device's code",
                    ink::Kind::Small,
                    move |cx: &mut App| asked.update(cx, |sync, cx| sync.ask(name.clone(), cx)),
                    off,
                    ink,
                ))
        }
    }
}

fn member(name: &str, mine: bool, remove: Option<AnyElement>, ink: &Ink) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(24.))
        .py(px(10.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    sans(500, 14.)
                        .truncate()
                        .child(SyncShown::listed(name).to_owned()),
                )
                .children(mine.then(|| sans(400, 12.).text_color(ink.muted).child("This device"))),
        )
        .children(remove)
}

fn head(words: &'static str, ink: &Ink) -> Div {
    sans(600, 11.)
        .text_color(ink.muted)
        .pt(px(24.))
        .pb(px(4.))
        .child(words)
}

fn hint(words: &'static str, ink: &Ink) -> Div {
    sans(400, 13.)
        .line_height(px(13. * 1.5))
        .text_color(ink.muted)
        .child(words)
}

fn tone(fault: bool, ink: &Ink) -> Hsla {
    match fault {
        true => ink.danger,
        false => ink.muted,
    }
}
