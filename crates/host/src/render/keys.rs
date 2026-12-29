//! What the keys do beyond the node that holds them: a field that walks a list, a node told that
//! they came to it or left, and the rows of a list that Tab passes until the list is on them.

use super::*;
use gpui_kit::{DispatchPhase, HitboxId, Role, Subscription, TouchDragEvent, TouchPhase};
use std::cell::Cell;
use std::rc::Rc;

/// Whose keys a row that claims them is walked by.
pub(super) enum Claim {
    List,
    Field(FocusHandle),
}

pub(super) struct Hearer {
    handle: FocusHandle,
    handler: u32,
    _moves: [Subscription; 2],
}

/// The list the arrows of a field walk.
pub(super) fn walks(node: &wire::Node) -> Option<&wire::ElementIdWire> {
    match node {
        wire::Node::Field { options, .. } => options.walks.as_ref(),
        _ => None,
    }
}

/// The list a field says is there or not, as a combo box does.
pub(super) fn opens(node: &wire::Node) -> Option<&wire::ElementIdWire> {
    match node {
        wire::Node::Field {
            multiline: false,
            secure: false,
            ..
        } => walks(node),
        _ => None,
    }
}

pub(super) fn hears(node: &wire::Node) -> bool {
    (node.interactivity()).is_some_and(|interactivity| interactivity.on_focus_within.is_some())
}

pub(super) fn holds_rows(role: Role) -> bool {
    matches!(role, Role::Grid | Role::Table | Role::ListBox | Role::Tree)
}

pub(super) fn is_a_row(role: Role) -> bool {
    matches!(role, Role::Row | Role::ListBoxOption | Role::TreeItem)
}

pub(super) fn takes_the_keys(interactivity: &wire::Interactivity) -> bool {
    interactivity.focusable || interactivity.focus_handle.is_some()
}

impl ViewTree {
    /// The fields that say one of `lists` is there or not.
    pub(super) fn openers_of(&self, lists: &[wire::ElementIdWire]) -> Vec<AuthoredPath> {
        let fields = lists.iter().filter_map(|list| self.index.walkers(list));
        let says_so = |path: &&AuthoredPath| self.tree.find(path).and_then(opens).is_some();
        fields.flatten().filter(says_so).cloned().collect()
    }

    pub(super) fn claim(&self, window: &Window, cx: &App) -> Option<Claim> {
        let Some(list) = self.composite_around() else {
            return Some(Claim::List);
        };
        if list.handle.is_focused(window) {
            return Some(Claim::List);
        }
        let fields = self.index.walkers(list.at.last()?)?;
        let held = window.focused(cx)?;
        let holds = |field: &AuthoredPath| {
            let field = self.fields.get(field);
            field.is_some_and(|field| *field.focus_handle() == held)
        };
        (fields.iter().any(holds)).then_some(Claim::Field(held))
    }

    pub(super) fn is_walked_by_keys(&self, window: &Window, cx: &App) -> bool {
        matches!(self.claim(window, cx), Some(Claim::List)) && window.last_input_was_keyboard()
    }

    fn is_passed_by_tab(&self, node: &wire::Node) -> bool {
        let Some(interactivity) = node.interactivity() else {
            return false;
        };
        let is_walked = interactivity.role.is_some_and(is_a_row) && !takes_the_keys(interactivity);
        if !is_walked {
            return false;
        }
        let path = &self.authored_path;
        let holds = self.holds();
        let above = |owned: &super::boundary::Holds| {
            let owned = owned.borrow();
            let above = owned.row_holders.iter();
            let above = above.filter(|(at, _)| path.starts_with(at));
            above.map(|(at, walked)| (at.len(), *walked)).max()
        };
        let nearest = holds.iter().filter_map(above).max();
        nearest.is_some_and(|(_, walked)| walked) && !reached::claims(node)
    }

    pub(super) fn met_by_the_keys(
        &mut self,
        node: &wire::Node,
        element: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hears = node.interactivity().and_then(|it| it.on_focus_within);
        let hears = hears.filter(|_| node.identity().is_some());
        let told = hears.map(|handler| self.hearer(handler, window, cx));
        let way = self.takes_keys_on_the_way(node, told, cx);
        let is_passed = self.is_passed_by_tab(node);
        match (&way, is_passed) {
            (None, false) => element,
            _ => Met {
                element,
                way,
                presses: None,
                is_passed,
            }
            .into_any_element(),
        }
    }

    fn hearer(&mut self, handler: u32, window: &mut Window, cx: &mut Context<Self>) -> FocusHandle {
        let path = self.authored_path.clone();
        let hearer = self.hearers.entry(path.clone()).or_insert_with(|| {
            let handle = cx.focus_handle();
            let (came, left) = (path.clone(), path);
            let _moves = [
                cx.on_focus_in(&handle, window, move |tree, _, cx| {
                    tree.tells_of_the_keys(&came, true, cx)
                }),
                cx.on_focus_out(&handle, window, move |tree, _, _, cx| {
                    tree.tells_of_the_keys(&left, false, cx)
                }),
            ];
            Hearer {
                handle,
                handler,
                _moves,
            }
        });
        hearer.handler = handler;
        hearer.handle.clone()
    }

    fn tells_of_the_keys(&mut self, path: &AuthoredPath, within: bool, cx: &mut Context<Self>) {
        if let Some(Hearer { handler, .. }) = self.hearers.get(path) {
            let handler = *handler;
            cx.emit(wire::Event::FocusWithin { handler, within });
        }
    }
}

/// `element` with `way` on the way to whatever in it has the keys: `on_focus_in` and `on_focus_out` of
/// `way` tell when they come into it and leave, and no press, Tab or reader gives them to `way` itself.
pub fn on_the_way(way: FocusHandle, element: AnyElement) -> AnyElement {
    Met {
        element,
        way: Some(way),
        presses: None,
        is_passed: false,
    }
    .into_any_element()
}

/// Where the keys have to be for a view to move them: anywhere on `way`. Of a view drawn
/// [`at_home`], the person's last press in the window counts as much where it was in the view: what is
/// dragged there takes no keys itself.
#[derive(Clone)]
pub struct KeysHome {
    way: FocusHandle,
    is_pressed: Rc<Cell<bool>>,
}

impl From<FocusHandle> for KeysHome {
    fn from(way: FocusHandle) -> Self {
        let is_pressed = Rc::default();
        Self { way, is_pressed }
    }
}

impl KeysHome {
    pub fn way(&self) -> &FocusHandle {
        &self.way
    }

    /// The keys went elsewhere, and the press that brought them is over with them.
    pub fn left(&self) {
        self.is_pressed.set(false);
    }

    pub fn may_move_the_keys(&self, window: &Window, cx: &App) -> bool {
        self.is_pressed.get() || self.way.contains_focused(window, cx)
    }
}

/// `element`, a view, [`on_the_way`] to `home`, which hears each press in the window: one with
/// something of the view under it, and nothing over the view, is in it.
pub fn at_home(home: &KeysHome, element: AnyElement) -> AnyElement {
    Met {
        element,
        way: Some(home.way.clone()),
        presses: Some(home.is_pressed.clone()),
        is_passed: false,
    }
    .into_any_element()
}

pub fn passed_by_tab(element: AnyElement) -> AnyElement {
    Met {
        element,
        way: None,
        presses: None,
        is_passed: true,
    }
    .into_any_element()
}

/// `element` as the keys meet it: a place on the way to what has them, which no press gives them to
/// (`way`), which may hear the presses in it (`presses`), or a row whose stops Tab passes, each a place
/// Tab still goes on from (`is_passed`).
pub(super) struct Met {
    pub(super) element: AnyElement,
    pub(super) way: Option<FocusHandle>,
    pub(super) presses: Option<Rc<Cell<bool>>>,
    pub(super) is_passed: bool,
}

/// The room of an element, right beneath all it draws and right over it.
#[derive(Clone, Copy)]
pub(super) struct Around {
    beneath: HitboxId,
    over: HitboxId,
}

impl Around {
    /// A button that goes down and a finger that lands: one that takes hold of something to drag is
    /// no button's press.
    fn hears(self, presses: Rc<Cell<bool>>, window: &mut Window) {
        let touches = presses.clone();
        window.on_mouse_event(move |_: &MouseDownEvent, phase, window, _| {
            if phase == DispatchPhase::Capture {
                presses.set(self.is_pressed(window));
            }
        });
        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, _| {
            let lands = event.phase == TouchPhase::Started;
            if lands & (phase == DispatchPhase::Capture) {
                touches.set(self.is_pressed(window));
            }
        });
    }

    fn is_pressed(self, window: &Window) -> bool {
        self.over.is_hovered(window) && !self.beneath.is_hovered(window)
    }
}

impl Element for Met {
    type RequestLayoutState = ();
    type PrepaintState = Option<Around>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Around> {
        if let Some(way) = &self.way {
            window.set_focus_handle(way, cx);
        }
        let room = |window: &mut Window| window.insert_hitbox(bounds, HitboxBehavior::Normal).id;
        let beneath = self.presses.is_some().then(|| room(window));
        self.element.prepaint(window, cx);
        beneath.map(|beneath| {
            let over = room(window);
            Around { beneath, over }
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        around: &mut Option<Around>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((around, presses)) = around.take().zip(self.presses.clone()) {
            around.hears(presses, window);
        }
        match self.is_passed {
            true => window.without_tab_stops(|window| self.element.paint(window, cx)),
            false => self.element.paint(window, cx),
        }
    }
}
