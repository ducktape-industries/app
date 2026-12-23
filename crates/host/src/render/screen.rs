//! The screen a tree's pane stands in, whose clock and home bar the pane keeps clear of. A modal
//! marked `wire::Interactivity::full_bleed` is drawn over all of it, padded by what it went over
//! (view-wire's README, wire level 97).
use super::*;
use gpui_kit::{DefiniteLength, Edges, StyleRefinement};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Screen {
    pub(super) portal: deferred::Portal,
    past: Edges<Pixels>,
    marked: Rc<Cell<Option<wire::FullBleed>>>,
}

impl Screen {
    fn beyond(past: Edges<Pixels>, marked: Rc<Cell<Option<wire::FullBleed>>>) -> Option<Self> {
        marked.set(None);
        (past != Edges::default()).then(|| Self {
            portal: Default::default(),
            past,
            marked,
        })
    }

    pub(super) fn element(&self) -> AnyElement {
        let past = self.past;
        div()
            .absolute()
            .top(-past.top)
            .right(-past.right)
            .bottom(-past.bottom)
            .left(-past.left)
            .child(deferred::Portaled(self.portal.clone(), None))
            .into_any_element()
    }
}

#[derive(Default)]
pub(super) struct Standing {
    past: Edges<Pixels>,
    marked: Rc<Cell<Option<wire::FullBleed>>>,
    pads: bool,
}

impl ViewTree {
    pub fn set_screen_past(&mut self, past: Edges<Pixels>, cx: &mut Context<Self>) {
        if self.stands.past != past {
            self.stands.past = past;
            cx.notify();
        }
    }

    pub fn full_bleed(&self) -> Option<wire::FullBleed> {
        self.stands.marked.get()
    }

    pub(super) fn own_screen(&self) -> Option<Screen> {
        Screen::beyond(self.stands.past, self.stands.marked.clone())
    }

    pub(super) fn taken_to_the_edges(&mut self, modal: &wire::Node) -> Option<deferred::Portal> {
        let mark = modal.interactivity()?.full_bleed?;
        let screen = self.screen.as_ref()?;
        screen.marked.set(Some(mark));
        self.stands.pads = true;
        Some(screen.portal.clone())
    }

    pub(super) fn pad_past(&mut self, style: &mut Arc<StyleRefinement>, window: &Window) {
        let Some(screen) = (self.screen.as_ref()).filter(|_| self.stands.pads) else {
            return;
        };
        self.stands.pads = false;
        let rem = window.rem_size();
        let own = |padding: Option<DefiniteLength>| match padding {
            Some(DefiniteLength::Absolute(length)) => length.to_pixels(rem),
            Some(DefiniteLength::Fraction(_)) | None => px(0.),
        };
        let padding = &mut Arc::make_mut(style).padding;
        for (side, past) in [
            (&mut padding.top, screen.past.top),
            (&mut padding.right, screen.past.right),
            (&mut padding.bottom, screen.past.bottom),
            (&mut padding.left, screen.past.left),
        ] {
            *side = Some((own(*side) + past).into());
        }
    }
}
