//! The words of a RichText that hear aux clicks (`aux_ranges`): the second button going down on them,
//! a finger held on them and, for a link the keys or a reader are on, the ask for its menu. The press
//! is the text's own, so no node around it hears it.
use super::*;
use crate::render::gpui_of::view::ToWire as _;
use crate::render::pointer::{Holds, holds_long_press};
use gpui_base::text::TextRangeGeometry;
use gpui_kit::{
    ClickEvent, DispatchPhase, Hitbox, KeyboardClickEvent, LongPressEvent, MouseClickEvent,
    TextAlign, TouchPhase, WeakEntity,
};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct AuxWords {
    ranges: Rc<[(Range<usize>, u32)]>,
    layout: TextLayout,
    align: Rc<Cell<TextAlign>>,
    view: WeakEntity<ViewTree>,
}

impl AuxWords {
    pub(super) fn new(
        ranges: &[(Range<usize>, u32)],
        layout: &TextLayout,
        cx: &Context<ViewTree>,
    ) -> Option<Self> {
        (!ranges.is_empty()).then(|| Self {
            ranges: ranges.into(),
            layout: layout.clone(),
            align: Rc::default(),
            view: cx.entity().downgrade(),
        })
    }

    fn of(&self, words: &Range<usize>) -> Option<u32> {
        let mut heard = self.ranges.iter();
        heard
            .find(|(range, _)| range == words)
            .map(|(_, handler)| *handler)
    }

    pub(super) fn hear(&self, words: &Range<usize>) -> bool {
        self.of(words).is_some()
    }

    fn under(&self, position: Point<Pixels>) -> Option<u32> {
        let ranges = self.ranges.iter().map(|(range, _)| range);
        let at = links::link_at(&self.layout, self.align.get(), ranges, position)?;
        Some(self.ranges[at].1)
    }

    fn clicked(&self, handler: u32, click: &ClickEvent, cx: &mut App) {
        let _ = self.view.update(cx, |tree, cx| {
            tree.activate();
            cx.emit(wire::Event::AuxClick {
                handler,
                event: click.to_wire(),
            });
        });
    }

    /// The keys or a reader, on `words`, ask for their menu. False where they hear no aux click.
    pub(super) fn asked(&self, words: &Range<usize>, cx: &mut App) -> bool {
        let Some(handler) = self.of(words) else {
            return false;
        };
        let drawn = TextRangeGeometry::new(&self.layout, self.align.get());
        let around = (drawn.bounds(words.clone())).reduce(|around, line| around.union(&line));
        let click = ClickEvent::Keyboard(KeyboardClickEvent {
            bounds: around.unwrap_or_else(|| self.layout.bounds()),
            ..Default::default()
        });
        self.clicked(handler, &click, cx);
        true
    }

    /// A canvas that paints nothing, over the text and after what the nodes around it register, so
    /// the text hears a press before they do.
    pub(super) fn over_the_text(self) -> impl IntoElement + use<> {
        let words = self.clone();
        canvas(
            move |bounds, window, cx| {
                words.align.set(window.text_style().text_align);
                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                let ranges = words.ranges.iter().map(|(range, _)| range.clone());
                let on = Holds::On(words.layout.clone(), ranges.collect());
                window.with_global_id("aux-words".into(), |_, window| {
                    holds_long_press(&hitbox, on, window, cx)
                });
                hitbox
            },
            move |_, hitbox, window, _| self.listen(hitbox, window),
        )
        .moving_along()
        .showing(gpui_kit::Shows::Nothing)
        .absolute()
        .inset_0()
    }

    fn listen(self, hitbox: Hitbox, window: &mut Window) {
        let (words, over) = (self.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if (phase, event.button) != (DispatchPhase::Bubble, MouseButton::Right) {
                return;
            }
            if !over.is_hovered(window) {
                return;
            }
            let Some(handler) = words.under(event.position) else {
                return;
            };
            cx.stop_propagation();
            let click = ClickEvent::Mouse(MouseClickEvent {
                down: event.clone(),
                up: MouseUpEvent {
                    button: event.button,
                    position: event.position,
                    modifiers: event.modifiers,
                    click_count: event.click_count,
                },
            });
            words.clicked(handler, &click, cx);
        });
        window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
            if (phase, event.phase) != (DispatchPhase::Bubble, TouchPhase::Started) {
                return;
            }
            if window.default_prevented() || !hitbox.is_hovered(window) {
                return;
            }
            if let Some(handler) = self.under(event.start_position) {
                let held = (event, None);
                crate::render::interactivity::takes_the_hold(&self.view, handler, held, window, cx);
            }
        });
    }
}
