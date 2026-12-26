//! What a person is told where their system lets Chromium confine no page: across the foot of a page, until they have
//! said once on this device that they read it.

use super::*;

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
    let said = crate::locale::says(
        cx,
        "This computer does not let the app keep web pages apart from your files. A page that exploits a flaw in the browser could read and change what you can.",
        "이 컴퓨터에서는 앱이 웹 페이지를 내 파일과 떼어 놓지 못합니다. 브라우저의 허점을 노린 페이지라면 내가 읽고 고칠 수 있는 것을 똑같이 읽고 고칠 수 있습니다.",
    );
    let ok = crate::locale::says(cx, "OK", "확인");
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
        .text_size(px(design::type_scale::SECONDARY as f32))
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
