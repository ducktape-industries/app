//! What a person is told where their system lets Chromium confine no page: across the foot of a page, until they have
//! said once on this device that they read it.

use super::*;
use crate::letters::Lettered as _;
use crate::locale::Tongue;
use design::type_scale::Step;

pub(super) fn beside(page: Entity<ducktape_web::Page>, cx: &App) -> AnyElement {
    if !ducktape_web::owes_unconfined() {
        return page.into_any_element();
    }
    let read = |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
        ducktape_web::read_unconfined();
        #[expect(
            clippy::disallowed_methods,
            reason = "every open page reads whether it was read"
        )]
        cx.refresh_windows();
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(div().flex_1().min_h_0().child(page))
        .child(bar(read, cx))
        .into_any_element()
}

fn bar(
    read: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let palette = crate::theme::palette(cx);
    let color = crate::theme::hsla;
    let said = say!(Tongue::of(cx), this_computer_does_not_let);
    let ok = say!(Tongue::of(cx), ok);
    let ok = div()
        .id("web-unconfined-read")
        .debug_selector(|| "web-unconfined-read".into())
        .control(gpui_kit::Role::Button, ok.clone())
        .flex_shrink_0()
        .px(px(design::spacing::MD as f32))
        .py(px(design::spacing::XS as f32))
        .cursor_pointer()
        .bg(color(palette.primary))
        .text_color(color(palette.primary_foreground))
        .on_press(read)
        .child(ok);
    let ok = crate::a11y::keyboard(ok, crate::a11y::ink(cx));
    div()
        .id("web-unconfined")
        .w_full()
        .flex()
        .items_center()
        .gap(px(design::spacing::MD as f32))
        .px(px(design::spacing::LG as f32))
        .py(px(design::spacing::SM as f32))
        .border_t_1()
        .border_color(color(palette.border))
        .bg(color(palette.warning_soft))
        .text_color(color(palette.foreground))
        .set_in(Step::Secondary.pointer())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(crate::a11y::words("web-unconfined-said", said)),
        )
        .child(ok)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, VisualTestContext};

    struct Foot(std::rc::Rc<std::cell::Cell<usize>>);

    impl Render for Foot {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let read = self.0.clone();
            div()
                .size_full()
                .child(bar(move |_, _, _| read.set(read.get() + 1), cx))
        }
    }

    #[gpui_kit::test]
    fn the_word_that_no_page_is_confined_is_put_away_by_its_button(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let read = std::rc::Rc::new(std::cell::Cell::new(0));
        let heard = read.clone();
        let window = cx.add_window(move |_, _| Foot(heard));
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.run_until_parked();
        let ok = native.debug_bounds("web-unconfined-read").unwrap();
        native.simulate_click(ok.center(), gpui_kit::Modifiers::none());
        assert_eq!(read.get(), 1);
    }
}
