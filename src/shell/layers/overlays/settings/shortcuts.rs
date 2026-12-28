//! Settings › Shortcuts: every shortcut of the app by what it is about, those of each view by whose
//! they are, with the keys each is heard by, and at the end the keys no shortcut can take. A press
//! on one listens for its new keys, in this window alone, until they are pressed, Esc is, or the
//! keys go elsewhere. Keys other shortcuts have are said to be theirs, and move here only once the
//! person says so. What is offered, refused and kept is the table's to say (`shortcuts`).
use super::{OverlayLayer, heading, kept, labelled, parted, subheading};
use crate::a11y::Control as _;
use crate::backend::Layout;
use crate::shell::entities::DialogShown;
use crate::shell::ink::{self, Ink, mono, note, note_text, sans};
use crate::shell::shortcuts::{self, Group, Held, Holder, Keyboard, Listed, One, Unfit, in_line};
use crate::shell::spoken;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::shortcuts::{Heard, pressed};
use gpui_kit::*;
use std::rc::Rc;
use view_wire::gpui::Keystroke;

const LISTENS: &str = "settings/shortcuts/listens";
const TALL: f32 = 36.;

/// Where a shortcut that listens stands: nothing pressed yet, or what was cannot be it, or is
/// others'.
#[derive(Clone, Debug, PartialEq)]
enum Stands {
    Listens,
    Unfit(Keystroke, Unfit),
    Taken {
        keys: Vec<Keystroke>,
        by: Vec<Holder>,
        goes_back: bool,
    },
}

pub(in crate::shell::layers::overlays) struct Listening {
    one: One,
    stands: Stands,
    _hears: Subscription,
    _leaves: Subscription,
}

fn row_id(one: &One) -> SharedString {
    format!("settings/shortcuts/{}", one.word()).into()
}

fn quoted(name: Words, t: Tongue) -> Words {
    t.says(format!("“{name}”"), format!("‘{name}’"))
}

fn why(unfit: Unfit, press: &Keystroke, on: Keyboard, t: Tongue) -> Words {
    let key = on.says(press);
    let held = match on.is_a_macs() {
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

fn taken(listed: &Listed, one: &One, by: &[Holder], cx: &App) -> Words {
    let (held, t) = (&listed.held, Tongue::of(cx));
    let keeps_any = by.iter().any(|holder| !holder.left.is_empty());
    let which = match keeps_any {
        true => "a key",
        false => "the key",
    };
    let has = uses(listed, one, by, cx).into_iter().map(|(key, names)| {
        t.says(
            format!("{key} is {which} for {}.", in_line(&names, " and ")),
            format!("{key}: 지금 {}에 쓰는 키입니다.", in_line(&names, ", ")),
        )
    });
    let left = match (by, keeps_any) {
        ([_], false) => t.says(
            "Moved here, that one is left with none.",
            "옮기면 그쪽에는 키가 없어집니다.",
        ),
        (_, false) => t.says(
            "Moved here, they are left with none.",
            "옮기면 모두 키가 없어집니다.",
        ),
        ([only], true) => {
            let left = held.said(&only.one, &only.left);
            t.says(
                format!("Moved here, that one keeps {left}."),
                format!("옮겨도 그쪽에는 {left}이(가) 남습니다."),
            )
        }
        (_, true) => {
            let each = by.iter().map(|holder| {
                let whose = whose(listed, one, &holder.one, cx);
                let left = held.said(&holder.one, &holder.left);
                let left = match left.is_empty() {
                    true => t.says(
                        format!("{whose} is left with none"),
                        format!("{whose} 없음"),
                    ),
                    false => t.says(format!("{whose} keeps {left}"), format!("{whose} {left}")),
                };
                left.to_string()
            });
            let each: Vec<String> = each.collect();
            t.says(
                format!("Moved here, {}.", in_line(&each, " and ")),
                format!("옮긴 뒤에 남는 키: {}.", in_line(&each, ", ")),
            )
        }
    };
    Words::joined(has.chain([left]), " ")
}

fn uses(listed: &Listed, one: &One, by: &[Holder], cx: &App) -> Vec<(String, Vec<String>)> {
    let mut uses: Vec<(String, Vec<String>)> = Vec::new();
    for holder in by {
        let whose = whose(listed, one, &holder.one, cx).to_string();
        for key in &holder.has {
            let key = listed.held.on.says_for(&holder.one, key);
            match uses.iter_mut().find(|(its, _)| *its == key) {
                Some((_, names)) => names.push(whose.clone()),
                None => uses.push((key, vec![whose.clone()])),
            }
        }
    }
    uses
}

fn whose(listed: &Listed, one: &One, by: &One, cx: &App) -> Words {
    let t = Tongue::of(cx);
    let program = |one: &One| match one {
        One::App(_) => None,
        One::View(heard) => heard.program.clone(),
    };
    let name = quoted(by.name(cx), t);
    match program(by).filter(|its| program(one).as_ref() != Some(its)) {
        Some(program) => {
            let view = listed.name_of(&program);
            t.says(format!("{name} in {view}"), format!("{view}의 {name}"))
        }
        None => name,
    }
}

impl OverlayLayer {
    fn listed(&self, cx: &App) -> Option<Rc<Listed>> {
        match self.states(cx)?.shown {
            DialogShown::Shortcuts(listed) => listed,
            _ => None,
        }
    }

    pub(super) fn shortcuts_page(&mut self, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(listed) = self.listed(cx) else {
            return Vec::new();
        };
        let held = &listed.held;
        let t = Tongue::of(cx);
        let layout = self.prefs.read(cx).get().layout_or_default();
        let headless = layout == Layout::Headless;
        let mut page = self.shortcuts_head(held, ink, t, cx);
        for group in Group::EVERY {
            page.push(subheading(group.name().said(t), ink).pt(px(24.)));
            let own = group.holds().into_iter();
            let own = own.filter(|does| does.is_for(headless) & held.is_there(*does));
            let finds = match group {
                Group::Search => listed.finds(),
                _ => Vec::new(),
            };
            for one in own.map(One::App).chain(finds) {
                page.push(self.row(&one, &listed, ink, cx));
            }
            #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
            if headless & (group == Group::Search) {
                page.push(super::key_binder(ink, t));
            }
        }
        page.extend(self.views_groups(&listed, ink, cx));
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

    fn views_groups(&mut self, listed: &Rc<Listed>, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let t = Tongue::of(cx);
        let mut groups = Vec::new();
        let writing = listed.writes();
        if !writing.is_empty() {
            groups.push(subheading(t.says("Writing", "글쓰기"), ink).pt(px(24.)));
            groups.push(note(
                "settings/shortcuts/writing",
                t.says(
                    "Heard while you write, in messages and pages.",
                    "메시지나 페이지에 글을 쓰는 동안 씁니다.",
                ),
                ink.muted,
            ));
            groups.extend(writing.iter().map(|one| self.row(one, listed, ink, cx)));
        }
        for view in &listed.views {
            let own = Heard::own_of(view.program, &view.shortcuts).map(One::View);
            let own: Vec<One> = own.collect();
            if own.is_empty() {
                continue;
            }
            let name = Words::as_is(view.name.clone());
            let of = SharedString::from(format!("settings/shortcuts/of/{}", view.program));
            let named = div().id(of).child(subheading(name, ink).pt(px(24.)));
            groups.push(div().child(named));
            groups.extend(own.iter().map(|one| self.row(one, listed, ink, cx)));
        }
        groups
    }

    fn row(&mut self, one: &One, listed: &Listed, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let listens = self.listening.as_ref().filter(|it| it.one == *one);
        match listens.map(|it| it.stands.clone()) {
            Some(stands) => self.listening_row(one, stands, listed, ink, cx),
            None => self.shortcut_row(one, listed, ink, cx),
        }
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
        let mut head = vec![
            heading(t.says("Shortcuts", "단축키"), ink),
            note("settings/shortcuts/about", what, ink.muted),
        ];
        let differs = shortcuts::any_changed(held, self.prefs.read(cx).get());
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
        head.push(match self.asks_all_back & differs {
            false => acts.pt(px(12.)).child(ink::button(
                "settings/shortcuts/all-back",
                t.says("Reset all", "모두 처음대로"),
                ink::Kind::Small,
                asks(true),
                !differs,
                ink,
            )),
            true => {
                let (layer, held) = (cx.entity().downgrade(), held.clone());
                let puts_back = move |cx: &mut App| {
                    let _ = layer.update(cx, |layer, cx| {
                        layer.asks_all_back = false;
                        shortcuts::put_all_back(&held, &layer.prefs, cx);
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
        one: &One,
        listed: &Listed,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let (held, t) = (&listed.held, Tongue::of(cx));
        let id = row_id(one);
        let keys = self.stop(&id, cx);
        let name = one.name(cx);
        let labels = held.labels(one);
        let aloud = match held.aloud(one) {
            aloud if aloud.is_empty() => t.says("no key", "키 없음"),
            aloud => Words::as_is(aloud.join(", ")),
        };
        let about = listed.about(one, cx);
        let change = t.says("Press to change it", "누르면 바꿉니다");
        let told = about.clone().into_iter().chain([change]);
        let hover = ink.surface;
        let listens = one.clone();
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
                this.listen(&listens, Stands::Listens, window, cx)
            }));
        let words = crate::a11y::said_otherwise(div())
            .flex()
            .flex_col()
            .child(sans(400, 14.).child(name.clone()))
            .children(about.map(|about| sans(400, 12.).text_color(ink.muted).child(about)));
        let lost = held.lost(one);
        let was = match (held.is_chosen(one), lost.is_empty()) {
            (true, true) => held
                .given_label(one)
                .map(|given| t.says(format!("{given} at first"), format!("처음에는 {given}"))),
            (_, false) => {
                let now = uses(listed, one, &lost, cx)
                    .into_iter()
                    .map(|(key, names)| {
                        t.says(
                            format!("{key} is now {}", in_line(&names, " and ")),
                            format!("{key}: 지금은 {}", in_line(&names, ", ")),
                        )
                    });
                Some(Words::joined(now, ", "))
            }
            (false, true) => None,
        };
        let changed = held.is_chosen(one) | was.is_some();
        let back = changed.then(|| {
            let (layer, one) = (cx.entity().downgrade(), one.clone());
            let goes_back = move |window: &mut Window, cx: &mut App| {
                let _ = layer.update(cx, |layer, cx| layer.goes_back(&one, window, cx));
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
        let none = held.labels(one).is_empty().then(|| {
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
        one: &One,
        stands: Stands,
        listed: &Listed,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let (held, t) = (&listed.held, Tongue::of(cx));
        let name = one.name(cx);
        let (pressed, said, is_refused) = match &stands {
            Stands::Listens => {
                let said = match one.counts() {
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
            Stands::Taken { keys, by, .. } => {
                let said = taken(listed, one, by, cx);
                (Some(held.said(one, keys)), said, true)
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
            .on_click(cx.listener(|this, _, window, cx| this.listens_anew(window, cx)))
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
        let has_keys = !held.labels(one).is_empty();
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

    fn listen(&mut self, one: &One, stands: Stands, window: &mut Window, cx: &mut Context<Self>) {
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
            one: one.clone(),
            stands,
            _hears: hears,
            _leaves: leaves,
        });
        self.stop(LISTENS, cx).focus(window, cx);
        cx.notify();
    }

    /// The field pressed while it listens: whatever was pressed before, it waits for keys again.
    fn listens_anew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(listening) = self.listening.as_mut() {
            listening.stands = Stands::Listens;
        }
        self.stop(LISTENS, cx).focus(window, cx);
        cx.notify();
    }

    fn stops_listening(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(listened) = self.listening.take() {
            self.stop(&row_id(&listened.one), cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Every press while a shortcut listens, before anything else hears it. Tab walks to what the
    /// row offers, whose own keys are its own.
    fn pressed(
        &mut self,
        press: &gpui_kit::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at_the_keys = self.stop(LISTENS, cx).is_focused(window);
        let listed = self.listed(cx);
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
        let Some(listed) = listed else {
            return;
        };
        let one = &listening.one;
        let key = shortcuts::as_kept(one, &pressed(press));
        let unfit = shortcuts::unfit(one, &key, &listed.held);
        let by = listed.held.holders(one, std::slice::from_ref(&key));
        listening.stands = match unfit {
            Some(unfit) => Stands::Unfit(key, unfit),
            None if by.is_empty() => return self.picks(Some(vec![key]), window, cx),
            None => Stands::Taken {
                keys: vec![key],
                by,
                goes_back: false,
            },
        };
        cx.notify();
    }

    fn takes_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stands = self.listening.as_ref().map(|it| it.stands.clone());
        if let Some(Stands::Taken {
            keys, goes_back, ..
        }) = stands
        {
            self.picks((!goes_back).then_some(keys), window, cx);
        }
    }

    /// `keys` for the shortcut that listens, or those it came with.
    fn picks(&mut self, keys: Option<Vec<Keystroke>>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(one) = self.listening.as_ref().map(|it| it.one.clone()) {
            self.keeps(&one, keys, cx);
        }
        self.stops_listening(window, cx);
    }

    fn goes_back(&mut self, one: &One, window: &mut Window, cx: &mut Context<Self>) {
        let Some(listed) = self.listed(cx) else {
            return;
        };
        let keys = listed.held.given(one).to_vec();
        let by = listed.held.holders(one, &keys);
        if by.is_empty() {
            self.keeps(one, None, cx);
            return self.stop(&row_id(one), cx).focus(window, cx);
        }
        let stands = Stands::Taken {
            keys,
            by,
            goes_back: true,
        };
        self.listen(one, stands, window, cx)
    }

    fn keeps(&mut self, one: &One, keys: Option<Vec<Keystroke>>, cx: &mut Context<Self>) {
        let Some(listed) = self.listed(cx) else {
            return;
        };
        let (held, t) = (&listed.held, Tongue::of(cx));
        let name = one.name(cx);
        let now = match &keys {
            Some(keys) => keys.first().map(|key| held.on.aloud(one, key)),
            None => held.given_label(one),
        };
        let said = match now {
            Some(now) => Words::joined([name, Words::as_is(now)], ", "),
            None => t.says(format!("{name}, no key"), format!("{name}, 키 없음")),
        };
        let picks = held.pick(one, keys);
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
    use crate::shell::shortcuts::{self, Does, Held};
    use ducktape_host::locale::Tongue;
    use ducktape_host::shortcuts::Chosen;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use view_wire::shortcuts::{Act, Declared, Which};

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
    fn told_as(key: &str) -> String {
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
        let both = [told_as("T"), told_as("N")].join(", ");
        assert_eq!(as_it_came, format!("New tab, {both}"));
        press(&as_it_came, &mut native);
        press("New keys for New tab", &mut native);
        assert!(
            named(&drawn(&mut native), "New keys for New tab"),
            "pressed again, it heard no more keys"
        );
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
        let stands_at = |name: &str, native: &mut VisualTestContext| {
            let shown = drawn(native);
            let is_the_row = |role: &str, shown: &str| role == "Button" && shown == name;
            let row = shown
                .iter()
                .find(|(role, shown, _)| is_the_row(role, shown));
            row.unwrap_or_else(|| panic!("no {name} in {shown:?}")).2[1]
        };
        let stood_at = stands_at(&as_they_came[0], &mut native);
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
        let moved = format!("New tab, {}", told_as("W"));
        assert!(named(&shown, &moved));
        assert!(named(&shown, "Close the tab, no key"));
        assert_eq!(
            stands_at(&moved, &mut native),
            stood_at,
            "the way back pushed the list down"
        );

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
        press("Reset all", &mut native);
        assert!(
            !named(&drawn(&mut native), "Cancel"),
            "there is nothing to reset"
        );
    }

    /// Shift and ` as a platform hands it on.
    #[gpui_kit::test]
    fn a_key_with_shift_in_its_symbol_moves_and_comes_back_whole(cx: &mut TestAppContext) {
        let (app, _, _, mut desk) = panes_tests::console(cx);
        let mut native = page(&app, &mut desk);
        native.simulate_resize(gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(2400.)));
        let own = [Does::Search, Does::PreviousWindow].map(|does| row(does, &mut native));
        assert_eq!(own[1], format!("Previous window, {}", told_as("~")));
        press(&own[0], &mut native);
        presses("secondary-~", &mut native);
        press("Move it here", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &format!("Search, {}", told_as("~"))));
        assert!(named(&shown, "Previous window, no key"));

        press("Reset Previous window", &mut native);
        press("Move it here", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &own[1]));
        assert!(named(&shown, "Search, no key"));
    }

    fn beside_two_views(app: &Entities, desk: &mut VisualTestContext) -> VisualTestContext {
        const VIEWS: [(&str, &str); 2] = [
            ("ducktape-industries/draws", "Draws"),
            ("ducktape-industries/notes", "Notes"),
        ];
        let own = |id: &str, name: &str, key: &str, typing: bool| Declared {
            which: Which::Own(id.to_owned()),
            names: vec![("en".to_owned(), name.to_owned())],
            part: None,
            keys: vec![key.to_owned()],
            mac: None,
            typing: Some(typing),
        };
        for (program, name) in VIEWS {
            let shortcuts = vec![
                Declared::of_act(Act::Bold),
                own("pen", "Pen", "d", false),
                own("link", "Link", "secondary-k", true),
            ];
            crate::runtime::seat_hearing_for_test(&app.net.network, program, name, shortcuts);
        }
        let roster = crate::runtime::Roster::listing(&VIEWS.map(|(program, _)| program));
        (app.rail).update(desk, |rail, cx| rail.read_off(roster, cx));
        let native = page(app, desk);
        native.simulate_resize(gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(4000.)));
        native
    }

    #[gpui_kit::test]
    fn a_views_shortcut_is_changed_as_the_apps_are_and_the_view_is_told(cx: &mut TestAppContext) {
        let (app, _, _, mut desk) = panes_tests::console(cx);
        let mut native = beside_two_views(&app, &mut desk);
        let told = |native: &mut VisualTestContext| {
            let keys = native.update(|_, cx| cx.global::<Chosen>().keys.clone());
            keys.into_iter().collect::<Vec<_>>()
        };
        let bold = format!("Bold, {}", told_as("B"));
        assert!(named(&drawn(&mut native), &bold));
        press("Pen, D", &mut native);
        presses("x", &mut native);
        assert!(named(&drawn(&mut native), "Pen, X"));
        let pen = "ducktape-industries/draws/pen".to_owned();
        assert_eq!(told(&mut native), [(pen, vec!["x".to_owned()])]);

        press(&bold, &mut native);
        presses("x", &mut native);
        assert!(named(&drawn(&mut native), "New keys for Bold"), "it types");
        press("Cancel", &mut native);

        press("Reset all", &mut native);
        press("Reset all", &mut native);
        assert!(named(&drawn(&mut native), "Pen, D"));
        assert_eq!(told(&mut native), []);
    }

    #[gpui_kit::test]
    fn a_key_two_views_have_names_them_both_before_it_moves(cx: &mut TestAppContext) {
        let (app, _, _, mut desk) = panes_tests::console(cx);
        let mut native = beside_two_views(&app, &mut desk);
        let key = native.update(|_, cx| shortcuts::label(Does::Search, cx));
        let key = key.expect("the key Search came with, as Link did");
        press(&format!("Bold, {}", told_as("B")), &mut native);
        presses("secondary-k", &mut native);
        let whose = "“Link” in Draws and “Link” in Notes";
        let said = format!("{key} is the key for {whose}. Moved here, they are left with none.");
        let shown = drawn(&mut native);
        assert!(named(&shown, &said), "no {said:?} in {shown:?}");

        press("Move it here", &mut native);
        let shown = drawn(&mut native);
        assert!(named(&shown, &format!("Bold, {}", told_as("K"))));
        let left = shown
            .iter()
            .filter(|(role, name, _)| (role == "Button") & (name == "Link, no key"));
        assert_eq!(left.count(), 2);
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
