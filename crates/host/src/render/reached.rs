//! What the keyboard reaches. The control the keys come to is brought into sight, by the scrollers of
//! its own layer: one in a menu moves no list under the menu. A press leaves everything where it is.
//! What scrolls moves by keys, and is a stop itself where nothing in it is one (AX-132).
use super::*;
use crate::runtime::Reveal;
use gpui_kit::{KeyScrolled, Role};
use std::cell::Cell;
use std::rc::Rc;

impl ViewTree {
    /// Draws what stands over the page: a menu, a sheet, a card.
    pub(super) fn over<R>(&mut self, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.over_from(self.authored_path.len() + 1, draw)
    }

    fn over_from<R>(&mut self, layer: usize, draw: impl FnOnce(&mut Self) -> R) -> R {
        let under = std::mem::replace(&mut self.layer_from, layer);
        let drawn = draw(self);
        self.layer_from = under;
        drawn
    }

    /// What `sheet` holds, scrolled where that is more than the sheet has room for.
    pub(super) fn held_by_a_sheet(
        &mut self,
        sheet: &wire::Node,
        child: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let its_own = self.authored_path.len();
        let content = self.over_from(its_own, |this| this.node(child, window, cx));
        let layout::Scroller { handle, axis, .. } =
            self.scroller_here(gpui_base::ScrollbarAxis::Vertical);
        let scrolled = div()
            .id(host_id("sheet-scroll"))
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&handle)
            .child(content)
            .child(layout::over_padding(
                &Default::default(),
                layout::bar(&handle, axis),
            ));
        let held = wire::Interactivity::none();
        self.moves_by_keys(scrolled, sheet, held, None, window, cx)
            .into_any_element()
    }

    /// Whether a key brought the keys to the node at `path`, which holds them or not as it is drawn,
    /// and it was not brought into sight since.
    pub(super) fn keys_came(&mut self, path: &AuthoredPath, holds: bool, window: &Window) -> bool {
        let is_shown = self.keys_shown.as_ref() == Some(path);
        if !holds {
            if is_shown {
                self.keys_shown = None;
            }
            return false;
        }
        let by_a_key = window.last_input_was_keyboard();
        if !is_shown && !by_a_key {
            self.keys_shown = Some(path.clone());
        }
        !is_shown && by_a_key
    }

    /// The container being drawn, brought into sight as the keys come to it. One that marks the item
    /// the keys are on shows that item instead.
    pub(super) fn keys_come_to(
        &mut self,
        node: &wire::Node,
        interactivity: &wire::Interactivity,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let path = self.authored_path.clone();
        let holds = self.holds_the_keyboard(Some(&path), interactivity.focus_handle, window);
        if !self.keys_came(&path, holds, window) {
            return None;
        }
        if node.children().iter().any(claims) {
            self.revealed.retain(|list, _| !list.starts_with(&path));
            self.keys_shown = Some(path);
            return None;
        }
        Some(self.comes_into_sight(path, cx).into_any_element())
    }

    /// A zero-paint canvas over the node at `path`, which brings it into sight.
    pub(super) fn comes_into_sight(
        &self,
        path: AuthoredPath,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (layer, tree) = (self.layer_from, cx.entity().downgrade());
        gpui_kit::canvas(
            move |bounds, window, cx| {
                let _ = tree.update(cx, |tree, cx| {
                    let asks = (path.clone(), layout::Asks::Reached);
                    let drawn = window.drawn_bounds(bounds);
                    tree.once_whole(asks, drawn, window, cx, move |tree, bounds, cx| {
                        tree.keys_shown = Some(path.clone());
                        if !tree.fills_its_scroller(&path, layer, bounds) {
                            let row = Reveal::Row {
                                top: f32::from(bounds.top()),
                                bottom: f32::from(bounds.bottom()),
                            };
                            tree.reveal_around(&path, layer, row, cx);
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn fills_its_scroller(
        &self,
        path: &[wire::ElementIdWire],
        layer: usize,
        bounds: Bounds<Pixels>,
    ) -> bool {
        self.nearest_above(path, layer)
            .is_some_and(|(_, scroller)| {
                let view = scroller.viewport_bounds();
                bounds.top() <= view.top() && view.bottom() <= bounds.bottom()
            })
    }

    /// `element`, the scroller `node` is drawn as, moved by keys. `scrolled` is what they move where the
    /// element does not scroll itself. While a reader listens one that nothing in it can take the keys
    /// from is a group, called by its first heading or its first words: a stop has a name.
    pub(super) fn moves_by_keys<E: gpui_kit::StatefulInteractiveElement + gpui_kit::Styled>(
        &self,
        element: E,
        node: &wire::Node,
        interactivity: &wire::Interactivity,
        scrolled: Option<Rc<dyn KeyScrolled>>,
        window: &Window,
        cx: &App,
    ) -> E {
        let mut element = match scrolled {
            Some(scrolled) => element.scroll_by_keys_of(scrolled),
            None => element.scroll_by_keys(),
        };
        let takes_focus = interactivity.focusable || interactivity.focus_handle.is_some();
        if takes_focus || interactivity.focus_visible.is_some() {
            return element;
        }
        let is_heard_alone = window.is_a11y_active() && !heirs::holds_a_stop(node, &self.styles);
        if is_heard_alone {
            if interactivity.role.is_none() {
                element = element.role(Role::Group);
            }
            let is_unnamed = interactivity.aria.label.is_none();
            let words = is_unnamed.then(|| first_words(node, &self.styles));
            if let Some(words) = words.flatten() {
                element = element.aria_label(words);
            }
        }
        crate::a11y::focus_shown(element, crate::a11y::ink(cx))
    }
}

/// The rows of a list as the keys move them, which tells what a person moved from what the view did.
pub(super) struct Rows {
    pub(super) list: ListState,
    pub(super) moved: Rc<Cell<bool>>,
}

impl KeyScrolled for Rows {
    fn reach(&self) -> Point<Pixels> {
        KeyScrolled::reach(&self.list)
    }

    fn offset(&self) -> Point<Pixels> {
        KeyScrolled::offset(&self.list)
    }

    fn scroll_to(&self, offset: Point<Pixels>) {
        self.moved.set(true);
        KeyScrolled::scroll_to(&self.list, offset);
    }

    fn scroll_to_end(&self, end: Point<Pixels>) {
        self.moved.set(true);
        KeyScrolled::scroll_to_end(&self.list, end);
    }

    fn scroll_to_start(&self, start: Point<Pixels>) {
        self.moved.set(true);
        KeyScrolled::scroll_to_start(&self.list, start);
    }
}

pub(super) fn claims(node: &wire::Node) -> bool {
    let claims_itself = |it: &wire::Interactivity| it.aria.active_descendant;
    node.interactivity().is_some_and(claims_itself) || node.children().iter().any(claims)
}

fn first_words(node: &wire::Node, styles: &DrawnStyles) -> Option<String> {
    let drawn = |node: &wire::Node| accessibility::descendant_text(node, styles);
    first(node, styles, &|node| {
        let interactivity = node.interactivity()?;
        let heading = (interactivity.role == Some(Role::Heading)).then_some(interactivity)?;
        let said = heading.aria.label.as_deref().map(str::to_owned);
        said.or_else(|| drawn(node))
    })
    .or_else(|| {
        first(node, styles, &|node| match node {
            wire::Node::Text(_) | wire::Node::RichText { .. } => drawn(node),
            _ => None,
        })
    })
}

fn first(
    node: &wire::Node,
    styles: &DrawnStyles,
    said: &dyn Fn(&wire::Node) -> Option<String>,
) -> Option<String> {
    let mut seen = (node.children().iter()).filter(|child| !styles.hides(child));
    said(node).or_else(|| seen.find_map(|child| first(child, styles, said)))
}
