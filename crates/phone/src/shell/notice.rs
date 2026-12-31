//! The notices. What failed stands across the screen under the status bar, the page begins under it,
//! until there was time to read it or its cross takes it down. What was done passes over the page's
//! foot, above the tabs or a composer, so it covers no heading; it moves nothing and takes no press.
//! Their words are a step under the body, so a long one still leaves a composer whole on the
//! narrowest phone.

use super::Root;
use super::look::{self, Palette};
use super::strip::{self, Stands, Strip};
use ducktape_host::a11y::{self, Control as _};
use ducktape_host::copies;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion;
use ducktape_host::session::Toast;
use gpui_kit::{
    AnyElement, App, Context, Div, Edges, Entity, FontWeight, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Pixels, Role, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit, div, px, svg,
};

/// `text` on the clipboard for a press on one of the shell's rows, and the notice that it is, or of why
/// it is not, which the next copy takes down.
pub(super) fn copy(text: String, toast: &Entity<Toast>, cx: &mut App) {
    const COPY: &str = "copy";
    let toast = toast.clone();
    copies::copy(text, cx, move |written, cx| {
        toast.update(cx, |toast, cx| match written {
            Ok(()) => {
                toast.mended(COPY, cx);
                toast.done(phrase!(copied), cx);
            }
            Err(why) => toast.failing(COPY, why, cx),
        })
    });
}

fn words(said: &Words, safe: &Edges<Pixels>, width: Pixels, palette: Palette) -> Stateful<Div> {
    let line = palette.letters().line(look::SECONDARY);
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
            .text(look::SECONDARY, FontWeight::NORMAL, palette.background())
            .child(said.clone()),
    )
}

fn cross(palette: Palette, t: Tongue, cx: &mut Context<Root>) -> Stateful<Div> {
    let cross = div()
        .id("notice/dismiss")
        .control(Role::Button, say!(t, dismiss))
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
        let said = shown.what.said(t);
        let width = window.viewport_size().width;
        let stands = Stands {
            top: safe.top,
            width,
            tall: strip::tall(words(&said, safe, width, palette), width, window, cx),
            ground: palette.foreground(),
        };
        let whole = div().child(words(&said, safe, width, palette)).child(
            div()
                .absolute()
                .top_0()
                .right(safe.right)
                .child(cross(palette, t, cx)),
        );
        Some(Strip::of("notice", stands, shown.at(), whole))
    }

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
        let said = shown.what.said(Tongue::of(cx));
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
                .text(look::SECONDARY, FontWeight::NORMAL, palette.background())
                .child(said),
        );
        let over = div()
            .id("notice/over")
            .absolute()
            .left_0()
            .right_0()
            .bottom(edges.bottom + px(look::TAB_BAR + look::gap::SM))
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
