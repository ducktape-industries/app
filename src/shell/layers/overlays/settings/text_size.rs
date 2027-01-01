//! Settings › Text size: the size every window is drawn at, as a number typed or stepped by the
//! minus and the plus beside it.
use super::super::super::fields::TextField;
use super::super::OverlayLayer;
use super::abreast;
use crate::shell::ink::{self, BODY, Ink, SECONDARY, sans, words};
use crate::shell::keys::{TextLarger, TextSmaller};
use crate::shell::text_size;
use ducktape_host::letters::Lettered as _;
use ducktape_host::locale::Tongue;
use ducktape_host::session::{DYNAMIC_TYPE_BODY, TextSize, text_size_typed};
use gpui_kit::*;

type Step = fn(TextSize) -> TextSize;

const NUMBER: f32 = 48.;

impl OverlayLayer {
    fn drawn_text_size(&self, cx: &App) -> TextSize {
        self.prefs.read(cx).get().drawn_text_size()
    }

    fn choose_text_size(&self, size: TextSize, cx: &mut App) {
        self.prefs
            .update(cx, |prefs, cx| prefs.choose_text_size(size, cx));
    }

    pub(in crate::shell::layers::overlays) fn set_text_size_typed(&mut self, cx: &mut App) {
        match text_size_typed(&self.text_size.state.read(cx).value()) {
            Ok(size) => {
                self.text_size_refused = None;
                self.choose_text_size(size, cx);
            }
            Err(refused) => self.text_size_refused = Some(refused),
        }
    }

    pub(in crate::shell::layers::overlays) fn show_text_size(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let points = self.drawn_text_size(cx).points();
        self.text_size_refused = None;
        self.text_size.set(points.to_string(), window, cx);
        cx.notify();
    }

    fn step_text_size(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let typed = text_size_typed(&self.text_size.state.read(cx).value());
        let from = typed.unwrap_or_else(|_| self.drawn_text_size(cx));
        self.choose_text_size(step(from), cx);
        self.show_text_size(window, cx);
    }

    pub(in crate::shell::layers::overlays) fn hears_the_text_keys(
        &self,
        layer: Div,
        cx: &Context<Self>,
    ) -> Div {
        layer
            .on_action(cx.listener(|this, _: &TextLarger, window, cx| {
                this.step_text_size(TextSize::larger, window, cx);
                text_size::tell(this.drawn_text_size(cx), cx);
            }))
            .on_action(cx.listener(|this, _: &TextSmaller, window, cx| {
                this.step_text_size(TextSize::smaller, window, cx);
                text_size::tell(this.drawn_text_size(cx), cx);
            }))
    }

    fn stepper(&self, ink: &Ink, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let t = Tongue::of(cx);
        let drawn = self.drawn_text_size(cx);
        let refused = self.text_size_refused.as_ref();
        let steps = |step: Step| {
            let this = cx.entity();
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.step_text_size(step, window, cx))
            }
        };
        let button = |id: &'static str, name, icon, step: Step| {
            let press = ink::Press::from(step(drawn) == drawn);
            let steps = steps(step);
            let button = ink::drawn(
                id.into(),
                ink::icon(icon, ink.ink),
                name,
                ink::Kind::Small,
                move |_, window, cx| steps(window, cx),
                press,
                ink,
            );
            div()
                .flex_shrink_0()
                .h(px(ink::tall(32.)))
                .border_1()
                .border_color(ink.field)
                .child(button.h_full().px(px(8.)).border_0())
        };
        let (more, fewer) = (steps(TextSize::larger), steps(TextSize::smaller));
        let number = self
            .text_size
            .field(
                "text-size",
                TextField {
                    label: say!(t, text_size),
                    private: false,
                    hint: Some(hint(t)),
                    error: refused.map(|refused| refused.said(t)),
                    step: ink::BODY,
                },
                cx,
            )
            .aria_numeric_value(drawn.points() as f64)
            .aria_min_numeric_value(DYNAMIC_TYPE_BODY[0] as f64)
            .aria_max_numeric_value(DYNAMIC_TYPE_BODY[DYNAMIC_TYPE_BODY.len() - 1] as f64)
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                more(window, cx)
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                fewer(window, cx)
            })
            .into_any_element();
        let focused = self.text_size.focused(window, cx);
        let smaller = say!(t, smaller_text);
        let larger = say!(t, larger_text);
        div()
            .id("text-size/stepper")
            .flex()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let step: Step = match event.keystroke.key.as_str() {
                    _ if event.keystroke.modifiers.modified() => return,
                    "up" => TextSize::larger,
                    "down" => TextSize::smaller,
                    _ => return,
                };
                cx.stop_propagation();
                this.step_text_size(step, window, cx);
            }))
            .child(
                button(
                    "text-size/smaller",
                    smaller,
                    "icons/minus.svg",
                    TextSize::smaller,
                )
                .border_r_0(),
            )
            .child(
                ink::field_box(number, focused, refused.is_some(), 32., ink)
                    .w(px(NUMBER))
                    .font_family(crate::shell::theme::FAMILY_MONO),
            )
            .child(
                button(
                    "text-size/larger",
                    larger,
                    "icons/plus.svg",
                    TextSize::larger,
                )
                .border_l_0(),
            )
    }

    /// The whole of it holds the window's size while the pointer is over it, so whatever a person presses here
    /// after a step is where they saw it.
    pub(super) fn text_size_row(&self, ink: &Ink, window: &Window, cx: &Context<Self>) -> Div {
        let t = Tongue::of(cx);
        let drawn = self.drawn_text_size(cx);
        let chosen = self.prefs.read(cx).get().text_size.is_some();
        let is_the_systems = !chosen && !drawn.is_default();
        let control = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.))
            .child(self.stepper(ink, window, cx))
            .children(
                self.text_size_refused
                    .as_ref()
                    .map(|refused| ink::alert("text-size-refused", refused.said(t), ink)),
            );
        let this = cx.entity();
        let reset = ink::drawn(
            "text-size/reset".into(),
            say!(t, reset),
            say!(t, reset_text_size),
            ink::Kind::Small,
            move |click, window, cx| {
                this.update(cx, |this, cx| {
                    if matches!(click, ClickEvent::Keyboard(_)) {
                        this.text_size.focus(window, cx);
                    }
                    this.prefs
                        .update(cx, |prefs, cx| prefs.set_text_size(None, cx));
                });
            },
            ink::Press::Ready,
            ink,
        );
        let usual = ink::BODY
            .pointer()
            .times((drawn.scale() / window.zoom()).into());
        let sample = sans(400, BODY)
            .set_in(usual)
            .flex_1()
            .min_w_0()
            .child(words("text-size/shown", say!(t, rooms_and_pages_read_at)));
        let system = sans(400, SECONDARY).text_color(ink.muted).child(words(
            "text-size/system",
            say!(t, your_computer_asks_for_this),
        ));
        let hovered = self.text_size_hovered.clone();
        let row = div()
            .id("text-size/row")
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |hovered, cx| hovered.set(*over, cx));
            })
            .flex()
            .flex_col()
            .gap(px(12.))
            .py(px(16.))
            .border_b_1()
            .border_color(ink.line)
            .child(abreast(say!(t, text_size), hint(t), control, ink))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(sample)
                    .children(chosen.then_some(reset)),
            )
            .children(is_the_systems.then_some(system));
        div().child(row)
    }
}

fn hint(t: Tongue) -> ducktape_host::locale::Words {
    say!(t, size_of_text_in_every)
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::super::tests::settings_window;
    use crate::shell::entities::{Overlay, SettingsPage};
    use crate::shell::layers::tests::{Seed, native as control, open_console, open_now, show};
    use crate::shell::panes_tests::{console, draw, ids, settle};
    use ducktape_host::ax::natives::type_into;
    use ducktape_host::backend::load_text_size;
    use ducktape_host::session::{TEXT_SIZE_REFUSED, TextSize};
    use gpui_kit::{
        KeyUpEvent, Keystroke, Pixels, Point, TestAppContext, VisualTestContext, point, px,
    };

    const SMALLER: &str = "text-size/smaller";
    const NUMBER: &str = "text-size/field";
    const LARGER: &str = "text-size/larger";
    const RESET: &str = "text-size/reset";
    const APPEARANCE: Option<Overlay> = Some(Overlay::Settings(SettingsPage::Appearance));

    fn middle_of(id: &str, native: &mut VisualTestContext) -> Point<Pixels> {
        native.update(|window, cx| {
            draw(window, cx);
            let shown = control(None, id, window, cx);
            let bounds = shown.borrow().shown.bounds(window);
            bounds.center() * window.zoom()
        })
    }

    fn goes_to(at: Point<Pixels>, native: &mut VisualTestContext) {
        native.simulate_mouse_move(at, None, Default::default());
        settle(native);
    }

    fn presses(at: Point<Pixels>, native: &mut VisualTestContext) {
        native.simulate_click(at, Default::default());
        settle(native);
    }

    fn types(text: &str, native: &mut VisualTestContext) {
        native.update(|window, cx| {
            draw(window, cx);
            let field = control(None, NUMBER, window, cx);
            type_into(&field, text, window, cx).unwrap();
        });
        settle(native);
    }

    fn hits(key: &'static str, native: &mut VisualTestContext) {
        let os = native.update(|_, cx| cx.platform_info().os);
        let keystroke = Keystroke::parse_with_os(key, os).unwrap();
        native.simulate_keystrokes(key);
        native.simulate_event(KeyUpEvent { keystroke });
        settle(native);
    }

    fn shown(native: &mut VisualTestContext) -> String {
        native.update(|window, cx| {
            draw(window, cx);
            let field = control(None, NUMBER, window, cx);
            field.borrow().native.value.clone().unwrap()
        })
    }

    fn drawn(native: &mut VisualTestContext) -> u64 {
        native.update(|_, cx| cx.global::<TextSize>().points())
    }

    fn zoom(native: &mut VisualTestContext) -> f32 {
        native.update(|window, _| window.zoom())
    }

    fn holds_the_keys(id: &str, native: &mut VisualTestContext) -> bool {
        native.update(|window, cx| {
            draw(window, cx);
            let control = control(None, id, window, cx);
            let control = control.borrow();
            control.holds_keys(window, cx)
        })
    }

    #[gpui_kit::test]
    fn reset_is_pressed_where_it_stood_as_the_pointer_left_the_minus(cx: &mut TestAppContext) {
        let (_, _, view, mut native) = console(cx);
        show(&view, APPEARANCE, &mut native);
        settle(&mut native);
        let smaller = middle_of(SMALLER, &mut native);
        goes_to(smaller, &mut native);
        presses(smaller, &mut native);
        assert_eq!((load_text_size(), zoom(&mut native)), (Some(16), 1.));
        let reset = middle_of(RESET, &mut native);
        goes_to(reset, &mut native);
        presses(reset, &mut native);
        assert_eq!((load_text_size(), zoom(&mut native)), (None, 1.));
    }

    fn the_window_keeps_its_size_under_the_pointer(native: &mut VisualTestContext) {
        let larger = middle_of(LARGER, native);
        goes_to(larger, native);
        for picked in [19, 21] {
            presses(larger, native);
            assert_eq!(load_text_size(), Some(picked), "each press meets the plus");
            assert_eq!((drawn(native), zoom(native)), (picked, 1.));
            assert_eq!(shown(native), picked.to_string());
        }
        goes_to(point(px(1.), px(1.)), native);
        assert_eq!(zoom(native), 21. / 17.);
    }

    #[gpui_kit::test]
    fn the_plus_is_pressed_again_where_it_was_over_the_desk(cx: &mut TestAppContext) {
        let (_, _, view, mut native) = console(cx);
        show(&view, APPEARANCE, &mut native);
        settle(&mut native);
        the_window_keeps_its_size_under_the_pointer(&mut native);
    }

    #[gpui_kit::test]
    fn the_plus_is_pressed_again_where_it_was_in_settings_own_window(cx: &mut TestAppContext) {
        let (app, _, _, mut console) = open_console(Seed::boot(), cx);
        let (_, mut native) = settings_window(&app, SettingsPage::Appearance, &mut console);
        settle(&mut native);
        the_window_keeps_its_size_under_the_pointer(&mut native);
        settle(&mut console);
        assert_eq!(zoom(&mut console), 21. / 17., "every window's size");
    }

    #[gpui_kit::test]
    fn settings_gone_from_under_the_pointer_holds_no_window_back(cx: &mut TestAppContext) {
        let (_, _, view, mut native) = console(cx);
        let elsewhere = Some(Overlay::Settings(SettingsPage::Notifications));
        for (leaves, picked) in [(elsewhere, 19), (None, 21)] {
            show(&view, APPEARANCE, &mut native);
            settle(&mut native);
            let held = zoom(&mut native);
            let larger = middle_of(LARGER, &mut native);
            goes_to(larger, &mut native);
            presses(larger, &mut native);
            assert_eq!((drawn(&mut native), zoom(&mut native)), (picked, held));
            show(&view, leaves, &mut native);
            settle(&mut native);
            assert_eq!(open_now(&view, &mut native), leaves);
            assert_eq!(zoom(&mut native), picked as f32 / 17.);
        }
    }

    #[gpui_kit::test]
    fn reset_follows_the_system_again_and_leaves_the_keys_on_the_number(cx: &mut TestAppContext) {
        cx.simulate_text_scale_factor(1.15);
        let (_, _, view, mut native) = console(cx);
        show(&view, APPEARANCE, &mut native);
        settle(&mut native);
        assert_eq!((shown(&mut native), load_text_size()), ("19".into(), None));
        let number = middle_of(NUMBER, &mut native);
        presses(number, &mut native);
        hits("up", &mut native);
        assert_eq!((drawn(&mut native), load_text_size()), (21, Some(21)));
        hits("tab", &mut native);
        assert!(holds_the_keys(LARGER, &mut native));
        hits("tab", &mut native);
        assert!(holds_the_keys(RESET, &mut native));
        hits("enter", &mut native);
        assert_eq!((drawn(&mut native), load_text_size()), (19, None));
        assert!(holds_the_keys(NUMBER, &mut native));
        let nodes = native.update(draw);
        assert!(!ids(&nodes).iter().any(|id| id.ends_with(RESET)));
        native.simulate_text_scale_factor(1.25);
        settle(&mut native);
        assert_eq!((shown(&mut native), load_text_size()), ("21".into(), None));
    }

    #[gpui_kit::test]
    fn a_size_is_typed_stepped_from_and_refused_past_the_ends(cx: &mut TestAppContext) {
        let (_, _, view, mut native) = console(cx);
        native.update(|window, _| window.activate_window());
        show(&view, APPEARANCE, &mut native);
        settle(&mut native);
        let number = middle_of(NUMBER, &mut native);
        presses(number, &mut native);
        types("18", &mut native);
        assert_eq!(load_text_size(), None, "not before it is typed out");
        hits("enter", &mut native);
        assert_eq!((load_text_size(), zoom(&mut native)), (Some(18), 18. / 17.));

        types("30", &mut native);
        hits("up", &mut native);
        assert_eq!((shown(&mut native), drawn(&mut native)), ("33".into(), 33));

        types("54", &mut native);
        hits("enter", &mut native);
        assert_eq!((shown(&mut native), drawn(&mut native)), ("54".into(), 33));
        let refused = |native: &mut VisualTestContext| {
            let nodes = native.update(draw).to_string();
            nodes.contains(&*TEXT_SIZE_REFUSED.english())
        };
        assert!(refused(&mut native));
        hits("down", &mut native);
        assert_eq!((shown(&mut native), drawn(&mut native)), ("28".into(), 28));
        assert!(!refused(&mut native));

        types("16", &mut native);
        hits("tab", &mut native);
        assert_eq!(drawn(&mut native), 16, "kept as the field is left");
    }

    fn the_keys_go_on_from_the_number(native: &mut VisualTestContext) {
        let number = middle_of(NUMBER, native);
        presses(number, native);
        types("22", native);
        assert_eq!(load_text_size(), None, "not before it is typed out");
        for (key, number, chosen) in [
            ("secondary-=", "23", Some(23)),
            ("secondary--", "21", Some(21)),
            ("secondary-0", "17", None),
        ] {
            hits(key, native);
            assert_eq!((shown(native), load_text_size()), (number.into(), chosen));
        }
    }

    #[gpui_kit::test]
    fn the_keys_for_the_size_go_on_from_the_number_over_the_desk(cx: &mut TestAppContext) {
        let (_, _, view, mut native) = console(cx);
        native.update(|window, _| window.activate_window());
        show(&view, APPEARANCE, &mut native);
        settle(&mut native);
        the_keys_go_on_from_the_number(&mut native);
    }

    #[gpui_kit::test]
    fn the_keys_for_the_size_go_on_from_the_number_in_settings_own_window(cx: &mut TestAppContext) {
        let (app, _, _, mut console) = open_console(Seed::boot(), cx);
        let (_, mut native) = settings_window(&app, SettingsPage::Appearance, &mut console);
        settle(&mut native);
        the_keys_go_on_from_the_number(&mut native);
    }

    #[gpui_kit::test]
    fn the_minus_at_the_smallest_and_the_plus_at_the_largest_take_no_press(
        cx: &mut TestAppContext,
    ) {
        let (_, _, view, mut native) = console(cx);
        native.simulate_resize(gpui_kit::size(px(4000.), px(3200.)));
        show(&view, APPEARANCE, &mut native);
        settle(&mut native);
        for (size, off, on, next) in [("14", SMALLER, LARGER, 15), ("53", LARGER, SMALLER, 47)] {
            let number = middle_of(NUMBER, &mut native);
            presses(number, &mut native);
            types(size, &mut native);
            hits("enter", &mut native);
            let end = size.parse::<u64>().unwrap();
            let past_the_end = middle_of(off, &mut native);
            presses(past_the_end, &mut native);
            assert_eq!(drawn(&mut native), end);
            let back = middle_of(on, &mut native);
            presses(back, &mut native);
            assert_eq!(drawn(&mut native), next);
        }
    }
}
