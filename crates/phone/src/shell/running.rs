//! A program on top of the stack: its view fills the screen inside the safe
//! area, and the capsule (`···` and `×`) is the one piece of chrome over it,
//! fixed at the top right (the owner's (가): no host bar, no back, no
//! title; the view's own header leaves the capsule's place empty).
//!
//! The view is laid out at the screen's width whatever its manifest's
//! `min_width` (the narrowest pointer window): never widened, scrolled or
//! zoomed for it (the seat sends it the body as it is under touch).

use super::look::{self, Palette};
use super::stack::Tab;
use super::{Root, home};
use ducktape_host::a11y::Control as _;
use ducktape_host::runtime::{RailRow, Seat};
use gpui_kit::{
    AnyElement, AnyView, App, Context, Entity, InteractiveElement as _, IntoElement, KeyContext,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, StyleRefinement,
    Styled as _, canvas, div, px, svg,
};
use std::cell::RefCell;
use std::rc::Rc;

const CAPSULE_CELL: f32 = 42.;
const CAPSULE: f32 = 36.;
const CAPSULE_TOP: f32 = (look::HEADER - CAPSULE) / 2.;
const CAPSULE_RIGHT: f32 = 8.;

/// What the seat shows: its standin (a load, a failure, a stopped view)
/// over any tree it keeps, else its tree, else the program's opening state
/// until the seat is there.
pub fn body(
    seat: Option<&Entity<Seat>>,
    row: Option<&RailRow>,
    palette: Palette,
    cx: &App,
) -> AnyElement {
    let Some(entity) = seat else {
        return opening(row, palette);
    };
    let seat = entity.read(cx);
    match (seat.standin(), seat.tree()) {
        (Some(standin), _) => standin.element(entity.clone(), cx),
        (None, Some(tree)) => {
            let view = AnyView::from(tree).cached(StyleRefinement::default().size_full());
            let mut context = KeyContext::default();
            context.set("ducktape_view", format!("view{}", seat.instance()));
            let drawn = div()
                .id(seat.ax_mark())
                .key_context(context)
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(view);
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(drawn)
                .children(seat.notice().element(entity.clone(), cx))
                .into_any_element()
        }
        (None, None) => opening(row, palette),
    }
}

fn opening(row: Option<&RailRow>, palette: Palette) -> AnyElement {
    match row {
        Some(row) => home::opening(row, palette).into_any_element(),
        None => div().size_full().into_any_element(),
    }
}

/// The capsule over `program`, at the top right of the safe area whose
/// top and right insets are `top` and `right`: the frame drawn as the
/// board has it, and over it two 44 press boxes, `···` over the left cell
/// and the divider, `×` over the right cell, the border and one point
/// past it.
pub fn capsule(
    program: &'static str,
    top: gpui_kit::Pixels,
    right: gpui_kit::Pixels,
    capsules_painted: &Rc<RefCell<Vec<gpui_kit::Bounds<gpui_kit::Pixels>>>>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> AnyElement {
    let capsules_painted = capsules_painted.clone();
    let measured = canvas(
        |_, _, _| {},
        move |bounds, (), _, _| capsules_painted.borrow_mut().push(bounds),
    )
    .absolute()
    .inset_0();
    let drawn = |icon: &'static str| {
        div()
            .w(px(CAPSULE_CELL))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .path(icon)
                    .size(px(look::ICON_SHEET))
                    .text_color(palette.foreground()),
            )
    };
    let frame = div()
        .absolute()
        .top(px((look::HIT - CAPSULE) / 2.))
        .left_0()
        .h(px(CAPSULE))
        .flex()
        .bg(palette.background())
        .border_1()
        .border_color(palette.border_strong())
        .child(drawn("icons/ellipsis.svg"))
        .child(div().w(px(1.)).h_full().bg(palette.border()))
        .child(drawn("icons/x.svg"));
    let held = palette.background().opacity(1. - look::PRESSED);
    let press = |id: &'static str, name: &'static str, left: f32| {
        div()
            .id(id)
            .group(id)
            .control(Role::Button, name)
            .absolute()
            .top_0()
            .left(px(left))
            .size(px(look::HIT))
            .flex()
            .items_center()
            .child(
                div()
                    .id(SharedString::from(format!("{id}/held")))
                    .w_full()
                    .h(px(CAPSULE))
                    .group_active(id, move |style| style.bg(held)),
            )
    };
    div()
        .absolute()
        .top(top + px(CAPSULE_TOP - (look::HIT - CAPSULE) / 2.))
        .right(right + px(CAPSULE_RIGHT - 1.))
        .w(px(2. * look::HIT))
        .h(px(look::HIT))
        .debug_selector(|| "capsule".to_owned())
        .occlude()
        .child(measured)
        .child(frame)
        .child(
            press("capsule/menu", "More", 0.)
                .on_click(cx.listener(move |root, _, _, cx| root.capsule_menu(program, cx))),
        )
        .child(
            press("capsule/close", "Close", look::HIT)
                .on_click(cx.listener(|root, _, _, cx| root.go_to(Tab::Home, cx))),
        )
        .into_any_element()
}
