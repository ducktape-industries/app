//! A RichText's clickable ranges as the keyboard and assistive technology
//! meet them. The text is one Tab stop, a box the host holds the focus
//! handle of; while it has the keys the arrows pick a link and Enter is
//! the picked range's click. Each range is a `Link` child of the box, named
//! by its words, standing where they are drawn, whose press is the range's
//! click (AX-117); the picked one, while the box has the keys, is its
//! active descendant. The Menu key or Shift+F10 on one, or a reader's ask,
//! is its aux click where it hears one ([`AuxWords`]). No element draws a link of its own: [`Linked`] lays
//! the words out, says where each link stands and registers its press with
//! the window at paint, the first moment the nodes' ids and the window meet.
use super::aux_words::AuxWords;
use super::*;
use gpui_base::text::TextRangeGeometry;
use gpui_kit::accesskit::{Action, Node, NodeId, Role};
use gpui_kit::{A11ySubtreeBuilder, CursorStyle, DispatchPhase, Hitbox, WeakEntity};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// What the host keeps for a text with links between frames: the box's
/// focus handle, and which link the arrows picked.
pub struct Links {
    pub focus: FocusHandle,
    pub picked: Rc<Cell<usize>>,
    pub down: Down,
    /// Held by each owner that is drawn with them ([`super::boundary::Owned::links`]).
    drawn: Weak<()>,
}

impl Links {
    pub fn are_drawn(&self) -> bool {
        self.drawn.strong_count() > 0
    }
}

pub(super) type Press =
    Rc<dyn Fn(usize, gpui_kit::Modifiers, Option<Point<Pixels>>, &mut Window, &mut App)>;

pub type Down = Rc<Cell<Option<(usize, Point<Pixels>)>>>;

/// The address the words of `range` are a link to, where it is one the app opens.
fn address(range: &std::ops::Range<usize>, marks: &[wire::TextMark]) -> Option<String> {
    let covers = |mark: &&wire::TextMark| {
        let (start, end) = (mark.range.start as usize, mark.range.end as usize);
        (start <= range.start) & (range.end <= end)
    };
    let mut links = (marks.iter().filter(covers)).filter_map(|mark| match &mark.mark {
        wire::Mark::Link(link) => Some(link),
        _ => None,
    });
    links.find(|link| crate::runtime::openable(link)).cloned()
}

fn asks_for_a_menu(keystroke: &gpui_kit::Keystroke) -> bool {
    let held = keystroke.modifiers;
    match keystroke.key.as_str() {
        "menu" => !held.modified(),
        "f10" => held == gpui_kit::Modifiers::shift(),
        _ => false,
    }
}

pub(super) struct Linking {
    handler: u32,
    aux: Option<AuxWords>,
    press: Press,
    ranges: Vec<std::ops::Range<usize>>,
    down: Down,
    stand_at: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    ids: Rc<RefCell<Vec<(u32, NodeId)>>>,
    pub(super) picked: Option<usize>,
}

impl ViewTree {
    pub(super) fn linked_box(
        &mut self,
        id: &ElementId,
        text: &str,
        (ranges, marks): (&[std::ops::Range<usize>], &[wire::TextMark]),
        (handler, aux): (u32, Option<AuxWords>),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Linking) {
        let mut key = self.authored_path.clone();
        if is_host_id(id) {
            key.push(
                wire::ElementIdWire::from_gpui(crate::render::gpui_of::view::element_id(id))
                    .expect("a host id is one name over a code location"),
            );
        }
        let words: Vec<String> = ranges
            .iter()
            .map(|range| text.get(range.clone()).unwrap_or_default().to_owned())
            .collect();
        let view = cx.entity().downgrade();
        let addresses: Vec<_> = ranges.iter().map(|range| address(range, marks)).collect();
        let press: Press = {
            let view = view.clone();
            Rc::new(move |index, held, at, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(link) = &addresses[index]
                        && this.opens_aside(link, held, window, cx)
                    {
                        return;
                    }
                    this.activate_holding_at(held, at);
                    cx.emit(wire::Event::Select {
                        handler,
                        index: index as u32,
                    });
                });
            })
        };
        let stand_at: Rc<RefCell<Vec<Bounds<Pixels>>>> = Rc::default();
        let ids: Rc<RefCell<Vec<(u32, NodeId)>>> = Rc::default();
        let picked_at = key.clone();
        let links = self.links.entry(key).or_insert_with(|| Links {
            focus: cx.focus_handle().tab_stop(true),
            picked: Rc::default(),
            down: Rc::default(),
            drawn: Weak::new(),
        });
        let drawn = links.drawn.upgrade().unwrap_or_default();
        links.drawn = Rc::downgrade(&drawn);
        let down = links.down.clone();
        let last = words.len() - 1;
        let focused = links.focus.is_focused(window);
        links.picked.set(match focused {
            true => links.picked.get().min(last),
            false => 0,
        });
        let picked = links.picked.get();
        let (pick, focus) = (links.picked.clone(), links.focus.clone());
        self.owned().links.push(drawn);
        let shows = (self.keys_came(&picked_at, focused, window))
            .then(|| self.comes_into_sight(picked_at.clone(), cx));
        let has_a_menu = |range| aux.as_ref().is_some_and(|aux| aux.hear(range));
        let have_menus: Vec<bool> = ranges.iter().map(has_a_menu).collect();
        let mut element = crate::a11y::keyboard(
            div()
                .id(id.clone())
                .track_focus(&focus)
                .role(Role::Group)
                .aria_label(text.to_owned())
                .a11y_synthetic_children({
                    let (stand_at, ids) = (stand_at.clone(), ids.clone());
                    move |tree: &mut A11ySubtreeBuilder| {
                        for (index, (words, at)) in
                            words.into_iter().zip(stand_at.take()).enumerate()
                        {
                            let id = tree.synthetic_node_id(("link", index));
                            let mut link = Node::new(Role::Link);
                            link.set_label(words);
                            link.add_action(Action::Click);
                            if have_menus[index] {
                                link.add_action(Action::ShowContextMenu);
                            }
                            if tree.push_child_at(id, link, at) {
                                ids.borrow_mut().push((index as u32, id));
                            }
                            if focused && index == picked {
                                tree.set_active_descendant(id);
                            }
                        }
                    }
                })
                .on_key_down({
                    let (press, aux, ranges) = (press.clone(), aux.clone(), ranges.to_vec());
                    move |event: &KeyDownEvent, window, cx| {
                        let at = pick.get();
                        if asks_for_a_menu(&event.keystroke) {
                            if aux.as_ref().is_some_and(|aux| aux.asked(&ranges[at], cx)) {
                                cx.stop_propagation();
                            }
                            return;
                        }
                        let to = match event.keystroke.key.as_str() {
                            "left" | "up" => at.saturating_sub(1),
                            "right" | "down" => (at + 1).min(last),
                            "home" => 0,
                            "end" => last,
                            "enter" | "space" => {
                                cx.stop_propagation();
                                let _ =
                                    view.update(cx, |tree, cx| tree.keep_keys_waiting(window, cx));
                                press(at, event.keystroke.modifiers, None, window, cx);
                                return;
                            }
                            _ => return,
                        };
                        if to == at {
                            return;
                        }
                        cx.stop_propagation();
                        pick.set(to);
                        let _ = view.update(cx, |tree, cx| tree.touch(&picked_at, cx));
                    }
                }),
            crate::a11y::ink(cx),
        );
        element = self.named(element).children(shows);
        (
            element,
            Linking {
                handler,
                aux,
                press,
                ranges: ranges.to_vec(),
                down,
                stand_at,
                ids,
                picked: focused.then_some(picked),
            },
        )
    }
}

pub(super) struct Linked {
    text: InteractiveText,
    layout: TextLayout,
    ranges: Vec<std::ops::Range<usize>>,
    down: Down,
    press: Press,
    handler: u32,
    aux: Option<AuxWords>,
    view: WeakEntity<ViewTree>,
    stand_at: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    links: Rc<RefCell<Vec<(u32, NodeId)>>>,
}

impl Linked {
    pub(super) fn new(
        text: InteractiveText,
        layout: TextLayout,
        linking: Linking,
        view: WeakEntity<ViewTree>,
    ) -> Self {
        Self {
            text,
            layout,
            ranges: linking.ranges,
            down: linking.down,
            press: linking.press,
            handler: linking.handler,
            aux: linking.aux,
            view,
            stand_at: linking.stand_at,
            links: linking.ids,
        }
    }

    fn listen(&self, hitbox: &Hitbox, window: &mut Window) {
        let align = window.text_style().text_align;
        let is_over_a_link = hitbox.is_hovered(window)
            && link_at(
                &self.layout,
                align,
                self.ranges.iter(),
                window.mouse_position(),
            )
            .is_some();
        if is_over_a_link {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        let (layout, ranges, down) = (self.layout.clone(), self.ranges.clone(), self.down.clone());
        let (held, view) = (hitbox.clone(), self.view.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if (phase, event.button) != (DispatchPhase::Bubble, MouseButton::Left) {
                return;
            }
            if held.is_hovered(window) {
                let at = link_at(&layout, align, ranges.iter(), event.position);
                down.set(at.map(|index| (index, event.position)));
                if at.is_some() {
                    let _ = view.update(cx, |tree, _| {
                        tree.motions.presses.take(event.position, None);
                    });
                    pressed_again(event, window, cx);
                }
            }
        });
        let (layout, ranges, down) = (self.layout.clone(), self.ranges.clone(), self.down.clone());
        let (held, press) = (hitbox.clone(), self.press.clone());
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if (phase, event.button) != (DispatchPhase::Bubble, MouseButton::Left) {
                return;
            }
            let Some((index, from)) = down.take() else {
                return;
            };
            let released = held
                .is_hovered(window)
                .then(|| link_at(&layout, align, ranges.iter(), event.position))
                .flatten();
            if released != Some(index) {
                return;
            }
            if !super::dragged_over_words(from, event.position, window, cx) {
                press(index, event.modifiers, Some(event.position), window, cx);
            }
        });
    }
}

pub(super) fn link_at<'a>(
    layout: &TextLayout,
    align: gpui_kit::TextAlign,
    mut ranges: impl Iterator<Item = &'a std::ops::Range<usize>>,
    position: Point<Pixels>,
) -> Option<usize> {
    let drawn = TextRangeGeometry::new(layout, align);
    let is_there = |range: &std::ops::Range<usize>| {
        let mut lines = drawn.bounds(range.clone());
        lines.any(|line| line.contains(&position))
    };
    ranges.position(is_there)
}

pub(super) fn box_whose_middle_is_on_the_link(lines: &[Bounds<Pixels>]) -> Option<Bounds<Pixels>> {
    let around_all = (lines.iter().copied()).reduce(|around, line| around.union(&line))?;
    let pressed = Bounds::centered_at(around_all.center(), size(px(2.), px(2.)));
    let is_as_high =
        |line: &&Bounds<Pixels>| line.top() < pressed.bottom() && pressed.top() < line.bottom();
    let is_all_over_it =
        |line: &&Bounds<Pixels>| line.left() <= pressed.left() && pressed.right() <= line.right();
    let lines_as_high: Vec<_> = lines.iter().filter(is_as_high).collect();
    let is_on_the_link = !lines_as_high.is_empty() && lines_as_high.iter().all(is_all_over_it);
    match is_on_the_link {
        true => Some(around_all),
        false => (lines.iter().copied()).max_by_key(|line| line.size.width),
    }
}

impl Element for Linked {
    type RequestLayoutState = <InteractiveText as Element>::RequestLayoutState;
    type PrepaintState = <InteractiveText as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.text.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.text.source_location()
    }

    fn moves_along(&self) -> bool {
        self.text.moves_along()
    }

    fn shows(&self) -> gpui_kit::Shows {
        self.text.shows()
    }

    fn a11y_role(&self) -> Option<Role> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.text.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = self
            .text
            .prepaint(id, inspector_id, bounds, state, window, cx);
        if window.is_a11y_active() {
            let drawn = TextRangeGeometry::new(&self.layout, window.text_style().text_align);
            let past_a_text_cut_short =
                Bounds::new(self.layout.bounds().bottom_right(), Size::default());
            let stands = |range: &std::ops::Range<usize>| {
                let lines: Vec<_> = drawn.bounds(range.clone()).collect();
                box_whose_middle_is_on_the_link(&lines).unwrap_or(past_a_text_cut_short)
            };
            *self.stand_at.borrow_mut() = self.ranges.iter().map(stands).collect();
        }
        hitbox
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text
            .paint(id, inspector_id, bounds, state, prepaint, window, cx);
        self.listen(prepaint, window);
        for (index, node) in self.links.borrow_mut().drain(..) {
            let (view, handler) = (self.view.clone(), self.handler);
            window.on_a11y_action(node, Action::Click, move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.activate();
                    cx.emit(wire::Event::Select { handler, index })
                });
            });
            let words = &self.ranges[index as usize];
            if let Some(aux) = self.aux.clone().filter(|aux| aux.hear(words)) {
                let words = words.clone();
                window.on_a11y_action(node, Action::ShowContextMenu, move |_, _, cx| {
                    aux.asked(&words, cx);
                });
            }
        }
    }
}
