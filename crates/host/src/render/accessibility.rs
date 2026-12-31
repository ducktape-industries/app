//! What a wire node is to assistive technology. `accessible` maps a node to
//! an `Accessible` (role, name, value, states); `announce` writes one onto
//! the element a renderer built; `view_aria`, the one aria mapper, writes
//! the view's own `Interactivity` for the nodes that carry it (Container,
//! Image, Svg, UniformList, List, ResizeHandle). `ViewTree::take_presentation` also
//! lives here for now, though it is not accessibility: it is what the tree of a
//! view's new instance takes over (`NativePresentation`).
use super::boundary::Composite;
use super::*;
use crate::a11y::from_zero;

/// What one wire node is to assistive technology: the role it plays, the
/// name it is called, and the value and states it reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Accessible {
    pub role: Option<gpui_kit::Role>,
    pub name: Option<String>,
    pub description: Option<String>,
    /// What an empty field shows in place of its text.
    pub placeholder: Option<String>,
    /// Text a field holds, or a text's own words. Never a secure field's.
    pub value: Option<String>,
    /// A control with no handler: it is drawn, and does nothing.
    pub disabled: bool,
    /// A field drawn with an error; its description says which.
    pub invalid: Option<gpui_kit::accesskit::Invalid>,
    /// A field its form refuses empty.
    pub required: bool,
    /// A field whose text is read and selected, never changed.
    pub read_only: bool,
}

fn named(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

pub(super) fn descendant_text(node: &wire::Node, styles: &DrawnStyles) -> Option<String> {
    fn gather<'a>(node: &'a wire::Node, styles: &DrawnStyles, words: &mut Vec<&'a str>) {
        match node {
            wire::Node::Text(view_wire::TextNode { content, .. })
            | wire::Node::RichText { text: content, .. } => {
                let content = content.trim();
                if !content.is_empty() {
                    words.push(content);
                }
            }
            _ => {
                let interactivity = node.interactivity();
                let label = interactivity.filter(|it| it.role == Some(gpui_kit::Role::Label));
                match label.and_then(|label| label.aria.label.as_deref()) {
                    Some(label) => words.push(label.trim()),
                    None => (node.children().iter())
                        .filter(|child| !styles.hides(child))
                        .for_each(|child| gather(child, styles, words)),
                }
            }
        }
    }
    let mut words = Vec::new();
    gather(node, styles, &mut words);
    named(&words.join(" "))
}

fn holds_a_set(role: gpui_kit::Role) -> bool {
    use gpui_kit::Role;
    matches!(
        role,
        Role::List
            | Role::ListBox
            | Role::Menu
            | Role::MenuBar
            | Role::RadioGroup
            | Role::TabList
            | Role::Tree
    )
}

fn size_inside(node: &wire::Node) -> Option<usize> {
    said_inside(node).flatten()
}

fn said_inside(node: &wire::Node) -> Option<Option<usize>> {
    let said = |child: &wire::Node| {
        let interactivity = child.interactivity();
        let is_another_set = interactivity
            .and_then(|it| it.role)
            .is_some_and(holds_a_set);
        let placed = interactivity.map(|it| (it.aria.position_in_set, it.aria.size_of_set));
        match (is_another_set, placed) {
            (true, _) => None,
            (false, None | Some((None, None))) => said_inside(child),
            (false, Some((_, size))) => Some(size),
        }
    };
    let rows = match node {
        wire::Node::UniformList { count, .. } => Some(Some(*count)),
        wire::Node::List { item_count, .. } => Some(Some(*item_count)),
        _ => None,
    };
    node.children().iter().find_map(said).or(rows)
}

/// The mapping from a wire node to what assistive technology hears, for the
/// nodes the presenter announces itself: a view never names those controls'
/// roles, it says `label` and the role follows from the variant. Not every
/// variant passes through here. Container, UniformList, List, ResizeHandle,
/// Image and Svg carry the view's own `Interactivity.aria` through
/// `view_aria` instead, which
/// takes only a picture's default role and name from the Image/Svg arm
/// below; a RichText with links is a group of them (`text/links.rs`). The node's accessibility id is its wire key
/// under the program's view, the element id each variant is already built
/// with.
pub fn accessible(node: &wire::Node) -> Accessible {
    use gpui_kit::Role;
    use wire::Node;
    let labelled = |role: Role, label: &Option<String>| Accessible {
        role: Some(role),
        name: label.as_deref().and_then(named),
        ..Default::default()
    };
    match node {
        Node::Text(view_wire::TextNode { content, .. }) | Node::RichText { text: content, .. }
            if content.trim().is_empty() =>
        {
            Accessible::default()
        }
        Node::Text(view_wire::TextNode { content, .. }) | Node::RichText { text: content, .. } => {
            Accessible {
                role: Some(Role::Label),
                name: named(content),
                value: named(content),
                ..Default::default()
            }
        }
        Node::Field {
            options,
            multiline,
            value,
            placeholder,
            secure,
            ..
        } => {
            let name = named(&options.label);
            Accessible {
                role: Some(match (multiline, secure) {
                    (true, _) => Role::MultilineTextInput,
                    (false, true) => Role::PasswordInput,
                    (false, false) => Role::TextInput,
                }),
                description: options
                    .description
                    .as_deref()
                    .and_then(named)
                    .or_else(|| name.is_none().then(|| named(placeholder)).flatten()),
                name,
                placeholder: named(placeholder),
                value: (!secure).then(|| value.clone()),
                disabled: options.disabled,
                invalid: options.invalid,
                required: options.required,
                read_only: options.read_only,
            }
        }
        Node::Overlay {
            label, children, ..
        } if named_overlay(label, children) => labelled(Role::Dialog, label),
        Node::Sheet { label, .. } if named_sheet(label) => labelled(Role::Dialog, label),
        Node::Image {
            label,
            interactivity,
            ..
        }
        | Node::Svg {
            label,
            interactivity,
            ..
        } => {
            let interactivity = interactivity
                .as_deref()
                .unwrap_or(view_wire::Interactivity::none());
            let name = label
                .as_deref()
                .and_then(named)
                .or_else(|| interactivity.aria.label.as_deref().and_then(named));
            if name.is_none() && interactivity.role.is_none() {
                Accessible::default()
            } else {
                Accessible {
                    role: interactivity.role.or(Some(Role::Image)),
                    name,
                    description: interactivity.aria.description.as_deref().and_then(named),
                    disabled: interactivity.aria.disabled.unwrap_or(false),
                    ..Default::default()
                }
            }
        }
        _ => Accessible::default(),
    }
}

/// Puts `accessible` on an element the presenter built. A kit widget draws
/// its own role, name and value over these; the states it does not report
/// itself (disabled, a description, a placeholder) are the ones this adds,
/// and those gpui has no setter for (invalid, required, read-only) go
/// through the element's one `a11y::Patch`.
pub fn announce<E: gpui_kit::InteractiveElement>(element: E, accessible: Accessible) -> E {
    let Accessible {
        role,
        name,
        description,
        placeholder,
        value,
        disabled,
        invalid,
        required,
        read_only,
    } = accessible;
    let element = crate::a11y::Patch {
        disabled,
        invalid,
        required,
        read_only,
        ..Default::default()
    }
    .on(element);
    crate::a11y::aria(element, |mut node| {
        if let Some(role) = role {
            node = node.role(role);
        }
        if let Some(name) = name {
            node = node.aria_label(name);
        }
        if let Some(description) = description {
            node = node.aria_description(description);
        }
        if let Some(placeholder) = placeholder {
            node = node.aria_placeholder(placeholder);
        }
        if let Some(value) = value {
            node = node.aria_value(value);
        }
        node
    })
}

/// Whether the row is the picked one of its list, not only the one the arrows begin at.
pub(super) fn is_picked(aria: &wire::Aria) -> bool {
    let current = aria.current;
    let is_current = current.is_some_and(|it| it != gpui_kit::accesskit::AriaCurrent::False);
    aria.selected == Some(true) || is_current
}

impl ViewTree {
    pub(super) fn composite(
        &mut self,
        node: &wire::Node,
        interactivity: &wire::Interactivity,
        cx: &mut Context<Self>,
    ) {
        let named = interactivity.role.filter(|_| node.identity().is_some());
        let Some(role) = named else {
            return;
        };
        let path = self.authored_path.clone();
        if keys::holds_rows(role) {
            let is_walked = keys::takes_the_keys(interactivity);
            self.owned().row_holders.push((path.clone(), is_walked));
        }
        let handle = match interactivity.focus_handle {
            Some(id) => self
                .view_focus_targets
                .entry(id)
                .or_insert_with(|| cx.focus_handle())
                .clone(),
            None if interactivity.focusable => {
                let kind = std::mem::discriminant(node);
                let (_, handle) = self
                    .focus_targets
                    .entry(path.clone())
                    .or_insert_with(|| (kind, cx.focus_handle()));
                handle.clone()
            }
            None => return,
        };
        let along_a_line =
            interactivity.aria.orientation == Some(gpui_kit::accesskit::Orientation::Horizontal);
        self.owned().composites.push(Composite {
            at: path,
            handle,
            along_a_line,
        });
    }

    pub(super) fn composite_around(&self) -> Option<Composite> {
        let path = &self.authored_path;
        (self.holds().iter())
            .flat_map(|owned| owned.borrow().composites.clone())
            .filter(|composite| path.starts_with(&composite.at))
            .max_by_key(|composite| composite.at.len())
    }

    /// The list whose row the node being lowered claims to be, or the node itself where no list is
    /// around it.
    pub(super) fn list_of_the_claim(&self) -> AuthoredPath {
        let list = self.composite_around().map(|list| list.at);
        list.unwrap_or_else(|| self.authored_path.clone())
    }

    pub(super) fn claim_is_shown(&self, aria: &wire::Aria, window: &Window, cx: &App) -> bool {
        if self.claim(window, cx).is_some() {
            return true;
        }
        let Some(list) = self.composite_around() else {
            return true;
        };
        let scroller = self.nearest_above(&self.authored_path, self.layer_from);
        let scrolls_itself = scroller.is_some_and(|(at, _)| at.starts_with(&list.at));
        !list.along_a_line && (is_picked(aria) || scrolls_itself)
    }
}

impl ViewTree {
    #[cfg_attr(
        not(target_arch = "wasm32"),
        expect(
            clippy::disallowed_methods,
            reason = "each number it hands over went through from_zero"
        )
    )]
    pub(super) fn view_aria<E: gpui_kit::StatefulInteractiveElement + gpui_kit::Styled>(
        &mut self,
        mut element: E,
        node: &wire::Node,
        interactivity: &wire::Interactivity,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> E {
        let is_heard = self.is_heard(node);
        let aria = match is_heard {
            true => &interactivity.aria,
            false => &wire::Interactivity::none().aria,
        };
        let own = accessible(node);
        let role = (interactivity.role.or(own.role)).filter(|_| is_heard);
        let row = self.row.take().filter(|_| role.is_some());
        if let Some(role) = role {
            element = element.role(role);
        }
        if interactivity.focusable {
            element = element.focusable();
        }
        let is_read = window.is_a11y_active();
        let segment = is_read.then(|| match &aria.author_id {
            Some(value) => Some(value.to_string()),
            None => crate::a11y::own_id(&mut element),
        });
        if let Some(segment) = segment.flatten() {
            element = element.accessibility_id(self.in_its_view(segment));
        }
        let named_so = |role: &_| super::hush::is_named_by_its_words(*role, interactivity);
        let drawn = || {
            role.filter(named_so)
                .and_then(|_| descendant_text(node, &self.styles))
        };
        // macOS speaks a message's value, AT-SPI and UIA its name: the words given as either are both
        let is_a_message = role.is_some_and(super::hush::is_a_message);
        if let Some(value) = &aria.label {
            element = element.aria_label(value.clone());
        } else if let Some(name) = own.name {
            element = element.aria_label(name);
        } else if let Some(text) = drawn() {
            element = element.aria_label(text);
        } else if let (true, Some(said)) = (is_a_message, &aria.value) {
            element = element.aria_label(said.clone());
        }
        if let Some(value) = &aria.description {
            element = element.aria_description(value.clone());
        }
        if let Some(value) = &aria.keyshortcuts {
            element = element.aria_keyshortcuts(value.clone());
        }
        if let Some(value) = &aria.value {
            element = element.aria_value(value.clone());
        } else if let (Some(gpui_kit::Role::Label), Some(label)) = (role, &aria.label) {
            element = element.aria_value(label.clone());
        } else if let (true, Some(text)) = (is_a_message, drawn()) {
            element = element.aria_value(text);
        } else if let (true, Some(label)) = (is_a_message, &aria.label) {
            element = element.aria_value(label.clone());
        }
        if let Some(value) = &aria.placeholder {
            element = element.aria_placeholder(value.clone());
        }
        if let Some(value) = aria.selected {
            element = element.aria_selected(value);
        }
        if let Some(value) = aria.expanded {
            element = element.aria_expanded(value);
        }
        if let Some(value) = aria.numeric_value {
            element = element.aria_numeric_value(value);
        }
        if let Some(value) = aria.numeric_value_step {
            element = element.aria_numeric_value_step(value);
        }
        if let Some(value) = aria.min_numeric_value {
            element = element.aria_min_numeric_value(value);
        }
        if let Some(value) = aria.max_numeric_value {
            element = element.aria_max_numeric_value(value);
        }
        if let Some(value) = aria.level {
            element = crate::a11y::at_level(element, value);
        }
        let place = aria.position_in_set.or(row.map(|(at, _)| at));
        if let Some(value) = place.and_then(from_zero) {
            element = element.aria_position_in_set(value);
        }
        let holds_a_heard_set = || is_read && role.is_some_and(holds_a_set);
        let drawn = row.filter(|_| aria.position_in_set.is_none());
        let size = aria.size_of_set.or(drawn.map(|(_, of)| of));
        let size = size.or_else(|| holds_a_heard_set().then(|| size_inside(node)).flatten());
        if let Some(value) = size {
            element = element.aria_size_of_set(value);
        }
        if let Some(value) = aria.row_index.and_then(from_zero) {
            element = element.aria_row_index(value);
        }
        if let Some(value) = aria.column_index.and_then(from_zero) {
            element = element.aria_column_index(value);
        }
        if let Some(value) = aria.row_count {
            element = element.aria_row_count(value);
        }
        if let Some(value) = aria.column_count {
            element = element.aria_column_count(value);
        }
        if let Some(value) = aria.toggled {
            element = element.aria_toggled(value);
        }
        if let Some(value) = aria.orientation {
            element = element.aria_orientation(value);
        }
        let claim = aria.active_descendant.then(|| self.claim(window, cx));
        if let Some(claim) = claim.flatten() {
            element = match claim {
                keys::Claim::List => element.aria_active_descendant(),
                keys::Claim::Field(field) => element.aria_active_descendant_of(&field),
            };
            #[cfg(test)]
            self.claimed.push(self.authored_path.clone());
        }
        element = crate::a11y::Patch {
            live: aria.live,
            busy: aria.busy,
            disabled: aria.disabled.unwrap_or(false),
            required: aria.required,
            read_only: aria.read_only,
            invalid: aria.invalid,
            has_popup: aria.has_popup,
            current: aria.current,
            custom_actions: aria.custom_actions.clone(),
            ..Default::default()
        }
        .on(element);
        for &(action, handler) in &aria.actions {
            let tree = cx.entity().downgrade();
            element = element.on_a11y_action(action, move |data, _, cx| {
                let data = data.cloned();
                let _ = tree.update(cx, |_, cx| {
                    cx.emit(wire::Event::A11yAction { handler, data })
                });
            });
        }
        let focus_handle = interactivity.focus_handle.map(|id| {
            let handle = (self.view_focus_targets.entry(id))
                .or_insert_with(|| cx.focus_handle())
                .clone();
            self.tabbed(handle, interactivity)
        });
        if let Some(tooltip) = &interactivity.tooltip {
            self.tip_source = Some(super::pointer::TipSpec {
                request: tooltip.request,
                hoverable: tooltip.hoverable,
                text: None,
            });
        }
        if let Some(style) = interactivity.focus_within
            && focus_handle
                .as_ref()
                .is_some_and(|handle| handle.contains_focused(window, cx))
        {
            let lit = super::interactivity::drawn(&self.styles, style, self.text_scale);
            element = gpui_base::StyledExt::refine_style(element, &lit);
        }
        let path = node.identity().is_some().then_some(&self.authored_path);
        let moves = matches!(node, wire::Node::Container(_));
        let motion = (interactivity.motion.as_ref()).filter(|_| moves);
        let eases_press = motion.is_some_and(|motion| super::moving::presses(motion).is_some());
        let press = motion.and_then(|motion| motion.press.as_ref());
        let ripples = press.is_some_and(|press| press.ripple.is_some());
        element = super::interactivity::apply(
            element,
            interactivity,
            &self.styles,
            self.text_scale,
            focus_handle,
            path,
            cx,
        );
        // a pressed look the host eases (`moving`) is the host's to draw, not gpui's at once
        if let Some(style) = interactivity.active.filter(|_| !eases_press) {
            let style = super::interactivity::drawn(&self.styles, style, self.text_scale);
            element = element.active(move |_| style);
        }
        let at = PressedAt::default();
        if interactivity.on_click.is_some() {
            self.pressed_at = Some(at.clone());
        }
        if let Some(handler) = interactivity.on_click
            && !aria
                .actions
                .iter()
                .any(|(action, _)| *action == gpui_kit::AccessibleAction::Click)
        {
            let (at, tree) = (at.clone(), cx.entity().downgrade());
            let (path, layer) = (self.authored_path.clone(), self.layer_from);
            element =
                element.on_a11y_action(gpui_kit::AccessibleAction::Click, move |_, window, cx| {
                    let stands = at.get().map(|at| at.now(window));
                    let click = gpui_kit::ClickEvent::Keyboard(gpui_kit::KeyboardClickEvent {
                        button: gpui_kit::KeyboardButton::Enter,
                        bounds: stands.unwrap_or_default(),
                    });
                    let top = stands.map(|it| it.top());
                    let _ = tree.update(cx, |this, cx| {
                        this.pressed(&path, layer, top, top);
                        this.activate();
                        this.keep_keys_waiting(window, cx);
                        cx.emit(wire::Event::Click {
                            handler,
                            event: (&super::gpui_of::view::click(&click)).into(),
                        });
                    });
                });
        }
        if let Some(handler) = interactivity.on_click {
            let consumes = interactivity.consumes_click;
            element = self.takes_its_presses(element, ripples, cx);
            if interactivity.role.is_some_and(opens_by_a_press) {
                element = element.on_mouse_down(MouseButton::Left, super::text::pressed_again);
            }
            let (path, layer) = (self.authored_path.clone(), self.layer_from);
            let stands_for =
                (interactivity.resource.clone()).filter(|link| crate::runtime::openable(link));
            element = element.on_click(cx.listener(
                move |this, event: &gpui_kit::ClickEvent, window, cx| {
                    if let gpui_kit::ClickEvent::Mouse(click) = event
                        && super::text::dragged_over_words(
                            click.down.position,
                            click.up.position,
                            window,
                            cx,
                        )
                    {
                        return;
                    }
                    if let Some(link) = &stands_for
                        && this.opens_aside(link, window.modifiers(), window, cx)
                    {
                        return;
                    }
                    let top = at.get().map(|at| at.now(window).top());
                    this.pressed(&path, layer, Some(height_of(event)), top);
                    this.activate_holding_at(window.modifiers(), place_of(event));
                    this.keep_keys_waiting(window, cx);
                    cx.emit(wire::Event::Click {
                        handler,
                        event: (&super::gpui_of::view::click(event)).into(),
                    });
                    if consumes {
                        gpui_kit::base::TextSelection::end(window, cx);
                        cx.stop_propagation();
                    }
                },
            ));
        }
        element
    }
}

fn height_of(event: &gpui_kit::ClickEvent) -> gpui_kit::Pixels {
    match event {
        gpui_kit::ClickEvent::Keyboard(key) => key.bounds.top(),
        pressed => pressed.position().y,
    }
}

fn place_of(event: &gpui_kit::ClickEvent) -> Option<gpui_kit::Point<gpui_kit::Pixels>> {
    match event {
        gpui_kit::ClickEvent::Mouse(click) => Some(click.up.position),
        gpui_kit::ClickEvent::Touch(touch) => Some(touch.position),
        gpui_kit::ClickEvent::Keyboard(_) => None,
    }
}

impl ViewTree {
    pub fn take_presentation(&mut self) -> NativePresentation {
        NativePresentation {
            focus_targets: std::mem::take(&mut self.focus_targets),
            fields: std::mem::take(&mut self.fields),
        }
    }

    pub fn with_presentation(mut self, presentation: NativePresentation) -> Self {
        self.presentation = presentation;
        self
    }
}

#[cfg(test)]
mod view_aria_tests;

pub(super) type PressedAt = std::rc::Rc<std::cell::Cell<Option<gpui_kit::DrawnBounds>>>;

pub(super) struct Measured {
    pub element: AnyElement,
    pub at: PressedAt,
}

impl Element for Measured {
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

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.at.set(Some(window.drawn_bounds(bounds)));
        self.element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(window, cx);
    }
}
