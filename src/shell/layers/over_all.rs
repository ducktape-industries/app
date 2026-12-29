//! The view that stays over every screen of the network in a console, in the seat the shell keeps for
//! it (`SeatSlot`): laid out over the whole window under its title bar, above the panes and below the
//! app's own menus and dialogs. A press beside what it draws is of what lies beneath. The keys come to
//! it by a press in it or by the person's call (⌘E), and go back to what had them as it lets them go.

use super::super::entities::{Entities, Observed, Overlays, SeatSlot, Seats, WindowEntities};
use super::panes::seat_over_all;
use crate::runtime::Seat;
use ducktape_host::render::{KeysHome, at_home};
use gpui_kit::*;

pub(in crate::shell) struct OverAllLayer {
    slot: Entity<SeatSlot>,
    seats: Entity<Seats>,
    overlays: Entity<Overlays>,
    seat: Option<(u64, Observed<Seat>)>,
    keys: Keys,
    calls: u32,
    _observing: [Subscription; 6],
}

/// Where the keys are in the view (`home`), and where they were before (`from`).
struct Keys {
    home: KeysHome,
    from: Option<FocusHandle>,
    are_here: bool,
    are_called: bool,
}

impl OverAllLayer {
    pub(super) fn new(
        app: &Entities,
        own: &WindowEntities,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let way = cx.focus_handle();
        let observing = [
            cx.observe_in(&own.over_all, window, Self::slot_moved),
            cx.observe(&app.seats, |this, _, cx| this.follows(cx)),
            cx.observe(&own.overlays, |this, _, cx| {
                this.says_whose_the_keys_are(cx)
            }),
            cx.on_focus_in(&way, window, Self::keys_came),
            cx.on_focus_out(&way, window, |this, _, _, cx| this.keys_are_here(false, cx)),
            cx.on_focus(&way, window, Self::keys_are_nobodys),
        ];
        let mut this = Self {
            slot: own.over_all.clone(),
            seats: app.seats.clone(),
            overlays: own.overlays.clone(),
            seat: None,
            keys: Keys {
                home: way.into(),
                from: None,
                are_here: false,
                are_called: false,
            },
            calls: own.over_all.read(cx).calls(),
            _observing: observing,
        };
        this.follows(cx);
        this
    }

    fn slot_moved(&mut self, slot: Entity<SeatSlot>, window: &mut Window, cx: &mut Context<Self>) {
        self.follows(cx);
        let calls = slot.read(cx).calls();
        let is_called = calls > self.calls;
        self.calls = calls;
        if is_called & !self.keys.home.way().contains_focused(window, cx) {
            self.remembers_where_the_keys_were(window, cx);
            self.keys.are_called = true;
            self.keys.home.way().focus(window, cx);
        }
    }

    fn follows(&mut self, cx: &mut Context<Self>) {
        let instance = self.slot.read(cx).hosted().map(|hosted| hosted.instance);
        let seated = instance.and_then(|instance| {
            let seat = self.seats.read(cx).seat(instance)?;
            Some((instance, seat))
        });
        let followed = self.seat.as_ref().map(|(instance, _)| *instance);
        if followed != seated.as_ref().map(|(instance, _)| *instance) {
            self.seat = seated.map(|(instance, seat)| (instance, Observed::new(&seat, cx)));
            self.says_whose_the_keys_are(cx);
            cx.notify();
        }
    }

    /// The call is over once something the view draws has the keys, which may be before a frame is
    /// drawn in which nothing there had them.
    fn keys_came(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.are_called &= self.keys.home.way().is_focused(window);
        self.keys_are_here(true, cx);
    }

    fn keys_are_here(&mut self, are_here: bool, cx: &mut Context<Self>) {
        self.keys.are_here = are_here;
        if !are_here {
            self.keys.home.left();
        }
        self.says_whose_the_keys_are(cx);
    }

    /// Nothing in the view has the keys any more, or not yet where the person has just called for it.
    fn keys_are_nobodys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waits_for_the_view = std::mem::take(&mut self.keys.are_called);
        if waits_for_the_view {
            return;
        }
        if let Some(from) = self.keys.from.take() {
            from.focus(window, cx);
        }
    }

    fn remembers_where_the_keys_were(&mut self, window: &Window, cx: &App) {
        if !self.keys.home.way().contains_focused(window, cx) {
            self.keys.from = window.focused(cx);
        }
    }

    /// The view moves the keys only while they are in it (`Seat::keys_free`), as the sidebar's does, or
    /// as the person presses in it.
    fn says_whose_the_keys_are(&self, cx: &mut Context<Self>) {
        let is_uncovered = self.overlays.read(cx).get().is_none();
        let home = is_uncovered.then(|| self.keys.home.clone());
        let are_free = self.keys.are_here && is_uncovered;
        if let Some((_, seat)) = &self.seat {
            (seat.entity()).update(cx, |seat, cx| seat.set_keys_free_in(home, are_free, cx));
        }
    }

    fn measure(&self) -> impl IntoElement + use<> {
        let slot = self.slot.clone();
        canvas(
            move |bounds, window, cx| {
                let body = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                if slot.read(cx).body() != Some(body) {
                    window.on_next_frame(move |_, cx| {
                        slot.update(cx, |slot, cx| slot.measured(body, cx))
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// Each press as it begins, before it moves the keys, wherever in the window it is.
    fn hears_presses(this: WeakEntity<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let remembers = move |phase: DispatchPhase, window: &mut Window, cx: &mut App| {
                    if phase == DispatchPhase::Capture {
                        this.update(cx, |this, cx| {
                            this.remembers_where_the_keys_were(window, cx)
                        })
                        .ok();
                    }
                };
                let touched = remembers.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                    remembers(phase, window, cx)
                });
                window.on_mouse_event(move |_: &TouchDragEvent, phase, window, cx| {
                    touched(phase, window, cx)
                });
            },
        )
        .absolute()
        .size_0()
    }
}

impl Render for OverAllLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = (self.seat.as_ref()).and_then(|(_, seat)| seat_over_all(seat.entity(), cx));
        let view = view.map(|view| at_home(&self.keys.home, view));
        div()
            .debug_selector(|| "over-all".to_owned())
            .size_full()
            .relative()
            .child(self.measure())
            .child(Self::hears_presses(cx.weak_entity()))
            .children(view)
    }
}

#[cfg(test)]
#[path = "over_all_tests.rs"]
mod tests;
