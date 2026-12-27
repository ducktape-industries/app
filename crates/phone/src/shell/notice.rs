//! The notices. What failed stands across the screen under the status bar, as tall as its words
//! need, and the page begins under it, so it is never over a field, a button or the keyboard; its
//! cross takes it down. What was done passes over the page, moving nothing and taking no press.

use super::Root;
use super::look::{self, Palette};
use ducktape_host::a11y::{self, Control as _};
use ducktape_host::copies;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words, phrase};
use ducktape_host::motion;
use ducktape_host::session::Toast;
use gpui_kit::{
    AnyElement, App, AvailableSpace, Context, Div, Edges, Entity, FontWeight,
    InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, Role, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div, px, size, svg,
};

/// The strip in one frame, and the room the page gives it.
pub(super) struct Strip {
    pub(super) drawn: AnyElement,
    /// Its height in this frame: it slides out from under the status bar, and back.
    pub(super) height: Pixels,
    /// Its height when it has come, or none when it is going.
    pub(super) settled: Pixels,
}

/// `text` on the clipboard for a press on one of the shell's rows, and the notice that it is, or of why
/// it is not, which the next copy takes down.
pub(super) fn copy(text: String, toast: &Entity<Toast>, cx: &mut App) {
    const COPY: &str = "copy";
    let toast = toast.clone();
    copies::copy(text, cx, move |written, cx| {
        toast.update(cx, |toast, cx| match written {
            Ok(()) => {
                toast.mended(COPY, cx);
                toast.done(phrase("Copied", "복사됨"), cx);
            }
            Err(why) => toast.failing(COPY, why, cx),
        })
    });
}

fn words(said: &Words, safe: &Edges<Pixels>, width: Pixels, palette: Palette) -> Stateful<Div> {
    let [_, line] = palette.letters().of(look::SMALL);
    let above_one_line = ((px(look::HIT) - line) / 2.).max(px(look::gap::SM));
    a11y::live(
        div().id("notice/words"),
        Role::Alert,
        accesskit::Live::Assertive,
        said.clone(),
    )
    .debug_selector(|| "notice/words".to_owned())
    .w(width)
    .pl(safe.left + px(look::GUTTER))
    .pr(safe.right + px(look::HIT))
    .py(above_one_line)
    .child(
        palette
            .text(look::SMALL, FontWeight::NORMAL, palette.background())
            .child(said.clone()),
    )
}

fn cross(palette: Palette, t: Tongue, cx: &mut Context<Root>) -> Stateful<Div> {
    let cross = div()
        .id("notice/dismiss")
        .control(Role::Button, t.says("Dismiss", "닫기"))
        .debug_selector(|| "notice/dismiss".to_owned())
        .size(px(look::HIT))
        .flex()
        .items_center()
        .justify_center()
        .active(|style| style.opacity(look::PRESSED))
        .child(
            svg()
                .path("icons/x.svg")
                .size(px(look::ICON_SHEET))
                .text_color(palette.background()),
        )
        .on_press(cx.listener(|root, _, _, cx| {
            root.shared.toast.update(cx, |toast, cx| toast.dismiss(cx));
        }));
    a11y::keyboard(cross, palette.background())
}

impl Root {
    /// The failure up, or on its way in or out, in the window whose safe area is `safe`.
    pub(super) fn notice_strip(
        &mut self,
        safe: &Edges<Pixels>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Strip> {
        let said = self.shared.toast.read(cx).standing().clone();
        let said = (!said.is_empty()).then_some(said);
        let slide = motion::idiom().sheet;
        let shown = motion::follow(&mut self.drawn_notice, said, (slide, slide), window, cx)?;
        let t = Tongue::of(cx);
        let said = shown.what.of(t);
        let width = window.viewport_size().width;
        let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
        let tall = words(said, safe, width, palette)
            .into_any_element()
            .layout_as_root(room, window, cx)
            .height;
        let (height, opacity) = match shown.slides {
            true => (tall * shown.progress, 1.),
            false => (tall, shown.progress),
        };
        let whole = div()
            .absolute()
            .bottom_0()
            .left_0()
            .w(width)
            .h(tall)
            .child(words(said, safe, width, palette))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right(safe.right)
                    .child(cross(palette, t, cx)),
            );
        let drawn = div()
            .id("notice")
            .debug_selector(|| "notice".to_owned())
            .absolute()
            .top(safe.top)
            .left_0()
            .w(width)
            .h(height)
            .overflow_hidden()
            .opacity(opacity)
            .bg(palette.foreground())
            .child(whole);
        let (drawn, settled) = match shown.leaving {
            true => (a11y::leaving(drawn), px(0.)),
            false => (drawn, tall),
        };
        Some(Strip {
            drawn: drawn.into_any_element(),
            height,
            settled,
        })
    }

    /// What was done, or on its way in or out, under the header of the page `edges` is around.
    pub(super) fn passing_notice(
        &mut self,
        edges: &Edges<Pixels>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let said = self.shared.toast.read(cx).passing().clone();
        let said = (!said.is_empty()).then_some(said);
        let fades = (motion::TOAST_IN, motion::TOAST_OUT);
        let shown = motion::follow(&mut self.drawn_passing, said, fades, window, cx)?;
        let said = shown.what.of(Tongue::of(cx)).clone();
        let words = a11y::live(
            div().id("notice/passing"),
            Role::Status,
            accesskit::Live::Polite,
            said.clone(),
        )
        .debug_selector(|| "notice/passing".to_owned())
        .min_w_0()
        .max_w_full()
        .px(px(look::gap::BLOCK))
        .py(px(look::gap::SM))
        .bg(palette.foreground())
        .child(
            palette
                .text(look::SMALL, FontWeight::NORMAL, palette.background())
                .child(said),
        );
        let over = div()
            .id("notice/over")
            .absolute()
            .left_0()
            .right_0()
            .top(edges.top + px(look::HEADER + look::gap::SM))
            .pl(edges.left + px(look::GUTTER))
            .pr(edges.right + px(look::GUTTER))
            .flex()
            .justify_center()
            .opacity(shown.progress)
            .child(words);
        let over = match shown.leaving {
            true => a11y::leaving(over),
            false => over,
        };
        Some(over.into_any_element())
    }
}
