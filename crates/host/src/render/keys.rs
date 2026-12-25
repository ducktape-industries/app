//! What the keys do beyond the node that holds them: a field that walks a list, a node told that
//! they came to it or left, and the rows of a list that Tab passes until the list is on them.

use super::*;
use gpui_kit::{Role, Subscription};

/// A list that a field's own arrows walk (`InputOptions::walks`), and whether it is drawn.
#[derive(Clone, PartialEq)]
pub(super) struct Walks {
    list: wire::ElementIdWire,
    pub(super) is_open: bool,
}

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

/// What a frame shows of the lists that fields walk and of the nodes told where the keys are.
#[derive(Default)]
pub(super) struct Found {
    walks: Vec<(AuthoredPath, wire::ElementIdWire)>,
    hearers: std::collections::HashSet<AuthoredPath>,
}

impl Found {
    pub(super) fn found(&mut self, node: &wire::Node, path: &AuthoredPath) {
        if let wire::Node::Field { options, .. } = node
            && let Some(list) = &options.walks
        {
            self.walks.push((path.clone(), list.clone()));
        }
        if node
            .interactivity()
            .is_some_and(|it| it.on_focus_within.is_some())
        {
            self.hearers.insert(path.clone());
        }
    }

    pub(super) fn walks<'a>(
        &self,
        named: impl Iterator<Item = &'a AuthoredPath> + Clone,
    ) -> HashMap<AuthoredPath, Walks> {
        let walks = self.walks.iter().map(|(field, list)| {
            let is_open = named.clone().any(|path| path.last() == Some(list));
            let list = list.clone();
            (field.clone(), Walks { list, is_open })
        });
        walks.collect()
    }
}

pub(super) fn ring(row: &gpui_kit::StyleRefinement, cx: &App) -> Div {
    let ring = div().absolute().inset_0().border_2();
    let mut ring = ring.border_color(crate::a11y::ink(cx));
    ring.style().corner_radii = row.corner_radii.clone();
    ring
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
    pub(super) fn keys_found(
        &mut self,
        found: Found,
        walks: HashMap<AuthoredPath, Walks>,
    ) -> Vec<AuthoredPath> {
        self.hearers.retain(|path, _| found.hearers.contains(path));
        let before = std::mem::replace(&mut self.walks, walks);
        let turned = (self.walks.iter()).filter(|(path, walks)| before.get(*path) != Some(*walks));
        turned.map(|(path, _)| path.clone()).collect()
    }

    pub(super) fn claim(&self, window: &Window, cx: &App) -> Option<Claim> {
        let Some(list) = self.composite_around() else {
            return Some(Claim::List);
        };
        if list.handle.is_focused(window) {
            return Some(Claim::List);
        }
        let of_it = |(_, walks): &(&AuthoredPath, &Walks)| list.at.last() == Some(&walks.list);
        let mut fields = self.walks.iter().filter(of_it).peekable();
        fields.peek()?;
        let held = window.focused(cx)?;
        let holds = |field: &AuthoredPath| {
            let field = self.fields.get(field);
            field.is_some_and(|field| field.focus_handle(cx) == held)
        };
        fields
            .any(|(field, _)| holds(field))
            .then_some(Claim::Field(held))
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
        let way = hears.map(|handler| self.hearer(handler, window, cx));
        let is_passed = self.is_passed_by_tab(node);
        match (&way, is_passed) {
            (None, false) => element,
            _ => Met {
                element,
                way,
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

/// `element` as the keys meet it: a place on the way to what has them, which no press gives them to
/// (`way`), or a row whose stops Tab passes, each a place Tab still goes on from (`is_passed`).
pub(super) struct Met {
    pub(super) element: AnyElement,
    pub(super) way: Option<FocusHandle>,
    pub(super) is_passed: bool,
}

impl Element for Met {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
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
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(way) = &self.way {
            window.set_focus_handle(way, cx);
        }
        self.element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        match self.is_passed {
            true => window.without_tab_stops(|window| self.element.paint(window, cx)),
            false => self.element.paint(window, cx),
        }
    }
}
