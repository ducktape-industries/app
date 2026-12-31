//! Settings › Shortcuts: every shortcut of the app by what it is about, those of each view by whose
//! they are, with the keys each is heard by, and at the end the keys no shortcut can take. A press
//! on one listens for its new keys, in this window alone, until they are pressed, Esc is, or the
//! keys go elsewhere. Keys other shortcuts have are said to be theirs, and move here only once the
//! person says so. What is offered, refused and kept is the table's to say (`shortcuts`).
use super::{OverlayLayer, heading, kept, labelled, parted, subheading};
use crate::a11y::Control as _;
use crate::backend::Layout;
use crate::shell::entities::DialogShown;
use crate::shell::ink::{self, BODY, Ink, SECONDARY, mono, note, note_text, sans};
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
    say!(t, name_quoted, name)
}

fn why(unfit: &Unfit, press: &Keystroke, one: &One, keys: &Held, t: Tongue) -> Words {
    let on = keys.on;
    let key = on.says(press);
    let held = match on.is_a_macs() {
        true => say!(t, one_of_the_holding_keys),
        false => say!(t, ctrl_or_alt),
    };
    match unfit {
        Unfit::Edits(edit) => {
            let edit = edit.said(t);
            say!(t, key_is_edit_wherever_you, key, edit)
        }
        Unfit::Moves => say!(t, key_alone_moves_and_picks, key, held),
        Unfit::Types => say!(t, key_alone_types_hold_held, key, held),
        Unfit::Browsers => say!(t, browser_keeps_key_for_itself, key),
        Unfit::NoNumber => {
            let (gives, like) = (on.cap(&press.key), keys.a_number(one));
            say!(t, this_one_goes_by_number, gives, like)
        }
        Unfit::NotFromOutside => say!(t, system_does_not_hand_key, key),
    }
}

fn taken(listed: &Listed, one: &One, by: &[Holder], cx: &App) -> Words {
    let (held, t) = (&listed.held, Tongue::of(cx));
    let keeps_any = by.iter().any(|holder| !holder.left.is_empty());
    let has = uses(listed, one, by, cx).into_iter().map(|(key, names)| {
        let names = in_line(&names, t);
        match keeps_any {
            true => say!(t, key_is_one_of_those_for, key, names),
            false => say!(t, key_is_the_one_for, key, names),
        }
    });
    let left = match (by, keeps_any) {
        ([_], false) => say!(t, moved_here_that_one_is),
        (_, false) => say!(t, moved_here_they_are_left),
        ([only], true) => {
            let left = held.said(&only.one, &only.left);
            say!(t, moved_here_that_one_keeps, left)
        }
        (_, true) => {
            let each = by.iter().map(|holder| {
                let whose = whose(listed, one, &holder.one, cx);
                let left = held.said(&holder.one, &holder.left);
                match left.is_empty() {
                    true => say!(t, whose_is_left_with_none, whose),
                    false => say!(t, whose_keeps_left, whose, left),
                }
            });
            let each: Vec<Words> = each.collect();
            say!(t, moved_here, each = in_line(&each, t))
        }
    };
    Words::joined(has.chain([left]), " ")
}

fn uses(listed: &Listed, one: &One, by: &[Holder], cx: &App) -> Vec<(String, Vec<Words>)> {
    let mut uses: Vec<(String, Vec<Words>)> = Vec::new();
    for holder in by {
        let whose = whose(listed, one, &holder.one, cx);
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
            say!(t, name_in_view, name, view)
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
        page.push(subheading(say!(t, always_these), ink).pt(px(24.)));
        page.push(note(
            "settings/shortcuts/always",
            say!(t, every_app_has_them_so),
            ink.muted,
        ));
        let fixed = shortcuts::fixed(t, held.on).into_iter().enumerate();
        page.extend(fixed.map(|(nth, (what, keys))| {
            let id =
                |part: &str| SharedString::from(format!("settings/shortcuts/always/{nth}{part}"));
            line(ink)
                .child(labelled(sans(400, BODY).child(ink::words(id(""), what))))
                .child(
                    mono(400, SECONDARY)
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
            groups.push(subheading(say!(t, writing), ink).pt(px(24.)));
            groups.push(note(
                "settings/shortcuts/writing",
                say!(t, heard_while_you_write_in),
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
            let name = view.name.said(t);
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
            Keyboard::Mac => say!(t, press_shortcut_then_keys_you),
            Keyboard::Linux => say!(t, press_shortcut_then_keys_you_want),
            Keyboard::MacPage => say!(t, press_shortcut_then_keys_you_want_for),
            Keyboard::Page => say!(t, press_shortcut_then_keys_you_want_for_it),
        };
        let mut head = vec![
            heading(say!(t, shortcuts), ink),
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
                say!(t, reset_all),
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
                        let said = say!(Tongue::of(cx), every_shortcut_is_reset);
                        spoken::say(said, cx);
                        cx.notify();
                    });
                };
                let asked = say!(t, every_key_you_chose_goes);
                let asked =
                    ink::alerting(note_text(ink.ink), "settings/shortcuts/all-asked", asked)
                        .min_w_0();
                acts.pt(px(12.))
                    .child(asked)
                    .child(ink::button(
                        "settings/shortcuts/all-back/yes",
                        say!(t, reset_all),
                        ink::Kind::Small,
                        puts_back,
                        false,
                        ink,
                    ))
                    .child(ink::link_running(
                        "settings/shortcuts/all-back/no",
                        say!(t, cancel),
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
            aloud if aloud.is_empty() => say!(t, no_key_in_text),
            aloud => Words::as_is(aloud.join(", ")),
        };
        let about = listed.about(one, cx);
        let change = say!(t, press_to_change_it);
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
            .child(sans(400, BODY).child(name.clone()))
            .children(about.map(|about| sans(400, SECONDARY).text_color(ink.muted).child(about)));
        let lost = held.lost(one);
        let was = match (held.is_chosen(one), lost.is_empty()) {
            (true, true) => held
                .given_label(one)
                .map(|given| say!(t, given_at_first, given)),
            (_, false) => {
                let now = uses(listed, one, &lost, cx)
                    .into_iter()
                    .map(|(key, names)| say!(t, key_is_now, key, names = in_line(&names, t)));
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
                say!(t, reset),
                say!(t, reset_name, name),
                goes_back,
                ink,
            )
        });
        let caps = labels.into_iter().map(|label| cap(label, ink));
        let none = held.labels(one).is_empty().then(|| {
            crate::a11y::said_otherwise(sans(400, SECONDARY))
                .text_color(ink.muted)
                .child(say!(t, none))
        });
        let was = was.map(|was| {
            sans(400, SECONDARY)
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
                    true => say!(t, press_keys_like_on_esc, on = held.a_number(one)),
                    false => say!(t, press_keys_you_want_esc),
                };
                (None, said, false)
            }
            Stands::Unfit(key, unfit) => {
                let said = why(unfit, key, one, held, t);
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
            .control(Role::Button, say!(t, new_keys_for_name, name))
            .aria_description(say!(t, next_keys_you_press_are))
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
                crate::a11y::said_otherwise(mono(400, SECONDARY))
                    .text_color(match waits {
                        true => ink.muted,
                        false => ink.ink,
                    })
                    .child(match pressed {
                        Some(pressed) => Words::as_is(pressed),
                        None => say!(t, press_keys),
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
                say!(t, move_it_here),
                ink::Kind::Small,
                act(Self::takes_it),
                false,
                ink,
            )),
            _ => has_keys.then(|| {
                ink::link_in_window(
                    "settings/shortcuts/none",
                    say!(t, no_key),
                    say!(t, no_key_for_name, name),
                    act(|layer, window, cx| layer.picks(Some(Vec::new()), window, cx)),
                    ink,
                )
            }),
        };
        let cancel = ink::link_in_window(
            "settings/shortcuts/cancel",
            say!(t, cancel),
            say!(t, cancel),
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
                        sans(400, BODY).child(ink::words("settings/shortcuts/what", name)),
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
            None => say!(t, name_no_key, name),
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
    crate::a11y::said_otherwise(mono(400, SECONDARY))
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
    use ducktape_host::shortcuts::Chosen;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use view_wire::shortcuts::{Act, Declared, Which};

    fn page(app: &Entities, native: &mut VisualTestContext) -> VisualTestContext {
        settings_window(app, SettingsPage::Shortcuts, native).1
    }

    /// The row of `does`, by what it says: its name and the keys it has.
    fn row(does: Does, native: &mut VisualTestContext) -> String {
        native.update(|_, cx| {
            let name = does.name().english();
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
