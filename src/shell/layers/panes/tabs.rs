//! A pane's windows as tabs in its strip, while it has more than one: a tab turns the pane to its window, and
//! its × closes that window. No tab is narrower than `LEAST`: where they do not all fit, as many stand as do,
//! and the button after them counts the rest and lists them all. Which stand first is `Rows`' to say: a press
//! on a tab moves none of them. A tab dragged along the strip goes where it is let go (`carried.rs`).

use super::super::super::PaneMessage;
use super::super::super::entities::{Popover, StripDrawn, TabDrawn};
use super::super::super::ink::{self, Ink, sans};
use super::super::super::shortcuts::{self, Does};
use super::super::carried::mixed;
use super::menus::opener;
use super::{BUTTON, GAP, PaneAction, Strip, sides};
use crate::a11y::Control as _;
use crate::render::pointer::{Load, lifts};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::motion::{Wait, once_it_is_a_wait};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

const TAB: f32 = 220.;
const LEAST: f32 = 120.;
const REST: f32 = 48.;
const BESIDE_REST: f32 = 2.;
const CLOSE: f32 = 24.;

/// How many tabs stand at once in the strip of a pane `width` wide.
pub(in crate::shell) fn tabs_fitting(shown: &StripDrawn, width: f32) -> usize {
    let buttons = PaneAction::of(shown).len() + usize::from(shown.leads_back);
    let (left, right) = sides(shown);
    let room = width - left - right - buttons as f32 * (BUTTON + GAP);
    fitting(room, shown.tabs.len())
}

fn fitting(room: f32, count: usize) -> usize {
    let whole = |room: f32| (room / LEAST) as usize;
    match whole(room) >= count {
        true => count,
        false => whole(room - REST - 2. * BESIDE_REST).max(1),
    }
}

/// Those that stand while the one at `at` is shown and those from `began` on stood before: the same where it is
/// among them, else moved until it is, with the one before it, which closing it shows.
fn standing(began: usize, at: usize, fits: usize, count: usize) -> Range<usize> {
    let from = match (at < began, at < began + fits) {
        (true, _) => at.saturating_sub(usize::from(fits > 1)),
        (false, true) => began,
        (false, false) => at + 1 - fits,
    };
    let from = from.min(count.saturating_sub(fits));
    from..(from + fits).min(count)
}

/// The rows of tabs of a desk, one for all its strips, since the tab a person turns to is drawn by the strip
/// of its own window: which tab each begins with, by every window of the row, where the strip of each
/// window drew those that stand, and how long the name of a window has been waited for, by whichever strips.
#[derive(Clone, Default)]
pub(in crate::shell) struct Rows {
    begins: Rc<RefCell<HashMap<u64, usize>>>,
    drawn: Rc<RefCell<HashMap<u64, Row>>>,
    waits: Rc<RefCell<HashMap<u64, Wait>>>,
}

/// Tabs drawn one after another, each as wide as the others.
struct Row {
    tabs: Vec<u64>,
    at: DrawnBounds,
}

impl Rows {
    pub(super) fn stand(&self, shown: &StripDrawn) -> Range<usize> {
        let mut begins = self.begins.borrow_mut();
        let row = || shown.tabs.iter().map(|tab| tab.instance);
        let began = row().find_map(|instance| begins.get(&instance).copied());
        let count = shown.tabs.len();
        let standing = standing(began.unwrap_or_default(), at(shown), shown.fits, count);
        begins.extend(row().map(|instance| (instance, standing.start)));
        standing
    }

    pub(super) fn until_it_is_named(
        &self,
        instance: u64,
        label: Div,
        name_is_out: bool,
    ) -> AnyElement {
        let mut waits = self.waits.borrow_mut();
        if !name_is_out {
            waits.remove(&instance);
            return label.into_any_element();
        }
        let wait = waits.entry(instance).or_default();
        once_it_is_a_wait(label, Some(wait))
    }

    /// Behind the tabs of the strip that shows `shown`, as wide as they are together.
    fn measure(&self, shown: u64, tabs: Vec<u64>) -> impl IntoElement + use<> {
        let drawn = self.drawn.clone();
        canvas(
            move |bounds, window, _| {
                let at = window.drawn_bounds(bounds);
                drawn.borrow_mut().insert(shown, Row { tabs, at });
            },
            |_, _, _, _| {},
        )
        .moving_along()
        .absolute()
        .inset_0()
    }

    /// The tab at `x` of the window in the strip that shows `shown`, or the nearest to it there, and where it
    /// stands.
    pub(in crate::shell) fn tab_at(
        &self,
        shown: u64,
        x: Pixels,
        window: &Window,
    ) -> Option<(u64, Bounds<Pixels>)> {
        let drawn = self.drawn.borrow();
        let row = drawn.get(&shown)?;
        let at = row.at.now(window);
        let wide = at.size.width / row.tabs.len() as f32;
        let nth = ((x - at.origin.x) / wide).max(0.) as usize;
        let nth = nth.min(row.tabs.len() - 1);
        let begins = at.origin + point(wide * nth as f32, px(0.));
        Some((
            row.tabs[nth],
            Bounds::new(begins, size(wide, at.size.height)),
        ))
    }

    pub(super) fn keep(&self, here: impl Fn(&u64) -> bool) {
        (self.begins.borrow_mut()).retain(|instance, _| here(instance));
        (self.drawn.borrow_mut()).retain(|instance, _| here(instance));
        (self.waits.borrow_mut()).retain(|instance, _| here(instance));
    }
}

fn at(shown: &StripDrawn) -> usize {
    let own = |tab: &TabDrawn| tab.index == shown.index;
    shown.tabs.iter().position(own).unwrap_or_default()
}

pub(super) fn chord_of(shown: &StripDrawn, nth: usize, cx: &App) -> Option<String> {
    let chord = shown
        .focused
        .then(|| shortcuts::nth(Does::TabByNumber, nth, cx));
    chord.flatten()
}

pub(super) fn icon(tab: &TabDrawn) -> Option<Icon> {
    let icon = tab.icon.clone();
    icon.map(|icon| Icon::empty().path(icon))
}

impl Strip {
    pub(super) fn tabs(
        &self,
        shown: &StripDrawn,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = shown.tabs.len();
        let standing = self.tabs_that_stand.clone();
        let left_out = count - standing.len();
        let stand = shown.tabs[standing.clone()].iter();
        let stand = stand.map(|tab| tab.instance).collect();
        let measure = self.rows.measure(shown.instance, stand);
        let tabs: Vec<_> = standing.map(|nth| self.tab(shown, nth, ink, cx)).collect();
        let list = div()
            .id("tabs")
            .control_known_as(
                format!("pane/{}/tabs", shown.index).into(),
                Role::TabList,
                Popover::Tabs(shown.instance).name(Tongue::of(cx)),
            )
            .flex()
            .min_w_0()
            .h_full()
            .child(measure)
            .children(tabs);
        let order: Vec<usize> = shown.tabs.iter().map(|tab| tab.index).collect();
        let root = self.window.clone();
        let list = crate::a11y::roving(
            list,
            &self.stop,
            accesskit::Orientation::Horizontal,
            [at(shown), count],
            move |to, window, cx| {
                let turns = PaneMessage::Focus(order[to]);
                let _ = root.update(cx, |root, cx| root.pane_message(turns, window, cx));
            },
        );
        let rest = (left_out > 0).then(|| self.rest(shown, left_out, ink, window, cx));
        div()
            .flex()
            .flex_1()
            .items_center()
            .min_w_0()
            .h_full()
            .child(list)
            .children(rest)
            .into_any_element()
    }

    fn tab(&self, shown: &StripDrawn, nth: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let (tab, index) = (&shown.tabs[nth], shown.index);
        let (other, instance) = (tab.index, tab.instance);
        let is_shown = other == index;
        let known_as = match is_shown {
            true => format!("pane/{index}/title"),
            false => format!("pane/{index}/show/{other}"),
        };
        let chord = chord_of(shown, nth, cx);
        let told = std::iter::once(tab.name()).chain(chord.clone().map(Words::as_is));
        let body = div()
            .id(("tab", instance))
            .tooltip(ink::tip(Words::joined(told, "  ")))
            .control_known_as(known_as.into(), Role::Tab, tab.name())
            .aria_selected(is_shown)
            .when_some(chord, |body, chord| body.aria_keyshortcuts(chord))
            .flex()
            .flex_1()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .h_full()
            .pl(px(10.))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.pane_message(PaneMessage::Focus(other), window, cx);
            }))
            .children(icon(tab).map(drawn_icon))
            .child(self.rows.until_it_is_named(
                instance,
                div().flex_1().min_w_0().truncate().child(tab.said()),
                tab.name_is_out,
            ));
        let body = crate::a11y::roving_item(body, is_shown.then_some(&self.stop), ink.ink);
        let words = tab.said().to_string();
        let body = lifts(("strip", instance), Load::Own(instance), words, body);
        let group = SharedString::from(format!("tab/{instance}"));
        let close = self.close_tab(tab, index, group.clone(), ink, cx);
        let (weight, tone) = match is_shown {
            true => (500, ink.ink),
            false => (400, ink.muted),
        };
        let (over, lit) = (mixed(ink.bg, ink.surface, 0.55), ink.ink);
        let cell = sans(weight, 13.)
            .id(("cell", instance))
            .group(group)
            .flex()
            .items_center()
            .w(px(TAB))
            .min_w_0()
            .h_full()
            .pr(px(4.))
            .text_color(tone);
        let cell = match is_shown {
            true => cell.bg(ink.surface),
            false => cell.hover(move |cell| cell.bg(over).text_color(lit)),
        };
        cell.child(body).child(close).into_any_element()
    }

    /// Drawn where the pointer is over its tab, and always on the tab shown.
    fn close_tab(
        &self,
        tab: &TabDrawn,
        index: usize,
        group: SharedString,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let other = tab.index;
        let is_shown = other == index;
        let known_as = match is_shown {
            true => format!("pane/{index}/close"),
            false => format!("pane/{index}/close/{other}"),
        };
        let (_, name, glyph) = PaneAction::Close.parts(&tab.label, tab.content, Tongue::of(cx));
        let name = super::titled(name, tab.title.as_deref());
        let hover = match is_shown {
            true => ink.line,
            false => ink.surface,
        };
        let close = div()
            .id(("close", tab.instance))
            .tooltip(ink::tip(name.clone()))
            .control_known_as(known_as.into(), Role::Button, name)
            .size(px(CLOSE))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |close| close.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.pane_message(PaneMessage::Close(other), window, cx);
            }))
            .child(Icon::new(glyph).size(px(13.)));
        match is_shown {
            true => crate::a11y::keyboard(close, ink.ink).into_any_element(),
            false => close
                .opacity(0.)
                .group_hover(group, |close| close.opacity(1.))
                .into_any_element(),
        }
    }

    fn rest(
        &self,
        shown: &StripDrawn,
        left_out: usize,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let menu = Popover::Tabs(shown.instance);
        let more = match left_out {
            1 => "1 more tab".to_owned(),
            count => format!("{count} more tabs"),
        };
        let name = Tongue::of(cx).says(more, format!("탭 {left_out}개 더"));
        let surface = ink.surface;
        let button = div()
            .id("rest")
            .tooltip(ink::tip(name.clone()))
            .control_known_as(
                format!("pane/{}/tabs/rest", shown.index).into(),
                Role::Button,
                name,
            )
            .w(px(REST))
            .h(px(BUTTON))
            .mx(px(BESIDE_REST))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .text_color(ink.muted)
            .cursor_pointer()
            .hover(move |button| button.bg(surface))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle(menu, cx);
            }))
            .child(crate::a11y::said_otherwise(sans(500, 13.)).child(format!("+{left_out}")))
            .child(Icon::new(IconName::ChevronDown).size(px(13.)));
        let list = (shown.open == Some(menu)).then(|| {
            let rows = (0..shown.tabs.len()).map(|nth| self.listed(shown, nth, ink, cx));
            let rows = rows.collect();
            self.hung(menu, rows, ink, window, cx)
        });
        let button = crate::a11y::keyboard(button, ink.ink);
        opener(button, list.flatten(), ink)
    }
}

pub(super) fn drawn_icon(icon: Icon) -> Div {
    let place = div().w(px(16.)).flex_shrink_0().flex().justify_center();
    place.child(icon.size(px(15.)))
}

#[cfg(test)]
mod tests {
    use super::{fitting, standing};

    #[test]
    fn tabs_that_do_not_all_fit_leave_room_for_the_button_that_lists_them() {
        assert_eq!(fitting(360., 3), 3);
        assert_eq!(fitting(359., 3), 2);
        assert_eq!(fitting(291., 3), 1);
        assert_eq!(fitting(0., 3), 1);
        assert_eq!(fitting(f32::INFINITY, 40), 40);
    }

    #[test]
    fn as_many_tabs_stand_as_fit_and_none_moves_for_one_that_stands() {
        assert_eq!(standing(0, 7, 7, 8), 1..8);
        for at in 1..8 {
            assert_eq!(standing(1, at, 7, 8), 1..8);
        }
        assert_eq!(standing(4, 6, 7, 7), 0..7, "one closed: all fit");
    }

    #[test]
    fn what_comes_to_stand_brings_the_tab_before_it() {
        assert_eq!(standing(3, 2, 3, 9), 1..4);
        assert_eq!(standing(3, 0, 3, 9), 0..3);
        assert_eq!(standing(3, 6, 3, 9), 4..7);
        assert_eq!(standing(3, 2, 1, 9), 2..3, "room for itself alone");
    }
}
