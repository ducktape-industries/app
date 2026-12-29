//! What hangs from the bell: the view that lists the person's notices, in the seat the shell keeps
//! for it (`SeatSlot`), as tall as what it holds and up to the room there is. The seat is told that
//! room while the menu is closed too, for a view draws nothing before it knows it, and the first
//! press would wait for that. While nothing in the view takes the keys, the menu's own body has them.

use super::super::panes::fitted_seat_element;
use super::{Chrome, Hang, Ink, MenuStates, Popover, Seat, Tongue, hung};
use crate::a11y::Control as _;
use gpui_kit::*;

const WIDTH: f32 = 400.;

/// What a list of one notice stands at: a menu that opens before its view has drawn is no shorter.
const LEAST: f32 = 184.;

impl Chrome {
    fn bell_body(&self, window: &Window, cx: &App) -> (f32, f32) {
        let beside = f32::from(window.viewport_size().width) - 2. * hung::MARGIN;
        let width = WIDTH.min(beside) - 2. * hung::EDGE;
        (width.max(0.), self.menu_room(window, cx).max(0.))
    }

    pub(super) fn bell_is_measured(&self, window: &Window, cx: &App) {
        let body = self.bell_body(window, cx);
        if self.bell.read(cx).body() != Some(body) {
            let bell = self.bell.clone();
            window.on_next_frame(move |_, cx| bell.update(cx, |bell, cx| bell.measured(body, cx)));
        }
    }

    fn bell_shows(&self, cx: &App) -> Option<Entity<Seat>> {
        match &self.drawn.read(cx).get().menu {
            Some(MenuStates::Notifications(Some(drawn))) => Some(drawn.seat.clone()),
            _ => None,
        }
    }

    /// The view under the bell moves the keys only while it is open, for the menu holds them then.
    pub(super) fn bell_keys_follow(&mut self, cx: &mut Context<Self>) {
        let shows = self.bell_shows(cx);
        if shows == self.bell_seat {
            return;
        }
        if let Some(seat) = &self.bell_seat {
            seat.update(cx, |seat, cx| seat.set_keys_free(false, cx));
        }
        if let Some(seat) = &shows {
            let home = Some(self.menu.clone().into());
            seat.update(cx, |seat, cx| seat.set_keys_free_in(home, true, cx));
        }
        self.bell_seat = shows;
    }

    pub(super) fn bell_menu(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (_, room) = self.bell_body(window, cx);
        let view = self.bell_shows(cx).map(|seat| {
            let view = fitted_seat_element(&seat, cx);
            ducktape_host::render::on_the_way(self.bell_keys.clone(), view)
        });
        let bell = Popover::Notifications;
        let name = bell.name(Tongue::of(cx));
        let body = div()
            .id("notifications-body")
            .control(Role::Group, name.clone())
            .min_h(px(LEAST.min(room)))
            .max_h(px(room))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::arrows_leave_the_view))
            .children(view);
        let nothing_in_it_has_the_keys = self.menu.is_focused(window);
        let body = match nothing_in_it_has_the_keys {
            true => crate::a11y::focus_shown(body.track_focus(&self.menu), ink.ink),
            false => body,
        };
        self.hanging(
            bell.id(),
            Role::Dialog,
            name,
            Hang::From(Anchor::TopRight),
            WIDTH,
            body,
            ink,
            window,
            cx,
        )
    }

    /// An arrow the view did not take, as its rows do while there is one further that way: the keys go
    /// on through the menu.
    fn arrows_leave_the_view(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(down) = hung::arrow(event) {
            hung::walk(&self.menu, down, window, cx);
        }
    }
}
