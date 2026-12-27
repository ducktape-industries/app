//! Settings › Shortcuts: every shortcut of the app by what it is about, with the keys it is heard
//! by, and at the end the keys no shortcut can take. A press on one listens for its new keys, in
//! this window alone, until they are pressed, Esc is, or the keys go elsewhere. Keys another
//! shortcut has are said to be its, and move here only once the person says so. What is offered,
//! refused and kept is the table's to say (`shortcuts`).
use super::{OverlayLayer, heading, kept, labelled, parted, subheading};
use crate::a11y::Control as _;
use crate::backend::Layout;
use crate::shell::ink::{self, Ink, mono, note, note_text, sans};
use crate::shell::shortcuts::{self, Does, Group, Held, Keyboard, Unfit};
use crate::shell::spoken;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::*;

const LISTENS: &str = "settings/shortcuts/listens";
const TALL: f32 = 36.;

/// Where a shortcut that listens stands: nothing pressed yet, or what was cannot be it, or is
/// another's.
#[derive(Clone, Debug, PartialEq)]
enum Stands {
    Listens,
    Unfit(Keystroke, Unfit),
    Taken {
        key: Keystroke,
        by: Does,
        /// It is the key the shortcut came with, asked for as that.
        goes_back: bool,
    },
}

pub(in crate::shell::layers::overlays) struct Listening {
    does: Does,
    stands: Stands,
    _hears: Subscription,
    _leaves: Subscription,
}

fn row_id(does: Does) -> SharedString {
    format!("settings/shortcuts/{}", does.word()).into()
}

fn quoted(name: Words, t: Tongue) -> Words {
    t.says(format!("“{name}”"), format!("‘{name}’"))
}

fn why(unfit: Unfit, press: &Keystroke, on: Keyboard, t: Tongue) -> Words {
    let key = on.says(press);
    let is_a_macs = matches!(on, Keyboard::Mac | Keyboard::MacPage);
    let held = match is_a_macs {
        true => t.says("⌘, ⌥ or ⌃", "⌘, ⌥, ⌃ 중 하나와"),
        false => t.says("Ctrl or Alt", "Ctrl이나 Alt와"),
    };
    match unfit {
        Unfit::Edits(edit) => {
            let edit = edit.said(t);
            t.says(
                format!("{key} is {edit} wherever you type, so it stays that."),
                format!("{key}: 글을 쓰는 모든 곳에서 {edit}에 쓰는 키라 바꿀 수 없습니다."),
            )
        }
        Unfit::Moves => t.says(
            format!("{key} alone moves and picks. Hold {held} with it."),
            format!("{key}: 이것만 누르면 옮겨 다니고 고르는 키입니다. {held} 함께 누르세요."),
        ),
        Unfit::Types => t.says(
            format!("{key} alone types. Hold {held} with it."),
            format!("{key}: 이것만 누르면 글자가 써집니다. {held} 함께 누르세요."),
        ),
        Unfit::Browsers => t.says(
            format!("The browser keeps {key} for itself."),
            format!("{key}: 브라우저가 쓰는 키라 여기까지 오지 않습니다."),
        ),
        Unfit::NoNumber => {
            let (gives, like) = (on.cap(&press.key), on.a_number());
            t.says(
                format!("This one goes by a number, and these keys give {gives}. Press keys like {like}."),
                format!("숫자로 고르는 단축키인데 누른 키는 {gives}입니다. {like}처럼 숫자와 함께 누르세요."),
            )
        }
        Unfit::NotFromOutside => t.says(
            format!("The system does not hand {key} over from another app. Try other keys."),
            format!(
                "{key}: 다른 앱에 있을 때는 시스템이 넘겨주지 않는 키입니다. 다른 키를 써 보세요."
            ),
        ),
    }
}

/// Whose the key is, and what they are left with once it moves.
fn taken(held: &Held, does: Does, key: &Keystroke, by: Does, t: Tongue) -> Words {
    let said = held.on.says_for(does, key);
    let whose = quoted(by.name().said(t), t);
    let left = held.left_to(by, does, key).join(", ");
    match left.is_empty() {
        true => t.says(
            format!("{said} is the key for {whose}. Moved here, that one is left with none."),
            format!("{said}: 지금 {whose}에 쓰는 키입니다. 옮기면 그쪽에는 키가 없어집니다."),
        ),
        false => t.says(
            format!("{said} is a key for {whose}. Moved here, that one keeps {left}."),
            format!("{said}: 지금 {whose}에 쓰는 키입니다. 옮겨도 그쪽에는 {left}이(가) 남습니다."),
        ),
    }
}

impl OverlayLayer {
    pub(super) fn shortcuts_page(&mut self, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(held) = cx.try_global::<Held>().cloned() else {
            return Vec::new();
        };
        let t = Tongue::of(cx);
        let layout = self.prefs.read(cx).get().layout_or_default();
        let headless = layout == Layout::Headless;
        let mut page = self.shortcuts_head(&held, ink, t, cx);
        for group in Group::EVERY {
            page.push(subheading(group.name().said(t), ink).pt(px(24.)));
            let own = group.holds().into_iter();
            let own = own.filter(|does| does.is_for(headless) & held.is_there(*does));
            for does in own {
                let listens = self.listening.as_ref().filter(|it| it.does == does);
                let stands = listens.map(|it| it.stands.clone());
                page.push(match stands {
                    Some(stands) => self.listening_row(does, stands, &held, ink, t, cx),
                    None => self.shortcut_row(does, &held, ink, t, cx),
                });
            }
            #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
            if headless & (group == Group::Search) {
                page.push(super::key_binder(ink, t));
            }
        }
        page.push(subheading(t.says("Always these", "바꿀 수 없는 키"), ink).pt(px(24.)));
        page.push(note(
            "settings/shortcuts/always",
            t.says(
                "Every app has them, so nothing else can take them.",
                "어느 앱에서나 같은 키라 다른 단축키로 쓸 수 없습니다.",
            ),
            ink.muted,
        ));
        let fixed = shortcuts::fixed(t, held.on).into_iter().enumerate();
        page.extend(fixed.map(|(nth, (what, keys))| {
            let id =
                |part: &str| SharedString::from(format!("settings/shortcuts/always/{nth}{part}"));
            line(ink)
                .child(labelled(sans(400, 14.).child(ink::words(id(""), what))))
                .child(
                    mono(400, 12.)
                        .text_color(ink.muted)
                        .child(ink::words(id("/keys"), keys)),
                )
        }));
        page
    }

    fn shortcuts_head(
        &self,
        held: &Held,
        ink: &Ink,
        t: Tongue,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let what = match held.on {
            Keyboard::Mac => t.says(
                "Press a shortcut, then the keys you want for it. They are the same on every Mac of yours.",
                "단축키를 누른 다음 원하는 키를 누르세요. 바꾼 키는 내가 쓰는 모든 Mac에 적용됩니다.",
            ),
            Keyboard::Linux => t.says(
                "Press a shortcut, then the keys you want for it. They are the same on every Linux computer of yours.",
                "단축키를 누른 다음 원하는 키를 누르세요. 바꾼 키는 내가 쓰는 모든 Linux 컴퓨터에 적용됩니다.",
            ),
            Keyboard::MacPage => t.says(
                "Press a shortcut, then the keys you want for it. They are the same in every browser you use on a Mac.",
                "단축키를 누른 다음 원하는 키를 누르세요. 바꾼 키는 내가 Mac에서 쓰는 모든 브라우저에 적용됩니다.",
            ),
            Keyboard::Page => t.says(
                "Press a shortcut, then the keys you want for it. They are the same in every browser you use, except on a Mac.",
                "단축키를 누른 다음 원하는 키를 누르세요. 바꾼 키는 Mac을 뺀 내 모든 브라우저에 적용됩니다.",
            ),
        };
        let back = held.all_back();
        let mut head = vec![
            heading(t.says("Shortcuts", "단축키"), ink),
            note("settings/shortcuts/about", what, ink.muted),
        ];
        if back.is_empty() {
            return head;
        }
        let layer = cx.entity().downgrade();
        let asks = move |asks: bool| {
            let layer = layer.clone();
            move |cx: &mut App| {
                let _ = layer.update(cx, |layer, cx| {
                    layer.asks_all_back = asks;
                    cx.notify();
                });
            }
        };
        let acts = div().flex().flex_wrap().items_center().gap(px(12.));
        head.push(match self.asks_all_back {
            false => acts.pt(px(12.)).child(ink::button(
                "settings/shortcuts/all-back",
                t.says("Reset all", "모두 처음대로"),
                ink::Kind::Small,
                asks(true),
                false,
                ink,
            )),
            true => {
                let layer = cx.entity().downgrade();
                let puts_back = move |cx: &mut App| {
                    let _ = layer.update(cx, |layer, cx| {
                        layer.asks_all_back = false;
                        shortcuts::keep(back.clone(), &layer.prefs, cx);
                        let said = Tongue::of(cx)
                            .says("Every shortcut is reset", "모두 처음대로 돌렸습니다");
                        spoken::say(said, cx);
                        cx.notify();
                    });
                };
                let asked = t.says(
                    "Every key you chose goes back to the one it came with.",
                    "내가 바꾼 키가 모두 처음 키로 돌아갑니다.",
                );
                let asked =
                    ink::alerting(note_text(ink.ink), "settings/shortcuts/all-asked", asked)
                        .min_w_0();
                acts.pt(px(12.))
                    .child(asked)
                    .child(ink::button(
                        "settings/shortcuts/all-back/yes",
                        t.says("Reset all", "모두 처음대로"),
                        ink::Kind::Small,
                        puts_back,
                        false,
                        ink,
                    ))
                    .child(ink::link_running(
                        "settings/shortcuts/all-back/no",
                        t.says("Cancel", "취소"),
                        asks(false),
                        true,
                        ink,
                    ))
            }
        });
        head
    }

    fn shortcut_row(
        &mut self,
        does: Does,
        held: &Held,
        ink: &Ink,
        t: Tongue,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = row_id(does);
        let keys = self.stop(&id, cx);
        let name = does.name().said(t);
        let labels = held.labels(does);
        let aloud = match held.aloud(does) {
            aloud if aloud.is_empty() => t.says("no key", "키 없음"),
            aloud => Words::as_is(aloud.join(", ")),
        };
        let about = does.about(held.on).map(|about| about.said(t));
        let change = t.says("Press to change it", "누르면 바꿉니다");
        let told = about.clone().into_iter().chain([change]);
        let hover = ink.surface;
        let press = div()
            .id(id.clone())
            .absolute()
            .inset_0()
            .control(Role::Button, Words::joined([name.clone(), aloud], ", "))
            .aria_description(Words::joined(told, " "))
            .track_focus(&keys)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.listen(does, Stands::Listens, window, cx)
            }));
        let words = crate::a11y::said_otherwise(div())
            .flex()
            .flex_col()
            .child(sans(400, 14.).child(name.clone()))
            .children(about.map(|about| sans(400, 12.).text_color(ink.muted).child(about)));
        let was = match (held.is_chosen(does), held.lost(does)) {
            (true, None) => held
                .given_label(does)
                .map(|given| t.says(format!("{given} at first"), format!("처음에는 {given}"))),
            (_, Some((key, by))) => {
                let (key, by) = (held.on.says_for(does, &key), quoted(by.name().said(t), t));
                Some(t.says(format!("{key} is now {by}"), format!("{key}: 지금은 {by}")))
            }
            (false, None) => None,
        };
        let changed = held.is_chosen(does) | was.is_some();
        let back = changed.then(|| {
            let layer = cx.entity().downgrade();
            let goes_back = move |window: &mut Window, cx: &mut App| {
                let _ = layer.update(cx, |layer, cx| layer.goes_back(does, window, cx));
            };
            ink::link_in_window(
                SharedString::from(format!("{id}/back")),
                t.says("Reset", "처음대로"),
                t.says(format!("Reset {name}"), format!("{name}: 처음대로")),
                goes_back,
                ink,
            )
        });
        let caps = labels.into_iter().map(|label| cap(label, ink));
        let none = held.labels(does).is_empty().then(|| {
            crate::a11y::said_otherwise(sans(400, 13.))
                .text_color(ink.muted)
                .child(t.says("None", "없음"))
        });
        let was = was.map(|was| {
            sans(400, 12.)
                .min_w_0()
                .text_color(ink.muted)
                .child(ink::words(SharedString::from(format!("{id}/was")), was))
        });
        let ends = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .children(was)
            .children(back)
            .children(none)
            .children(caps);
        line(ink)
            .relative()
            .child(crate::a11y::keyboard(press, ink.ink))
            .child(labelled(div().child(words)))
            .child(kept(ends))
    }

    fn listening_row(
        &mut self,
        does: Does,
        stands: Stands,
        held: &Held,
        ink: &Ink,
        t: Tongue,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = does.name().said(t);
        let (pressed, said, is_refused) = match &stands {
            Stands::Listens => {
                let said = match does.counts() {
                    true => t.says(
                        format!("Press keys like {}. Esc stops.", held.on.a_number()),
                        format!(
                            "{}처럼 숫자와 함께 누르세요. Esc는 취소입니다.",
                            held.on.a_number()
                        ),
                    ),
                    false => t.says(
                        "Press the keys you want. Esc stops.",
                        "원하는 키를 누르세요. Esc는 취소입니다.",
                    ),
                };
                (None, said, false)
            }
            Stands::Unfit(key, unfit) => {
                let said = why(*unfit, key, held.on, t);
                (Some(held.on.says(key)), said, true)
            }
            Stands::Taken { key, by, .. } => {
                let said = taken(held, does, key, *by, t);
                (Some(held.on.says_for(does, key)), said, true)
            }
        };
        let waits = pressed.is_none();
        let field = div()
            .id(LISTENS)
            .control(
                Role::Button,
                t.says(format!("New keys for {name}"), format!("{name}: 새 키")),
            )
            .aria_description(t.says(
                "The next keys you press are it. Esc stops.",
                "다음에 누르는 키로 정합니다. Esc는 취소입니다.",
            ))
            .track_focus(&self.stop(LISTENS, cx))
            .min_w(px(150.))
            .h(px(ink::tall(30.)))
            .px(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .bg(ink.bg)
            .border(px(1.5))
            .border_color(match is_refused {
                true => ink.danger,
                false => ink.ink,
            })
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| this.stops_listening(window, cx)))
            .child(
                crate::a11y::said_otherwise(mono(400, 13.))
                    .text_color(match waits {
                        true => ink.muted,
                        false => ink.ink,
                    })
                    .child(match pressed {
                        Some(pressed) => Words::as_is(pressed),
                        None => t.says("Press keys…", "키를 누르세요…"),
                    }),
            );
        let layer = cx.entity().downgrade();
        let act = move |act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let layer = layer.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = layer.update(cx, |layer, cx| act(layer, window, cx));
            }
        };
        let has_keys = !held.labels(does).is_empty();
        let does_first = match stands {
            Stands::Taken { .. } => Some(ink::button_in_window(
                "settings/shortcuts/move",
                t.says("Move it here", "여기로 옮기기"),
                ink::Kind::Small,
                act(Self::takes_it),
                false,
                ink,
            )),
            _ => has_keys.then(|| {
                ink::link_in_window(
                    "settings/shortcuts/none",
                    t.says("No key", "키 없애기"),
                    t.says(format!("No key for {name}"), format!("{name}: 키 없애기")),
                    act(|layer, window, cx| layer.picks(Some(Vec::new()), window, cx)),
                    ink,
                )
            }),
        };
        let cancel = ink::link_in_window(
            "settings/shortcuts/cancel",
            t.says("Cancel", "취소"),
            t.says("Cancel", "취소"),
            act(Self::stops_listening),
            ink,
        );
        let said = match is_refused {
            true => ink::alerting(note_text(ink.danger), "settings/shortcuts/why", said)
                .into_any_element(),
            false => note("settings/shortcuts/how", said, ink.muted).into_any_element(),
        };
        let row = div()
            .id("settings/shortcuts/listening")
            .track_focus(&self.listens)
            .bg(ink.surface)
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                parted()
                    .child(labelled(
                        sans(400, 14.).child(ink::words("settings/shortcuts/what", name)),
                    ))
                    .child(kept(field)),
            )
            .child(
                parted()
                    .child(div().flex_1().min_w(px(180.)).child(said))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(14.))
                            .children(does_first)
                            .child(cancel),
                    ),
            );
        div().border_b_1().border_color(ink.line).child(row)
    }

    fn listen(&mut self, does: Does, stands: Stands, window: &mut Window, cx: &mut Context<Self>) {
        let (layer, here) = (cx.entity().downgrade(), window.window_handle());
        let hears = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == here {
                let _ = layer.update(cx, |layer, cx| layer.pressed(&event.keystroke, window, cx));
            }
        });
        let leaves = cx.on_focus_out(&self.listens, window, |this, _, _, cx| {
            this.listening = None;
            cx.notify();
        });
        self.listening = Some(Listening {
            does,
            stands,
            _hears: hears,
            _leaves: leaves,
        });
        self.stop(LISTENS, cx).focus(window, cx);
        cx.notify();
    }

    fn stops_listening(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(listened) = self.listening.take() {
            self.stop(&row_id(listened.does), cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Every press while a shortcut listens, before anything else hears it. Tab walks to what the
    /// row offers, whose own keys are its own.
    fn pressed(&mut self, press: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let at_the_keys = self.stop(LISTENS, cx).is_focused(window);
        let Some(listening) = self.listening.as_mut() else {
            return;
        };
        let is_alone = !press.modifiers.modified();
        if is_alone & (press.key == "escape") {
            cx.stop_propagation();
            return self.stops_listening(window, cx);
        }
        let holds_shift_at_most = is_alone | (press.modifiers == Modifiers::shift());
        let walks = holds_shift_at_most & (press.key == "tab");
        if walks | !at_the_keys {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        if press.is_modifier_key() {
            return;
        }
        let does = listening.does;
        let key = shortcuts::as_kept(does, press);
        let held = cx.global::<Held>();
        let unfit = shortcuts::unfit(does, &key, held.on);
        let holder = held.holder(does, &key);
        listening.stands = match (unfit, holder) {
            (Some(unfit), _) => Stands::Unfit(key, unfit),
            (None, Some(by)) => Stands::Taken {
                key,
                by,
                goes_back: false,
            },
            (None, None) => return self.picks(Some(vec![key]), window, cx),
        };
        cx.notify();
    }

    fn takes_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stands = self.listening.as_ref().map(|it| it.stands.clone());
        if let Some(Stands::Taken { key, goes_back, .. }) = stands {
            self.picks((!goes_back).then(|| vec![key]), window, cx);
        }
    }

    /// `keys` for the shortcut that listens, or those it came with.
    fn picks(&mut self, keys: Option<Vec<Keystroke>>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(does) = self.listening.as_ref().map(|it| it.does) {
            self.keeps(does, keys, cx);
        }
        self.stops_listening(window, cx);
    }

    fn goes_back(&mut self, does: Does, window: &mut Window, cx: &mut Context<Self>) {
        match cx.global::<Held>().given_away(does) {
            Some((key, by)) => {
                let stands = Stands::Taken {
                    key,
                    by,
                    goes_back: true,
                };
                self.listen(does, stands, window, cx)
            }
            None => {
                self.keeps(does, None, cx);
                self.stop(&row_id(does), cx).focus(window, cx);
            }
        }
    }

    fn keeps(&mut self, does: Does, keys: Option<Vec<Keystroke>>, cx: &mut Context<Self>) {
        let held = cx.global::<Held>();
        let t = Tongue::of(cx);
        let name = does.name().said(t);
        let now = match &keys {
            Some(keys) => keys.first().map(|key| held.on.aloud(does, key)),
            None => held.given_label(does),
        };
        let said = match now {
            Some(now) => Words::joined([name, Words::as_is(now)], ", "),
            None => t.says(format!("{name}, no key"), format!("{name}, 키 없음")),
        };
        let picks = held.pick(does, keys);
        shortcuts::keep(picks, &self.prefs, cx);
        spoken::say(said, cx);
        cx.notify();
    }
}

fn line(ink: &Ink) -> Div {
    parted()
        .min_h(px(ink::tall(TALL)))
        .py(px(5.))
        .border_b_1()
        .border_color(ink.line)
}

fn cap(label: String, ink: &Ink) -> Div {
    crate::a11y::said_otherwise(mono(400, 12.))
        .h(px(ink::tall(22.)))
        .px(px(7.))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .border_1()
        .border_color(ink.strong)
        .child(label)
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::super::tests::settings_window;
    use crate::shell::entities::{Entities, Prefs, SettingsPage};
    use crate::shell::layers::tests::{drawn, frame, named, natives, press};
    use crate::shell::panes_tests;
    use crate::shell::shortcuts::{Does, Held};
    use ducktape_host::locale::Tongue;
    use gpui_kit::{TestAppContext, VisualTestContext};

    fn page(app: &Entities, native: &mut VisualTestContext) -> VisualTestContext {
        settings_window(app, SettingsPage::Shortcuts, native).1
    }

    /// The row of `does`, by what it says: its name and the keys it has.
    fn row(does: Does, native: &mut VisualTestContext) -> String {
        native.update(|_, cx| {
            let name = does.name().said(Tongue::English);
            let keys = cx.global::<Held>().aloud(does);
            let keys = match keys.is_empty() {
                true => "no key".to_owned(),
                false => keys.join(", "),
            };
            format!("{name}, {keys}")
        })
    }

    fn presses(strokes: &str, native: &mut VisualTestContext) {
        for stroke in strokes.split(' ') {
            panes_tests::key(native, stroke);
        }
        native.run_until_parked();
        frame(native);
    }

    /// The key as `secondary-n` is told here.
    fn told(key: &str) -> String {
        match crate::shell::keys::mac() {
            true => format!("Command {key}"),
            false => format!("Ctrl {key}"),
        }
    }

    #[gpui_kit::test]
    fn the_keys_pressed_after_a_row_are_its_and_the_old_ones_are_not(cx: &mut TestAppContext) {
        let (app, _, view, mut desk) = panes_tests::console(cx);
        let count = |desk: &mut VisualTestContext| {
            desk.update(|_, cx| view.read(cx).layout(cx).panes.len())
        };
        let before = count(&mut desk);
        let mut native = page(&app, &mut desk);
        let as_it_came = row(Does::NewWindow, &mut native);
        assert_eq!(as_it_came, format!("New tab, {}, {}", told("T"), told("N")));
        press(&as_it_came, &mut native);
        assert!(named(&drawn(&mut native), "New keys for New tab"));
        presses("f9", &mut native);
        assert!(named(&drawn(&mut native), "New tab, F9"));

        for had in ["secondary-t", "secondary-n"] {
            panes_tests::key(&mut desk, had);
            assert_eq!(count(&mut desk), before, "{had} still opens one");
        }
        panes_tests::key(&mut desk, "f9");
        assert_eq!(count(&mut desk), before + 1, "its new key opens none");
        let again = Held::of(&Prefs::load(), false);
        assert_eq!(again.labels(Does::NewWindow), ["F9"], "gone with the app");

        press("Reset New tab", &mut native);
        assert!(named(&drawn(&mut native), &as_it_came));
        assert_eq!(Prefs::load().shortcuts, Default::default());
    }

    #[gpui_kit::test]
    fn a_key_another_shortcut_has_moves_only_once_asked_to(cx: &mut TestAppContext) {
        let (app, _, _, mut desk) = panes_tests::console(cx);
        let mut native = page(&app, &mut desk);
        let as_they_came = [Does::NewWindow, Does::CloseWindow].map(|does| row(does, &mut native));
        press(&as_they_came[0], &mut native);
        presses("secondary-w", &mut native);
        assert!(
            named(&drawn(&mut native), &as_they_came[1]),
            "moved unasked"
        );
        press("Cancel", &mut native);
        assert!(named(&drawn(&mut native), &as_they_came[0]));

        press(&as_they_came[0], &mut native);
        presses("secondary-w", &mut native);
        press("Move it here", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &format!("New tab, {}", told("W"))));
        assert!(named(&shown, "Close the tab, no key"));

        press("Reset Close the tab", &mut native);
        press("Move it here", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &as_they_came[1]));
        assert!(named(&shown, "New tab, no key"));

        press("Reset all", &mut native);
        assert!(named(&drawn(&mut native), "New tab, no key"), "unasked");
        press("Reset all", &mut native);
        let shown = drawn(&mut native);
        for row in &as_they_came {
            assert!(named(&shown, row), "{row}");
        }
        assert!(!named(&shown, "Reset all"), "there is nothing to reset");
    }

    /// Shift and ` as a platform hands it on.
    #[gpui_kit::test]
    fn a_key_with_shift_in_its_symbol_moves_and_comes_back_whole(cx: &mut TestAppContext) {
        let (app, _, _, mut desk) = panes_tests::console(cx);
        let mut native = page(&app, &mut desk);
        native.simulate_resize(gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(2400.)));
        let own = [Does::Search, Does::PreviousWindow].map(|does| row(does, &mut native));
        assert_eq!(own[1], format!("Previous window, {}", told("~")));
        press(&own[0], &mut native);
        presses("secondary-~", &mut native);
        press("Move it here", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &format!("Search, {}", told("~"))));
        assert!(named(&shown, "Previous window, no key"));

        press("Reset Previous window", &mut native);
        press("Move it here", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &own[1]));
        assert!(named(&shown, "Search, no key"));
    }

    /// In the narrowest place a window has, with the longest words a row can say.
    #[gpui_kit::test]
    fn a_narrow_page_is_read_without_scrolling_sideways(cx: &mut TestAppContext) {
        use crate::shell::shortcuts::Toward;
        use crate::ui::layout::{MIN_WIDTH, Side};
        let (app, _, _, mut desk) = panes_tests::console(cx);
        let mut native = page(&app, &mut desk);
        native.simulate_resize(gpui_kit::size(gpui_kit::px(MIN_WIDTH), gpui_kit::px(4000.)));
        let goes = row(Does::To(Toward::Go, Side::Right), &mut native);
        press(&goes, &mut native);
        presses("secondary-shift-enter", &mut native);
        press("Move it here", &mut native);
        press("Reset all", &mut native);
        let nodes = native.update(|window, cx| natives("shell", window, cx));
        let nodes = nodes.as_array().expect("what the page draws");
        let nodes = nodes.iter().filter(|node| {
            let id = node["id"].as_str().unwrap_or_default();
            id.starts_with("shell:settings/shortcuts/")
        });
        let ids: Vec<_> = nodes.clone().map(|node| node["id"].clone()).collect();
        for said in ["alone/was", "all-asked"] {
            let id = format!("shell:settings/shortcuts/{said}");
            assert!(ids.contains(&id.into()), "no {said} in {ids:?}");
        }
        for node in nodes {
            let right = node["bounds"][2].as_f64().unwrap_or(f64::MAX);
            assert!(right <= f64::from(MIN_WIDTH), "{node}");
        }
    }

    #[gpui_kit::test]
    fn what_can_be_no_shortcut_is_said_and_nothing_changes(cx: &mut TestAppContext) {
        let (app, _, _, mut desk) = panes_tests::console(cx);
        let mut native = page(&app, &mut desk);
        let as_it_came = row(Does::NewWindow, &mut native);
        press(&as_it_came, &mut native);
        for unfit in ["a", "secondary-c", "enter", "down"] {
            presses(unfit, &mut native);
            let listens = named(&drawn(&mut native), "New keys for New tab");
            assert!(listens, "{unfit} was taken, or ended it");
        }
        presses("escape", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &as_it_came));
        assert!(!named(&shown, "New keys for New tab"));

        press(&as_it_came, &mut native);
        press("No key for New tab", &mut native);
        assert!(named(&drawn(&mut native), "New tab, no key"));
        press("New tab, no key", &mut native);
        presses(&["tab"; 3].join(" "), &mut native);
        assert!(
            named(&drawn(&mut native), "New tab, no key"),
            "it listens on once the keys are elsewhere"
        );
    }
}
