//! How Ducktape sits on this device's screen, programs across the top, down the side or each in a window of its
//! own: picked while a founding's last wait lasts, where a press saves it, or asked once before the desk
//! (`Screen::Layout`), where the pick stays on the layer until Continue saves it (`Account::layout_chosen`).

use super::super::super::ink::{self, *};
use super::{Footer, LauncherLayer, LauncherScreen};
use crate::a11y::Control as _;
use crate::backend::Layout;
use crate::shell::layouts;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

type Pick = Rc<dyn Fn(Layout, &mut App)>;

impl LauncherLayer {
    pub(super) fn layout_step(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let this = cx.weak_entity();
        let pick = Rc::new(move |layout: Layout, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                if this.layout != layout {
                    this.layout = layout;
                    cx.notify();
                }
            });
        });
        let go: Rc<dyn Fn(&mut App)> = {
            let (this, account) = (cx.weak_entity(), self.account.entity().clone());
            Rc::new(move |cx| {
                if let Ok(layout) = this.read_with(cx, |this, _| this.layout) {
                    account.update(cx, |account, cx| account.layout_chosen(layout, cx));
                }
            })
        };
        let enter = go.clone();
        let group =
            self.layouts(Some(self.layout), pick, t, &ink)
                .on_key_down(move |event, _, cx| {
                    if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                        cx.stop_propagation();
                        enter(cx);
                    }
                });
        let go = ink::button(
            "layout-continue",
            t.says("Continue", "계속"),
            Kind::Primary,
            move |cx| go(cx),
            false,
            &ink,
        );
        self.frame(
            LauncherScreen {
                id: "layout-step",
                caption: self.node_caption(cx),
                now: None,
                footer: Footer {
                    nudge: Some(
                        changed_in(t),
                    ),
                    actions: vec![go],
                    ..Footer::default()
                },
                label: t.says("Screen layout", "화면 배치"),
                headline: t
                    .says(
                        "How should Ducktape sit on your screen?",
                        "Ducktape를 화면에 어떻게 놓을까요?",
                    ),
                lead: Some(
                    t.says(
                        "This only arranges windows and the program list. Every program stays available.",
                        "창과 프로그램 목록의 배치만 바뀝니다. 모든 프로그램은 그대로 쓸 수 있습니다.",
                    ),
                ),
                body: vec![group.into_any_element()],
            },
            window,
            cx,
        )
    }

    pub(super) fn arranging(&self, cx: &App, ink: &Ink) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
        let prefs = self.prefs.entity().clone();
        let pick = Rc::new(move |layout: Layout, cx: &mut App| {
            prefs.update(cx, |prefs, cx| prefs.set_layout(layout, cx))
        });
        let picked = self.prefs.read(cx).get().layout;
        let asked = t.says(
            "Pick a screen layout while you wait",
            "기다리는 동안 화면 배치를 고르세요",
        );
        let asked = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .justify_between()
            .gap_x(px(12.))
            .child(label("layout-asked", asked, ink))
            .child(note("layout-later", changed_in(t), ink.muted));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(asked)
            .child(self.layouts(picked, pick, t, ink))
            .into_any_element()
    }

    fn layouts(
        &self,
        picked: Option<Layout>,
        pick: Pick,
        t: ducktape_host::locale::Tongue,
        ink: &Ink,
    ) -> Stateful<Div> {
        let offered = crate::backend::layouts();
        let at = offered
            .iter()
            .position(|layout| Some(*layout) == picked)
            .unwrap_or_default();
        let cards = offered.iter().map(|&layout| {
            let key = layouts::name(layout, ducktape_host::locale::Tongue::English);
            let (name, line) = (layouts::name(layout, t), layouts::shows(layout, t));
            let on = Some(layout) == picked;
            let stop = (offered[at] == layout).then_some(&self.layout_stop);
            let pick = pick.clone();
            let card = div()
                .id(SharedString::from(format!("layout-cards/{key}")))
                .control(Role::RadioButton, name.clone())
                .aria_description(line.clone())
                .aria_toggled(on.into())
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(if on { 11.5 } else { 12. }))
                .pb(px(if on { 13.5 } else { 14. }))
                .border(px(if on { 1.5 } else { 1. }))
                .border_color(if on { ink.ink } else { ink.strong })
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, _, cx| pick(layout, cx))
                .child(thumbnail(layout, ink))
                .child(
                    sans(400, 15.)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(radio(on, ink))
                        .child(name),
                )
                .child(
                    sans(400, 13.)
                        .line_height(px(13. * 1.5))
                        .text_color(ink.muted)
                        .child(line),
                );
            crate::a11y::roving_item(card, stop, ink.ink)
        });
        let cards: Vec<_> = cards.collect();
        crate::a11y::roving(
            div()
                .id("layout-cards")
                .control(Role::RadioGroup, t.says("Screen layout", "화면 배치")),
            &self.layout_stop,
            accesskit::Orientation::Horizontal,
            [at, offered.len()],
            move |to, _, cx| pick(offered[to], cx),
        )
        .flex()
        .gap(px(12.))
        .children(cards)
    }
}

fn changed_in(t: ducktape_host::locale::Tongue) -> ducktape_host::locale::Words {
    t.says(
        "Change it any time in Settings, Appearance.",
        "설정의 모양에서 언제든 바꿀 수 있습니다.",
    )
}

fn radio(on: bool, ink: &Ink) -> Div {
    div()
        .size(px(14.))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .border(px(if on { 1.5 } else { 1. }))
        .border_color(if on { ink.ink } else { ink.strong })
        .when(on, |ring| {
            ring.child(div().size(px(6.)).rounded_full().bg(ink.ink))
        })
}

fn at(x: f32, y: f32, w: f32, h: f32) -> Div {
    div()
        .absolute()
        .left(relative(x / 240.))
        .top(relative(y / 140.))
        .w(relative(w / 240.))
        .h(relative(h / 140.))
}

fn window_at(x: f32, y: f32, w: f32, h: f32, line: Hsla, ink: &Ink) -> Div {
    at(x, y, w, h)
        .bg(ink.bg)
        .border_1()
        .border_color(line)
        .child(
            div()
                .w_full()
                .h(relative(10. / h))
                .border_b_1()
                .border_color(line),
        )
}

fn thumbnail(layout: Layout, ink: &Ink) -> Div {
    let bar = |x, y, w, color| at(x, y, w, 5.).bg(color);
    let frame = div()
        .relative()
        .w_full()
        .aspect_ratio(240. / 140.)
        .flex_shrink_0()
        .overflow_hidden()
        .bg(ink.surface)
        .border_1()
        .border_color(ink.strong);
    match layout {
        Layout::MenuBar => frame
            .child(at(0., 16., 240., 0.).h(px(1.)).bg(ink.strong))
            .child(at(10., 5., 22., 6.).bg(ink.ink))
            .children([40., 62., 84.].map(|x| at(x, 5., 16., 6.).bg(ink.faint)))
            .child(window_at(28., 32., 110., 78., ink.ink, ink))
            .child(window_at(110., 52., 104., 72., ink.strong, ink)),
        Layout::Headless => frame
            .child(window_at(14., 18., 36., 104., ink.strong, ink))
            .children([36., 46., 56., 70., 80.].map(|y| bar(20., y, 24., ink.faint)))
            .child(window_at(62., 18., 100., 74., ink.ink, ink))
            .child(window_at(122., 50., 100., 72., ink.strong, ink)),
        Layout::Sidebar => frame
            .child(
                at(0., 0., 62., 140.)
                    .bg(ink.bg)
                    .border_r_1()
                    .border_color(ink.strong),
            )
            .child(at(12., 34., 46., 9.).bg(ink.raised))
            .child(at(8., 6., 26., 6.).bg(ink.ink))
            .children(
                [
                    (8., 26., 30., ink.ink),
                    (16., 36., 34., ink.ink),
                    (16., 46., 26., ink.ink),
                    (8., 60., 30., ink.ink),
                    (16., 70., 38., ink.ink),
                    (8., 84., 30., ink.faint),
                    (8., 96., 22., ink.faint),
                    (8., 108., 28., ink.faint),
                ]
                .map(|(x, y, w, color)| bar(x, y, w, color)),
            )
            .child(window_at(76., 20., 96., 70., ink.ink, ink))
            .child(window_at(132., 56., 96., 72., ink.strong, ink)),
    }
}
