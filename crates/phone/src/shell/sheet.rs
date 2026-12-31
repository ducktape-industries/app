//! The phone's bottom sheets (Expo `Sheet`, `SheetHead`, `SheetRow`, mobile
//! `src/kit/Sheet.tsx`): docked to the bottom over the scrim, square, a
//! hairline over the top, the 20 handle band, padded by the bottom inset.
//! A press on the scrim or on the handle closes the sheet, as Back does; a sheet is the
//! first thing Back closes (SPEC §7.6). It slides up by its own height as
//! it comes and down as it goes, the scrim fading with it (gorhom's
//! `BottomSheetModal` and `BottomSheetBackdrop`, `motion::Idiom::sheet`); a
//! sheet going draws what it drew open and takes no press.
//!
//! A finger drags the shell's sheets down (UIKit's sheets, gorhom's pan
//! down to close), from anywhere no list in them has room to scroll back
//! (`PanWay::Down`): the panel follows it, and let go where a list thrown as
//! fast would stand past half its height (`Window::touch_throw`), it goes on
//! down at that speed and closes, else it springs back up. Under Reduce
//! Motion nothing follows the finger; a release that goes closes it, a
//! fade. A sheet with a field sits on the keyboard: the bottom inset it is
//! padded by is the keyboard's while one is up.

use super::covers::Hold;
use super::look::{self, Palette, Spoken as _};
use super::{Root, going};
use ducktape_host::a11y::{self, Control as _};
use ducktape_host::haptics::{self, Pressed as _};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::{self, Tween};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, Hsla, InteractiveElement as _, IntoElement, PanWay,
    ParentElement as _, Pixels, Role, ScrollEvent, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, TouchPhase, TouchThrow, canvas, div, px, svg,
};
use std::cell::Cell;
use std::rc::Rc;
use view_wire::methods::Haptic;

/// A sheet the shell has open over the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// The link opened over the page, in the stack's transient seat.
    Card,
    /// The menu of `program`, from the `···` in its title row.
    Program(&'static str),
    /// The three words for `program`'s notices.
    Notifications(&'static str),
    /// Add a device, from the Account tab: what brings the new device here
    /// and the code it shows, then its key's fingerprint and this phone's yes.
    AddDevice,
    /// Add a network, from the Settings tab: another node's address, switched to once it answers.
    Switch,
    /// The menu of a node not in use, by its address.
    Node(&'static str),
    /// Whether to forget a network, by its `network::key`.
    ForgetNetwork(&'static str),
}

/// Where a sheet is drawn: the window's bottom inset and the room over it,
/// how far in it has come, and its panel's height as last laid out.
pub struct At {
    /// The bottom inset the panel is padded by.
    pub bottom: Pixels,
    /// The tallest the panel is.
    pub room: Pixels,
    /// How far in it is: 0 gone, 1 in place.
    pub progress: f32,
    /// Whether it slides (else, under Reduce Motion, it fades in place).
    pub slides: bool,
    /// Whether it is going: it takes no press.
    pub leaving: bool,
    /// The panel's height at its last layout; `None` before the first.
    pub height: Rc<Cell<Option<Pixels>>>,
    /// Whether a finger drags it down to close it ([`Root::sheet_panned`]):
    /// the shell's sheets, not the consent sheet.
    pub drags: bool,
}

/// The handle over a sheet that a finger drags, which a press closes too: drawn in the 20 of its
/// band, pressed in 44, the rest of it over the scrim.
fn handle(
    id: &'static str,
    close: Option<fn(&mut Root, &mut Context<Root>)>,
    palette: Palette,
    cx: &Context<Root>,
) -> Div {
    let bar = div()
        .w(px(32.))
        .h(px(4.))
        .rounded(px(2.))
        .bg(palette.border_strong());
    let band = div()
        .flex_none()
        .relative()
        .h(px(BAND))
        .flex()
        .items_center()
        .justify_center();
    let Some(close) = close else {
        return band.child(bar);
    };
    let press = div()
        .id(SharedString::from(format!("{id}/close")))
        .debug_selector(move || format!("{id}/close"))
        .control(Role::Button, say!(Tongue::of(cx), close))
        .absolute()
        .bottom_0()
        .w(px(2. * look::HIT))
        .h(px(look::HIT))
        .flex()
        .flex_col()
        .justify_end()
        .items_center()
        .pb(px((BAND - 4.) / 2.))
        .child(bar)
        .on_press(cx.listener(move |root, _, _, cx| close(root, cx)));
    band.child(a11y::keyboard(press, palette.foreground()))
}

const BAND: f32 = 20.;
pub(super) const CARD_TOP: f32 = 1. + BAND + look::HEADER;

/// A sheet over the window, `id` its element's and `name` its words: the scrim over everything,
/// `content` docked to its bottom under the handle, at most `at.room`
/// tall, padded by the bottom inset, as far in as `at` says, with the keys in `hold`; a press on
/// the scrim is `close`, and a finger drags it while `at.drags`.
pub fn frame(
    (id, name): (&'static str, Words),
    content: impl IntoElement,
    at: At,
    (hold, close): (&Hold, fn(&mut Root, &mut Context<Root>)),
    palette: Palette,
    cx: &mut Context<Root>,
) -> AnyElement {
    let handle = handle(id, at.drags.then_some(close), palette, cx);
    let down = match (at.slides, at.height.get()) {
        (false, _) => px(0.),
        (true, Some(height)) => height * (1. - at.progress),
        (true, None) => at.room + at.bottom,
    };
    let height = at.height.clone();
    let measure = canvas(
        move |bounds, _, _| height.set(Some(bounds.size.height)),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();
    let mut panel = div()
        .id(id)
        .control(Role::Dialog, name)
        .debug_selector(move || id.to_owned())
        .occlude()
        .relative()
        .top(down)
        .opacity(if at.slides { 1. } else { at.progress })
        .flex()
        .flex_col()
        .w_full()
        .max_h(at.room)
        .pb(at.bottom)
        .bg(palette.background())
        .border_t_1()
        .border_color(palette.border_strong())
        .child(measure)
        .child(handle)
        .child(content);
    let scrim_id = SharedString::from(format!("{id}/scrim"));
    let mut scrim = div()
        .id(scrim_id.clone())
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .bg(palette.scrim().opacity(at.progress))
        .flex()
        .flex_col()
        .justify_end();
    if at.leaving {
        return scrim.child(going(panel)).into_any_element();
    }
    if at.drags {
        let pan = || {
            cx.listener(|root: &mut Root, event: &ScrollEvent, window, cx| {
                root.sheet_panned(event, window.touch_throw(), cx)
            })
        };
        panel = panel.on_pan(PanWay::Down, pan());
        scrim = scrim.on_pan(PanWay::Down, pan());
    }
    scrim = scrim
        .occlude()
        .on_press(cx.listener(move |root, _, _, cx| close(root, cx)));
    hold.over(scrim_id, scrim, panel)
}

/// A sheet's head (Expo `SheetHead`): what the sheet is about, a hairline
/// under it.
pub fn head(palette: Palette) -> Div {
    div()
        .pt(px(look::gap::XXS))
        .pb(px(look::gap::LG))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
}

/// A sheet's head holding its title (17 medium, the boards' `shead`).
pub fn title(name: Words, palette: Palette) -> Div {
    head(palette).child(
        palette
            .text(look::TITLE, FontWeight::MEDIUM, palette.foreground())
            .heads("sheet/title", 1, name),
    )
}

/// A 52 sheet row (Expo `SheetRow`): its icon 20 muted (its place kept
/// empty with none, so a list of choices lines up), its label, a hint at
/// the right, under the label once the letters are large.
pub fn row(
    id: impl Into<SharedString>,
    icon: Option<&'static str>,
    label: Words,
    hint: Option<Words>,
    palette: Palette,
) -> Stateful<Div> {
    let inks = (palette.muted(), palette.foreground());
    let (id, name) = (id.into(), label.clone());
    let said = hint.clone().map(SharedString::from);
    let row = inked_row(id, icon, label, hint, inks, palette)
        .control(Role::Button, name)
        .when_some(said, |row, said| row.aria_description(said));
    a11y::keyboard(row, palette.foreground())
}

/// One of a sheet's choices, `picked` the one in force: a [`a11y::roving`] group has its keys.
pub fn choice(
    id: String,
    icon: Option<&'static str>,
    label: Words,
    picked: bool,
    palette: Palette,
) -> Stateful<Div> {
    let inks = (palette.muted(), palette.foreground());
    inked_row(id.into(), icon, label.clone(), None, inks, palette)
        .control(Role::RadioButton, label)
        .aria_toggled(picked.into())
}

/// A sheet row that forgets something, in danger's ink.
pub fn danger_row(
    id: &'static str,
    icon: &'static str,
    label: Words,
    palette: Palette,
) -> Stateful<Div> {
    let inks = (palette.danger(), palette.danger());
    let row = inked_row(id.into(), Some(icon), label.clone(), None, inks, palette);
    a11y::keyboard(row.control(Role::Button, label), palette.foreground())
}

fn inked_row(
    id: SharedString,
    icon: Option<&'static str>,
    label: Words,
    hint: Option<Words>,
    (lead, ink): (Hsla, Hsla),
    palette: Palette,
) -> Stateful<Div> {
    let icon = match icon {
        Some(icon) => svg()
            .path(icon)
            .size(px(look::ICON_SHEET))
            .flex_none()
            .text_color(lead)
            .into_any_element(),
        None => div()
            .size(px(look::ICON_SHEET))
            .flex_none()
            .into_any_element(),
    };
    let label = palette
        .line(look::BODY, FontWeight::NORMAL, ink)
        .child(label);
    let hint = hint.map(|hint| {
        palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .child(hint)
    });
    let words = div().flex_1().min_w_0().flex();
    let words = match palette.stacked() {
        true => words.flex_col().child(label).children(hint),
        false => words
            .items_center()
            .gap(px(14.))
            .child(label.flex_1().min_w_0())
            .children(hint.map(|hint| hint.flex_none())),
    };
    let row = div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .min_h(px(look::SHEET_ROW))
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(look::GUTTER))
        .active(|style| style.opacity(look::PRESSED))
        .child(icon)
        .child(words);
    ducktape_host::render::detent(row)
}

/// A finger dragging the sheet: how far down it has come from where the
/// drag began (points; up is less).
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    down: f32,
}

impl Root {
    pub(super) fn sheet_panned(
        &mut self,
        event: &ScrollEvent,
        thrown: Option<TouchThrow>,
        cx: &mut Context<Self>,
    ) {
        let step = f32::from(event.delta.pixel_delta(px(1.)).y);
        match (event.touch_phase, self.sheet_drag.as_mut()) {
            (TouchPhase::Started, _) => {
                let up = self
                    .drawn_sheet
                    .as_ref()
                    .is_some_and(|shown| !shown.leaving);
                if up && step > 0. {
                    self.sheet_drag = Some(Drag { down: step });
                    cx.notify();
                }
            }
            (TouchPhase::Moved, Some(drag)) => {
                drag.down += step;
                cx.notify();
            }
            (TouchPhase::Ended, Some(drag)) => {
                drag.down += step;
                self.sheet_let_go(true, thrown, cx);
            }
            (TouchPhase::Cancelled, Some(_)) => self.sheet_let_go(false, None, cx),
            (TouchPhase::Moved | TouchPhase::Ended | TouchPhase::Cancelled, None) => {}
        }
    }

    fn sheet_let_go(&mut self, goes: bool, thrown: Option<TouchThrow>, cx: &mut Context<Self>) {
        let Some(drag) = self.sheet_drag.take() else {
            return;
        };
        let height = self.sheet_height.get().map_or(1., f32::from).max(1.);
        let down = drag.down.max(0.);
        let (speed, travel) = thrown.map_or((0., 0.), |thrown| {
            (thrown.velocity.y, f32::from(thrown.travel.y))
        });
        let closes = goes && down + travel > height / 2.;
        let from = 1. - (down / height).min(1.);
        if closes {
            haptics::play(Haptic::Touch);
            self.close_sheet(cx);
        }
        cx.notify();
        if motion::reduced(cx) {
            return;
        }
        let to = if closes { 0. } else { 1. };
        if let Some(shown) = self.drawn_sheet.as_mut() {
            shown.tween = Tween::thrown(from, to, -speed / height, motion::idiom().sheet, cx);
            shown.leaving = closes;
        }
    }

    pub(super) fn sheet_held(&self, cx: &App) -> Option<f32> {
        let drag = self.sheet_drag?;
        let height = f32::from(self.sheet_height.get()?).max(1.);
        (!motion::reduced(cx)).then(|| 1. - (drag.down.max(0.) / height).min(1.))
    }
}
