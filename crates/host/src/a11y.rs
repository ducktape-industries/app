//! Accessibility helpers for the native screens and the tree presenter: role and name, keyboard
//! reach, states gpui has no setter for, and one AT node for a kit field.

use gpui_kit::accesskit::{AriaCurrent, CustomAction, HasPopup, Invalid, Live, Orientation};
use gpui_kit::base::input::{InputAccessibility, InputBaseState, InputModeKind};
use gpui_kit::{
    AccessibleAction, App, Div, ElementId, Entity, FocusHandle, Hsla, InteractiveElement,
    Interactivity, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, ParentElement, RenderOnce,
    Role, SharedString, Stateful, StatefulInteractiveElement, Styled, WeakFocusHandle, Window, div,
};

/// `element`, whatever it draws, read as the one label `said`: a string drawn in an element says
/// nothing by itself, and a label's name is its value.
pub fn read_as<E: StatefulInteractiveElement + ParentElement>(
    element: E,
    said: crate::locale::Words,
) -> E {
    let value = SharedString::from(said.clone());
    element.control(Role::Label, said).aria_value(value)
}

/// [`read_as`] for an element known by where it stands ([`Control::control_known_as`]).
pub fn read_as_known<E: StatefulInteractiveElement + ParentElement>(
    element: E,
    known_as: SharedString,
    said: crate::locale::Words,
) -> E {
    let value = SharedString::from(said.clone());
    element
        .control_known_as(known_as, Role::Label, said)
        .aria_value(value)
}

/// `element` with `said` drawn in it, the heading of a page (`level` 1, one a page) or of a part of
/// it (2).
pub fn heading<E: StatefulInteractiveElement + ParentElement>(
    element: E,
    level: usize,
    said: crate::locale::Words,
) -> E {
    let value = SharedString::from(said.clone());
    let element = element
        .control(Role::Heading, said.clone())
        .aria_value(value);
    at_level(element, level).child(said)
}

pub fn from_zero(counted_from_one: usize) -> Option<usize> {
    counted_from_one.checked_sub(1)
}

#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::disallowed_methods,
        reason = "it is what turns a level into AccessKit's"
    )
)]
pub fn at_level<E: StatefulInteractiveElement>(element: E, level: usize) -> E {
    match from_zero(level) {
        Some(level) => element.aria_level(level),
        None => element,
    }
}

/// A clickable element as assistive technology meets it: in the tree as
/// `role`, called `name`; the inspector reads it so too ([`inspected`]).
pub trait Control: StatefulInteractiveElement + ParentElement {
    fn control(self, role: Role, name: crate::locale::Words) -> Self {
        let name = SharedString::from(name);
        let native = || Native {
            role: Some(role),
            label: Some(name.clone()),
            ..Default::default()
        };
        inspected(self, native)
            .role_named_by_id(role)
            .aria_label(name)
    }

    /// [`Control::control`] for an element known by where it stands: `known_as` changes as it is
    /// moved, and its element id, under which the window keeps the state of all it holds, does not.
    fn control_known_as(
        self,
        known_as: SharedString,
        role: Role,
        name: crate::locale::Words,
    ) -> Self {
        let name = SharedString::from(name);
        let native = || Native {
            role: Some(role),
            label: Some(name.clone()),
            known_as: Some(known_as.clone()),
            ..Default::default()
        };
        inspected(self, native)
            .role(role)
            .accessibility_id(known_as.clone())
            .aria_label(name)
    }
}

impl<E: StatefulInteractiveElement + ParentElement> Control for E {}

pub trait Named: StatefulInteractiveElement {
    fn role_named_by_id(mut self, role: Role) -> Self {
        let id = own_id(&mut self);
        let element = self.role(role);
        match id {
            Some(id) => element.accessibility_id(id),
            None => element,
        }
    }

    /// A scroller in the tree as `role`, called `name`: by this and never by [`Control`]. The
    /// inspector's mark is a child ([`inspected`]), and in a scroller a child moves with what
    /// scrolls, counts, its padding around it, as more to scroll to, and stands first among the
    /// children `ScrollHandle::scroll_to_item` counts, in the builds that have an inspector alone.
    fn scroller_named(self, role: Role, name: crate::locale::Words) -> Self {
        self.role_named_by_id(role)
            .aria_label(SharedString::from(name))
    }
}

impl<E: StatefulInteractiveElement> Named for E {}

pub struct Words {
    text: gpui_kit::Text,
    #[cfg(feature = "door")]
    said: SharedString,
    author: Option<String>,
}

pub fn words(id: impl Into<ElementId>, text: crate::locale::Words) -> Words {
    let id = id.into();
    let said = SharedString::from(text);
    Words {
        author: segment(&id),
        text: gpui_kit::Text::new(id, said.clone()),
        #[cfg(feature = "door")]
        said,
    }
}

impl Words {
    pub fn in_view(mut self, program: &str) -> Self {
        self.author = self
            .author
            .map(|author| crate::render::in_view(program, author));
        self
    }
}

impl gpui_kit::Element for Words {
    type RequestLayoutState = <gpui_kit::Text as gpui_kit::Element>::RequestLayoutState;
    type PrepaintState = <gpui_kit::Text as gpui_kit::Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        gpui_kit::Element::id(&self.text)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        gpui_kit::Element::source_location(&self.text)
    }

    fn moves_along(&self) -> bool {
        gpui_kit::Element::moves_along(&self.text)
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Element::shows(&self.text)
    }

    fn a11y_role(&self) -> Option<Role> {
        gpui_kit::Element::a11y_role(&self.text)
    }

    fn write_a11y_info(&self, node: &mut gpui_kit::accesskit::Node) {
        gpui_kit::Element::write_a11y_info(&self.text, node);
        if let Some(author) = &self.author {
            node.set_author_id(author.clone());
        }
    }

    fn request_layout(
        &mut self,
        id: Option<&gpui_kit::GlobalElementId>,
        inspector_id: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, Self::RequestLayoutState) {
        gpui_kit::Element::request_layout(&mut self.text, id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&gpui_kit::GlobalElementId>,
        inspector_id: Option<&gpui_kit::InspectorElementId>,
        bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        #[cfg(feature = "door")]
        crate::ax::natives::record(
            Native {
                role: gpui_kit::Element::a11y_role(&self.text),
                label: Some(self.said.clone()),
                ..Default::default()
            },
            bounds,
            window,
            cx,
        );
        gpui_kit::Element::prepaint(
            &mut self.text,
            id,
            inspector_id,
            bounds,
            request_layout,
            window,
            cx,
        )
    }

    fn paint(
        &mut self,
        id: Option<&gpui_kit::GlobalElementId>,
        inspector_id: Option<&gpui_kit::InspectorElementId>,
        bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        gpui_kit::Element::paint(
            &mut self.text,
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        )
    }
}

pub fn segment(id: &ElementId) -> Option<String> {
    match id {
        ElementId::NamedChild(_, name) if crate::render::is_host_id(id) => Some(name.to_string()),
        ElementId::View(_)
        | ElementId::FocusHandle(_)
        | ElementId::Uuid(_)
        | ElementId::CodeLocation(_)
        | ElementId::OpaqueId(_) => None,
        ElementId::Name(name) if name.contains("::") => None,
        id => Some(id.to_string()),
    }
}

pub fn own_id<E: InteractiveElement>(element: &mut E) -> Option<String> {
    element
        .interactivity()
        .element_id
        .as_ref()
        .and_then(segment)
}

/// What typing into a native field calls: the text, as SetValue gives it.
pub type SetValue = std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>;

/// What the inspector reads of one of the host's own elements: its role,
/// its name, its text (none for a masked or private field), and for a
/// field what typing calls.
#[derive(Clone, Default)]
pub struct Native {
    pub role: Option<Role>,
    pub label: Option<SharedString>,
    /// Its id where that is not its element id (`Control::control_known_as`).
    pub known_as: Option<SharedString>,
    pub value: Option<String>,
    pub set_value: Option<SetValue>,
    pub focus: Option<FocusHandle>,
    pub private: bool,
}

/// A button that says `label`.
pub fn pressed(label: crate::locale::Words) -> Native {
    Native {
        role: Some(Role::Button),
        label: Some(label.into()),
        ..Default::default()
    }
}

/// `element` as the inspector reads it: each draw while the door serves
/// records what `native` says of it (`ax::natives`), under its own id.
#[cfg(feature = "door")]
pub fn inspected<E: ParentElement>(element: E, native: impl FnOnce() -> Native) -> E {
    element.child(crate::ax::natives::mark(native()))
}

/// `element` as it is: a shell with no door (a browser page) has no
/// inspector to read it.
#[cfg(not(feature = "door"))]
pub fn inspected<E: ParentElement>(element: E, _: impl FnOnce() -> Native) -> E {
    element
}

#[cfg(feature = "door")]
pub fn never_inspected<E: ParentElement>(element: E) -> E {
    element.child(crate::ax::natives::mask())
}

#[cfg(not(feature = "door"))]
pub fn never_inspected<E: ParentElement>(element: E) -> E {
    element
}

/// A control a keyboard reaches with Tab and presses with Enter or Space, as
/// a pointer presses it. A pointer's press does not move focus to it, so
/// pressing it leaves the caret where it was. Reached by Tab, it shows it
/// in `color` (see [`focus_shown`]).
pub fn keyboard<E: StatefulInteractiveElement>(element: E, color: Hsla) -> E {
    focus_shown(element.focusable().tab_stop(true), color)
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

pub fn ring(color: Hsla) -> gpui_kit::BoxShadow {
    inset(color, 2.)
}

pub fn focus_ring(color: Hsla) -> Vec<gpui_kit::BoxShadow> {
    let beside = match color.l < 0.5 {
        true => gpui_kit::white(),
        false => gpui_kit::black(),
    };
    vec![inset(beside, 3.), ring(color)]
}

pub fn with_the_apps_ring(
    mut worn: gpui_kit::StyleRefinement,
    unfocused: &gpui_kit::StyleRefinement,
    cx: &App,
) -> gpui_kit::StyleRefinement {
    let marks_its_edge = worn.border_color.is_some() | worn.box_shadow.is_some();
    if marks_its_edge {
        let stands = worn.box_shadow.take().or(unfocused.box_shadow.clone());
        let mut shadows = stands.unwrap_or_default();
        shadows.retain(|shadow| !shadow.inset);
        shadows.extend(focus_ring(ink(cx)));
        worn.box_shadow = Some(shadows);
    }
    worn
}

pub const FIELD_MARK: f32 = 1.;

/// What a focused field wears inside its edge: [`FIELD_MARK`] pixels in `color`.
pub fn field_mark(color: Hsla) -> gpui_kit::BoxShadow {
    inset(color, FIELD_MARK)
}

fn inset(color: Hsla, spread: f32) -> gpui_kit::BoxShadow {
    gpui_kit::BoxShadow {
        color,
        offset: gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)),
        blur_radius: gpui_kit::px(0.),
        spread_radius: gpui_kit::px(spread),
        inset: true,
    }
}

/// The ink of the kit theme: the ring's colour where no shell palette is in
/// hand (a view's text field, a link).
pub fn ink(cx: &App) -> Hsla {
    gpui_kit::base::Theme::global(cx).tokens.colors.ring
}

/// The mark a control reached by the keyboard wears: the [`ring`] in
/// `color`, and the border in `color` too — gpui paints a border after an
/// inset shadow, so a 1px border in another colour would leave 1px of ring.
/// It is brought into sight as the keys come to it, where [`scrolls`] holds it.
pub fn focus_shown<E: InteractiveElement>(element: E, color: Hsla) -> E {
    let element = element.seen_by_keys();
    element.focus_visible(move |style| style.shadow(focus_ring(color)).border_color(color))
}

/// A scroller the keyboard reads: the arrows, Page Up and Page Down, Home
/// and End move it from any stop inside that takes none of them, and where
/// it holds no stop it is one itself while there is something to scroll to,
/// shown in `color` ([`focus_shown`]). It is `role`, called `name`
/// ([`Named::scroller_named`]).
pub fn scrolls<E: StatefulInteractiveElement>(
    element: E,
    role: Role,
    name: crate::locale::Words,
    color: Hsla,
) -> E {
    let element = element
        .scroller_named(role, name)
        .scroll_by_keys()
        .shows_what_keys_reach();
    focus_shown(element, color)
}

/// A composite the keyboard meets as one Tab stop, WAI-ARIA APG's roving
/// tabindex (the shell's tab lists and radio groups): the item `active` of
/// `count` tracks `stop` ([`roving_item`]); the arrows along
/// `orientation`, wrapping at the ends, and Home and End tell `pick` the
/// item they make active, and the next draw hands `stop` to it, so the
/// keys follow. Unmodified keys only. Assistive technology's Focus on the
/// composite puts the keys on its active item. With no item there is
/// nothing to hand the keys to, and the composite takes none.
pub fn roving<E: StatefulInteractiveElement>(
    element: E,
    stop: &FocusHandle,
    orientation: Orientation,
    [active, count]: [usize; 2],
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> E {
    let element = element.aria_orientation(orientation);
    if count == 0 {
        return element;
    }
    let stop = stop.clone();
    // the active item as of the last key, ahead of the draw that shows it
    let at = std::cell::Cell::new(active);
    let (back, next) = match orientation {
        Orientation::Horizontal => ("left", "right"),
        Orientation::Vertical => ("up", "down"),
    };
    element
        .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
            stop.focus(window, cx)
        })
        .on_key_down(move |event, window, cx| {
            let from = at.get();
            let to = match event.keystroke.key.as_str() {
                _ if event.keystroke.modifiers.modified() => return,
                key if key == next => (from + 1) % count,
                key if key == back => (from + count - 1) % count,
                "home" => 0,
                "end" => count - 1,
                _ => return,
            };
            cx.stop_propagation();
            if to != from {
                at.set(to);
                pick(to, window, cx);
            }
        })
}

/// An item of a [`roving`] composite: the active one tracks `stop`, the
/// composite's one Tab stop, and shows it in `color` ([`focus_shown`]);
/// the others take no focus. A pointer's press is the item's own, whichever
/// it is on, and moves no focus, as on [`keyboard`]'s control.
pub fn roving_item<E: InteractiveElement>(
    element: E,
    stop: Option<&FocusHandle>,
    color: Hsla,
) -> E {
    let element = element.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
    match stop {
        Some(stop) => focus_shown(element.track_focus(stop), color),
        None => element,
    }
}

/// The accessibility setters of any interactive element, kit widgets that
/// do not expose them included. A widget still draws its own role and name
/// over these when it renders; the states it leaves alone stay as set here.
pub fn aria<E: InteractiveElement>(mut element: E, set: impl FnOnce(Aria<'_>) -> Aria<'_>) -> E {
    set(Aria(element.interactivity()));
    element
}

/// The node properties gpui has no setter for, written onto the element's
/// own node from an `a11y_synthetic_children` closure. gpui runs it only for
/// an element with an id and a role. The view's aria mapper (`view_aria`) fills the
/// fields a view sets directly.
#[derive(Clone, Default, PartialEq)]
pub struct Patch {
    pub hidden: bool,
    pub modal: bool,
    pub live: Option<Live>,
    pub busy: bool,
    pub disabled: bool,
    pub required: bool,
    pub read_only: bool,
    pub invalid: Option<Invalid>,
    pub has_popup: Option<HasPopup>,
    pub current: Option<AriaCurrent>,
    /// `(id, description)`, each requested as `Action::CustomAction`.
    pub custom_actions: Vec<(i32, String)>,
    pub class_name: Option<&'static str>,
    pub fallback: bool,
}

impl Patch {
    /// Drawn, and met by no reader, nor anything in it.
    pub fn hidden(self) -> Self {
        Self {
            hidden: true,
            ..self
        }
    }

    /// A modal dialog boundary.
    pub fn modal(self) -> Self {
        Self {
            modal: true,
            ..self
        }
    }

    /// A live region: a change to its words is announced, `Polite` after
    /// what is being read, `Assertive` at once.
    pub fn live(self, live: Live) -> Self {
        Self {
            live: Some(live),
            ..self
        }
    }

    pub fn disabled(self) -> Self {
        Self {
            disabled: true,
            ..self
        }
    }

    /// Its form refuses it empty.
    pub fn required(self) -> Self {
        Self {
            required: true,
            ..self
        }
    }

    /// A field drawn with an error; its description says which.
    pub fn invalid(self) -> Self {
        Self {
            invalid: Some(Invalid::True),
            ..self
        }
    }

    /// What its press opens: a menu, a dialog.
    pub fn has_popup(self, popup: HasPopup) -> Self {
        Self {
            has_popup: Some(popup),
            ..self
        }
    }

    /// Work it started is in flight ("Creating…").
    pub fn busy(self) -> Self {
        Self { busy: true, ..self }
    }

    /// One of the door's classes: [`AX_PRIVATE`], [`AX_WHOLE`] or [`AX_LEAVING`].
    pub fn class_name(self, class_name: &'static str) -> Self {
        Self {
            class_name: Some(class_name),
            ..self
        }
    }

    /// A box that holds the keys only when nothing inside it does (a
    /// window's root): the app focuses it, Tab never lands on it, so it
    /// offers assistive technology no focus the keyboard cannot reach
    /// either. gpui offers one on every element that tracks a handle.
    pub fn keys_fallback(self) -> Self {
        Self {
            fallback: true,
            ..self
        }
    }

    /// Installs the closure on `element`.
    pub fn on<E: InteractiveElement>(self, element: E) -> E {
        if self == Self::default() {
            return element;
        }
        aria(element, |node| {
            node.a11y_synthetic_children(move |tree| {
                let node = tree.parent_node();
                if self.hidden {
                    node.set_hidden();
                }
                if self.modal {
                    node.set_modal();
                }
                if let Some(live) = self.live {
                    node.set_live(live);
                }
                if self.busy {
                    node.set_busy();
                }
                if self.disabled {
                    node.set_disabled();
                }
                if self.required {
                    node.set_required();
                }
                if self.read_only {
                    // its text is not changed, so it offers no change
                    node.set_read_only();
                    node.remove_action(gpui_kit::accesskit::Action::SetValue);
                }
                if let Some(invalid) = self.invalid {
                    node.set_invalid(invalid);
                }
                if let Some(popup) = self.has_popup {
                    node.set_has_popup(popup);
                }
                if let Some(current) = self.current {
                    node.set_aria_current(current);
                }
                if !self.custom_actions.is_empty() {
                    node.set_custom_actions(
                        self.custom_actions
                            .into_iter()
                            .map(|(id, description)| CustomAction {
                                id,
                                description: description.into(),
                            })
                            .collect::<Vec<_>>(),
                    );
                }
                if let Some(class_name) = self.class_name {
                    node.set_class_name(class_name);
                }
                if self.fallback {
                    node.remove_action(gpui_kit::accesskit::Action::Focus);
                }
            })
        })
    }
}

/// What is still drawn while it goes: the page a step away, a sheet let down, a node on its way
/// out. No reader meets it, so what came in its place is the screen at once, title and all.
/// `element` has an id.
pub fn leaving<E: StatefulInteractiveElement>(element: E) -> E {
    Patch::default()
        .hidden()
        .class_name(AX_LEAVING)
        .on(element.role(Role::Group))
}

/// Marks the element's accessible node as a modal dialog boundary.
pub fn modal<E: InteractiveElement>(element: E) -> E {
    Patch::default().modal().on(element)
}

/// Words assistive technology announces as they appear and change: the
/// element's name and its value (AT-SPI, UIA and, since accesskit_macos
/// 0.27, macOS speak the name; a `Label`-role node takes its name from its
/// value), in a live region. The caller draws the words as bare text, so
/// they are read once.
pub fn live<E: StatefulInteractiveElement + ParentElement>(
    element: E,
    role: Role,
    live: Live,
    words: crate::locale::Words,
) -> E {
    Patch::default().live(live).on(element
        .control(role, words.clone())
        .aria_value(SharedString::from(words)))
}

/// An element's accessibility properties, reached through its interactivity.
pub struct Aria<'a>(&'a mut Interactivity);

impl InteractiveElement for Aria<'_> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0
    }
}

impl StatefulInteractiveElement for Aria<'_> {}

/// A text field as assistive technology meets it: one node that holds the
/// keys and says its text, the caret and what is selected. `pixels` draws the
/// words of `state` and nothing else. The caller gives the node its role, its
/// name and what else is said of it. A list the field walks stands beside it,
/// and its picked row claims the keys' place with `aria_active_descendant_of`.
/// It is brought into sight as the keys come to it, where [`scrolls`] holds it.
pub fn text_field<M: InputModeKind>(
    id: impl Into<ElementId>,
    state: &Entity<InputBaseState<M>>,
    pixels: impl IntoElement,
) -> TextField<M> {
    TextField {
        state: state.clone(),
        element: div().id(id).w_full().child(pixels).seen_by_keys(),
    }
}

#[derive(IntoElement)]
pub struct TextField<M: InputModeKind> {
    state: Entity<InputBaseState<M>>,
    element: Stateful<Div>,
}

impl<M: InputModeKind> InteractiveElement for TextField<M> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.element.interactivity()
    }
}

impl<M: InputModeKind> StatefulInteractiveElement for TextField<M> {}

impl<M: InputModeKind> Styled for TextField<M> {
    fn style(&mut self) -> &mut gpui_kit::StyleRefinement {
        self.element.style()
    }
}

impl<M: InputModeKind> ParentElement for TextField<M> {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui_kit::AnyElement>) {
        self.element.extend(elements)
    }
}

impl<M: InputModeKind> RenderOnce for TextField<M> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        field_node(self.element, &self.state, window, cx)
    }
}

/// `element` as the node of `state`'s field: gpui says who has the keys of the
/// element that tracks their handle, so that element is the one with the role.
pub fn field_node<M: InputModeKind>(
    element: Stateful<Div>,
    state: &Entity<InputBaseState<M>>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    state.update(cx, |state, _| {
        state.hold_keys(true);
        state.set_accessibility(InputAccessibility::new(None));
    });
    InputBaseState::keys(state, element, window, cx)
}

/// The box of a [`text_field`] while the field is focused (`focused`),
/// however it got there — a caret alone is too faint a mark for where typing
/// goes: [`FIELD_MARK`] pixels inside its edge in `color`, and the border
/// too, so a field with a 1px border shows exactly its border in `color`.
pub fn around_field<E: Styled>(element: E, focused: bool, color: Hsla) -> E {
    match focused {
        true => element.shadow(vec![field_mark(color)]).border_color(color),
        false => element,
    }
}

/// The class of a node whose value is private, and its name too unless it
/// is a text field (a field's name is its label): the app's test door masks
/// them before they leave the process. Assistive technology still reads
/// them — they are on the screen.
pub const AX_PRIVATE: &str = "ax_private";

/// Class name of a node whose name the AX tree gives whole, past its
/// length cap: a code an agent must read back in full.
pub const AX_WHOLE: &str = "ax_whole";

/// Class name of a node still drawn while it goes ([`leaving`]): the words
/// in it are nobody's to say (AX-125).
pub(crate) const AX_LEAVING: &str = "ax_leaving";

pub(crate) const SAID_OTHERWISE: &str = "said-otherwise";

/// Words drawn short (`5m`, initials, `⌘K`, `‹ Networks`) inside a control or a label that
/// says them in full, a mark's by the name it stands for, or a tip's beside the
/// control whose name it draws: AX-125 asks nothing of them. Never of words no
/// node there says.
pub fn said_otherwise<E: InteractiveElement>(element: E) -> E {
    element.debug_selector(|| SAID_OTHERWISE.to_owned())
}

/// Marks the element's accessible node [`AX_WHOLE`]: a code or fingerprint
/// compared by eye.
pub fn whole<E: InteractiveElement>(element: E) -> E {
    Patch::default().class_name(AX_WHOLE).on(element)
}

/// Marks the element's accessible node [`AX_PRIVATE`]: the recovery phrase.
pub fn private<E: InteractiveElement + ParentElement>(element: E) -> E {
    Patch::default()
        .class_name(AX_PRIVATE)
        .on(never_inspected(element))
}

type Downs = Vec<(String, Option<WeakFocusHandle>)>;

#[derive(Clone, Default)]
pub struct HeldKeys(std::rc::Rc<std::cell::RefCell<Downs>>);

impl HeldKeys {
    pub fn on<E: InteractiveElement>(&self, element: E) -> E {
        let (downs, ups) = (self.0.clone(), self.0.clone());
        element
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke.key;
                if key != "enter" && key != "space" {
                    return;
                }
                let focus = window.focused(cx).map(|handle| handle.downgrade());
                let mut downs = downs.borrow_mut();
                let began = downs.iter().position(|(down, _)| down == key);
                match (event.is_held, began) {
                    (false, Some(at)) => downs[at].1 = focus,
                    (false, None) => downs.push((key.clone(), focus)),
                    (true, Some(at)) if downs[at].1 != focus => window.prevent_default(),
                    (true, _) => {}
                }
            })
            .capture_key_up(move |event: &KeyUpEvent, _, _| {
                ups.borrow_mut()
                    .retain(|(down, _)| *down != event.keystroke.key);
            })
    }
}

#[cfg(test)]
mod tests;
