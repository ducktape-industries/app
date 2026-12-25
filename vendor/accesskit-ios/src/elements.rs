//! What VoiceOver meets in a tree: which nodes are elements, in what order, with what words, and when
//! a new tree is a new screen. It reads the tree alone, so it runs and is tested on any machine.

use accesskit::{Action, Point, Rect, Role};
use accesskit_consumer::{
    FilterResult, Node as NodeRef, NodeId as FullNodeId, TreeState, common_filter as filter,
};
use std::{borrow::Cow, collections::HashMap, iter::successors};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// The node itself: an element, or the container of what is in it.
    Node,
    /// The words and the press of a node that is also a container, met before what is in it.
    Words,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ElementId {
    pub(crate) node: FullNodeId,
    pub(crate) part: Part,
}

impl ElementId {
    pub(crate) fn node(node: FullNodeId) -> Self {
        let part = Part::Node;
        Self { node, part }
    }

    fn words(node: FullNodeId) -> Self {
        let part = Part::Words;
        Self { node, part }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Element,
    Container { speaks: bool },
}

#[derive(Debug)]
struct Placed {
    kind: Kind,
    container: Option<FullNodeId>,
    held: Vec<ElementId>,
    words: Option<String>,
    bounds: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Met {
    Element(ElementId),
    /// A native view of the app's own, by its place in the list `Elements::new` was given.
    Native(usize),
}

#[derive(Debug, Default)]
pub(crate) struct Elements {
    top: Vec<Met>,
    placed: HashMap<FullNodeId, Placed>,
    order: Vec<(ElementId, Option<Rect>)>,
    modal: Option<FullNodeId>,
    headings: Vec<FullNodeId>,
}

#[derive(Debug)]
struct Draft {
    id: FullNodeId,
    kind: Kind,
    acts: bool,
    heading: bool,
    words: Option<String>,
    bounds: Option<Rect>,
    in_view: Option<Rect>,
    held: Vec<Draft>,
}

impl Elements {
    /// `native` is where the app's visible native views are, in the tree's own coordinates.
    pub(crate) fn new(state: &TreeState, native: &[Rect]) -> Self {
        let root = state.root();
        let modal = last_modal(root);
        let around = root.bounding_box();
        let drafts = match modal {
            Some(modal) => draft(modal, around).into_iter().collect(),
            None => drafts_in(root, around),
        };
        let mut elements = Self {
            modal: modal.map(|node| node.id()),
            ..Self::default()
        };
        elements.stand(drafts, native, modal.and_then(|node| node.bounding_box()));
        elements
    }

    fn stand(&mut self, drafts: Vec<Draft>, native: &[Rect], modal: Option<Rect>) {
        let mut drafts = drafts;
        let mut views: Vec<(usize, Rect)> = Vec::new();
        for (index, view) in native.iter().enumerate() {
            let covered = modal.is_some_and(|modal| !modal.contains(middle(*view)));
            if !covered {
                views.push((index, *view));
                drafts = opened(drafts, middle(*view));
            }
        }
        let mut entries: Vec<(Met, Option<Rect>)> = Vec::new();
        for draft in drafts {
            let bounds = draft.bounds;
            entries.push((Met::Element(self.place(draft, None)), bounds));
        }
        for (index, view) in views {
            let below = |(_, bounds): &(Met, Option<Rect>)| bounds.is_some_and(|b| b.y0 >= view.y0);
            let at = entries.iter().position(below).unwrap_or(entries.len());
            entries.insert(at, (Met::Native(index), Some(view)));
        }
        self.top = entries.into_iter().map(|(met, _)| met).collect();
    }

    fn place(&mut self, draft: Draft, container: Option<FullNodeId>) -> ElementId {
        let id = draft.id;
        let element = match draft.kind {
            Kind::Element => Some(ElementId::node(id)),
            Kind::Container { speaks: true } => Some(ElementId::words(id)),
            Kind::Container { speaks: false } => None,
        };
        if let Some(element) = element {
            self.order.push((element, draft.in_view));
            if draft.heading {
                self.headings.push(id);
            }
        }
        let mut held = Vec::new();
        if draft.kind == (Kind::Container { speaks: true }) {
            held.push(ElementId::words(id));
        }
        for child in draft.held {
            held.push(self.place(child, Some(id)));
        }
        let placed = Placed {
            kind: draft.kind,
            container,
            held,
            words: draft.words,
            bounds: draft.bounds,
        };
        self.placed.insert(id, placed);
        ElementId::node(id)
    }

    pub(crate) fn top(&self) -> &[Met] {
        &self.top
    }

    /// The elements that stand directly in a container, itself in none of them unless it speaks.
    pub(crate) fn held_by(&self, id: ElementId) -> &[ElementId] {
        match self.placed.get(&id.node) {
            Some(placed) if id.part == Part::Node => &placed.held,
            _ => &[],
        }
    }

    /// The container an element stands in, or `None` when it stands in the view.
    pub(crate) fn container_of(&self, id: ElementId) -> Option<ElementId> {
        match id.part {
            Part::Words => Some(ElementId::node(id.node)),
            Part::Node => (self.placed.get(&id.node)?.container).map(ElementId::node),
        }
    }

    pub(crate) fn stands(&self, id: ElementId) -> bool {
        self.placed.contains_key(&id.node) && (id.part == Part::Node || self.is_element(id))
    }

    pub(crate) fn is_element(&self, id: ElementId) -> bool {
        self.element(id.node) == Some(id)
    }

    fn element(&self, node: FullNodeId) -> Option<ElementId> {
        match self.placed.get(&node)?.kind {
            Kind::Element => Some(ElementId::node(node)),
            Kind::Container { speaks: true } => Some(ElementId::words(node)),
            Kind::Container { speaks: false } => None,
        }
    }

    /// The element that stands for a node: its own, or that of the one its words went into.
    pub(crate) fn element_for(&self, node: NodeRef) -> Option<ElementId> {
        successors(Some(node), |node| node.parent())
            .find(|node| self.placed.contains_key(&node.id()))
            .and_then(|node| self.element(node.id()))
    }

    /// What is said for `id`: an element's words, or a container's name.
    pub(crate) fn words(&self, id: ElementId) -> Option<&str> {
        let placed = self.placed.get(&id.node)?;
        let said_by_its_own_element =
            id.part == Part::Node && placed.kind == Kind::Container { speaks: true };
        match said_by_its_own_element {
            true => None,
            false => placed.words.as_deref(),
        }
    }

    /// Where an element is, or what it is in when it says nothing of its own place.
    pub(crate) fn bounds(&self, id: ElementId) -> Option<Rect> {
        self.placed.get(&id.node)?.bounds
    }

    /// The element in front at `point`. One a scroller's edge hides is met there by no finger, nor one
    /// that says nothing of where it is, as a link in a text, which would stand before the text.
    pub(crate) fn at(&self, point: Point) -> Option<ElementId> {
        let there = |(_, in_view): &&(ElementId, Option<Rect>)| {
            in_view.is_some_and(|in_view| in_view.contains(point))
        };
        (self.order.iter().rev().find(there)).map(|(id, _)| *id)
    }

    /// What the reader is taken to when this screen comes up: its title, else its first element.
    pub(crate) fn opening(&self) -> Option<ElementId> {
        let title = self.headings.first().and_then(|title| self.element(*title));
        title.or_else(|| self.order.first().map(|(id, _)| *id))
    }

    pub(crate) fn modal(&self) -> Option<FullNodeId> {
        self.modal
    }

    /// Whether anything stands elsewhere, or as something else, than in `last`.
    pub(crate) fn moved_from(&self, last: &Self) -> bool {
        self.top != last.top
            || self.order != last.order
            || (self.order.iter()).any(|(id, _)| self.container_of(*id) != last.container_of(*id))
    }

    /// Whether this is another screen than `last`: a modal one opened or closed, the title gave way to
    /// one that was not there, or the title says something else over other content. `edited` is the text
    /// input that has the keyboard: while it stands it is the same screen, whatever is headed by what is
    /// typed, as the results of a search are.
    pub(crate) fn is_another_screen_than(&self, last: &Self, edited: Option<FullNodeId>) -> bool {
        if self.modal != last.modal {
            return true;
        }
        let edited = edited.and_then(|node| self.element(node));
        if edited.is_some_and(|field| last.is_element(field)) {
            return false;
        }
        let (Some(now), Some(then)) = (self.headings.first(), last.headings.first()) else {
            return false;
        };
        if now != then {
            return !self.headings.contains(then) && !last.headings.contains(now);
        }
        let said = |elements: &Self| elements.placed.get(now).and_then(|it| it.words.clone());
        let stayed = (last.order.iter()).filter(|(id, _)| self.is_element(*id));
        said(self) != said(last) && 2 * stayed.count() < last.order.len()
    }
}

fn middle(rect: Rect) -> Point {
    Point::new((rect.x0 + rect.x1) / 2., (rect.y0 + rect.y1) / 2.)
}

fn last_modal(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let mut last = None;
    let mut ahead = vec![node];
    while let Some(node) = ahead.pop() {
        if node.is_modal() {
            last = Some(node);
        }
        ahead.extend(node.filtered_children(filter).rev());
    }
    last
}

/// Takes what holds `point` apart, so that a native view there can stand between its elements: UIKit
/// looks for a view only among the elements of the view it is in.
fn opened(drafts: Vec<Draft>, point: Point) -> Vec<Draft> {
    let mut flat = Vec::with_capacity(drafts.len());
    for mut draft in drafts {
        let holds = draft.bounds.is_some_and(|bounds| bounds.contains(point));
        if !holds || draft.held.is_empty() {
            flat.push(draft);
            continue;
        }
        let held = opened(std::mem::take(&mut draft.held), point);
        if draft.kind == (Kind::Container { speaks: true }) {
            draft.kind = Kind::Element;
            flat.push(draft);
        }
        flat.extend(held);
    }
    flat
}

fn drafts_in(node: NodeRef, around: Option<Rect>) -> Vec<Draft> {
    node.filtered_children(filter)
        .filter_map(|child| draft(child, around))
        .collect()
}

fn draft(node: NodeRef, around: Option<Rect>) -> Option<Draft> {
    let role = node.role();
    let bounds = node.bounding_box().or(around);
    let mut held = drafts_in(node, bounds);
    let mut words = own_words(&node);
    let acts = !only_holds(role) && acts(&node);
    let heading = role == Role::Heading;
    let speaks = !only_holds(role)
        && (acts
            || stands_for_its_content(role)
            || (words.is_some() && (heading || is_an_item(role)))
            || words
                .as_deref()
                .is_some_and(|words| is_text_around(words, &held)));
    if speaks {
        if words.is_none() {
            words = joined(&held);
        }
        held = match stands_for_its_content(role) {
            true => kept(held, &|inner: &Draft| inner.acts),
            false => {
                let said = squashed(words.as_deref().unwrap_or_default());
                let repeats = |inner: &Draft| {
                    (inner.words.as_deref()).is_none_or(|words| said.contains(&*squashed(words)))
                };
                kept(held, &|inner: &Draft| {
                    inner.acts || inner.heading || !repeats(inner)
                })
            }
        };
    }
    let kind = match (held.is_empty(), speaks) {
        (true, _) if words.is_none() && !acts => return None,
        (true, _) => Kind::Element,
        (false, speaks) => Kind::Container {
            speaks: speaks && (acts || words.is_some()),
        },
    };
    if kind == (Kind::Container { speaks: false }) {
        words = words.filter(|words| !says_any(words, &held));
    }
    Some(Draft {
        id: node.id(),
        kind,
        acts,
        heading,
        words,
        bounds,
        in_view: (node.bounding_box()).and_then(|bounds| in_view(node, bounds)),
        held,
    })
}

/// What the scrollers around a node leave of it to see.
fn in_view(node: NodeRef, bounds: Rect) -> Option<Rect> {
    let left = successors(node.parent(), |node| node.parent())
        .filter(|around| around.clips_children())
        .filter_map(|around| around.bounding_box())
        .fold(bounds, |left, edge| left.intersect(edge));
    (!left.is_empty()).then_some(left)
}

/// The words a node has of its own, never those of what is in it.
pub(crate) fn own_words(node: &NodeRef) -> Option<String> {
    let words = match node.label_comes_from_value() {
        true => node.value().or_else(|| node.label()),
        false => node.label(),
    };
    words.filter(|words| !words.trim().is_empty())
}

const PRESSES: [Action; 9] = [
    Action::Click,
    Action::Increment,
    Action::Decrement,
    Action::Expand,
    Action::Collapse,
    Action::CustomAction,
    Action::ReplaceSelectedText,
    Action::SetTextSelection,
    Action::SetValue,
];

fn acts(node: &NodeRef) -> bool {
    node.is_text_input()
        || node.toggled().is_some()
        || node.numeric_value().is_some()
        || PRESSES
            .iter()
            .any(|action| node.supports_action(*action, &filter))
}

/// A control, a picture or a run of words: the plain words drawn in it are its own.
fn stands_for_its_content(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::DefaultButton
            | Role::DisclosureTriangle
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Tab
            | Role::Link
            | Role::Slider
            | Role::SpinButton
            | Role::ProgressIndicator
            | Role::Meter
            | Role::Image
            | Role::Label
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::DateInput
            | Role::DateTimeInput
            | Role::WeekInput
            | Role::MonthInput
            | Role::TimeInput
            | Role::EmailInput
            | Role::NumberInput
            | Role::PasswordInput
            | Role::PhoneNumberInput
            | Role::UrlInput
    )
}

/// One of a list, read whole at one stop.
fn is_an_item(role: Role) -> bool {
    matches!(role, Role::ListItem | Role::ListBoxOption | Role::TreeItem)
}

/// Only a place for other things: a press it hears is not one a person makes (a sheet's panel hears
/// one so that its scrim does not).
fn only_holds(role: Role) -> bool {
    matches!(
        role,
        Role::Window
            | Role::Dialog
            | Role::AlertDialog
            | Role::List
            | Role::ListBox
            | Role::DescriptionList
            | Role::Tree
            | Role::TreeGrid
            | Role::Grid
            | Role::ListGrid
            | Role::Table
            | Role::Menu
            | Role::MenuBar
            | Role::MenuListPopup
            | Role::TabList
            | Role::TabPanel
            | Role::RadioGroup
            | Role::Toolbar
            | Role::Log
            | Role::Feed
            | Role::Document
            | Role::Application
            | Role::RootWebArea
            | Role::WebView
            | Role::ScrollView
            | Role::Pane
            | Role::Banner
            | Role::Complementary
            | Role::ContentInfo
            | Role::Footer
            | Role::Header
            | Role::Form
            | Role::Main
            | Role::Navigation
            | Role::Region
            | Role::Search
    )
}

fn kept(drafts: Vec<Draft>, keep: &impl Fn(&Draft) -> bool) -> Vec<Draft> {
    let mut left = Vec::with_capacity(drafts.len());
    for mut draft in drafts {
        draft.held = kept(draft.held, keep);
        let element = match draft.kind {
            Kind::Element => true,
            Kind::Container { speaks } => {
                if draft.held.is_empty() && speaks {
                    draft.kind = Kind::Element;
                }
                draft.held.is_empty() && speaks
            }
        };
        if !draft.held.is_empty() || (element && keep(&draft)) {
            left.push(draft);
        }
    }
    left
}

fn pieces<'a>(drafts: &'a [Draft], found: &mut Vec<Cow<'a, str>>) {
    for draft in drafts {
        let element = !matches!(draft.kind, Kind::Container { speaks: false });
        if element && let Some(words) = &draft.words {
            found.push(squashed(words));
        }
        pieces(&draft.held, found);
    }
}

fn joined(drafts: &[Draft]) -> Option<String> {
    let mut found = Vec::new();
    pieces(drafts, &mut found);
    (!found.is_empty()).then(|| found.join(", "))
}

fn says_any(words: &str, drafts: &[Draft]) -> bool {
    let mut found = Vec::new();
    pieces(drafts, &mut found);
    let words = squashed(words);
    found.iter().any(|piece| words.contains(&**piece))
}

/// Whether `words` are a text what is held is a piece of, with more to say than its pieces.
fn is_text_around(words: &str, drafts: &[Draft]) -> bool {
    let mut found = Vec::new();
    pieces(drafts, &mut found);
    let mut rest = squashed(words).into_owned();
    let mut holds_one = false;
    for piece in &found {
        if let Some(at) = rest.find(&**piece) {
            rest.replace_range(at..at + piece.len(), " ");
            holds_one = true;
        }
    }
    holds_one && rest.contains(char::is_alphanumeric)
}

fn squashed(words: &str) -> Cow<'_, str> {
    let tidy = !words.starts_with(char::is_whitespace)
        && !words.ends_with(char::is_whitespace)
        && !words.contains("  ")
        && !words.contains(|c: char| c.is_whitespace() && c != ' ');
    match tidy {
        true => Cow::Borrowed(words),
        false => Cow::Owned(words.split_whitespace().collect::<Vec<_>>().join(" ")),
    }
}

/// The words of a live node that something live around it does not already say.
pub(crate) fn announced(node: &NodeRef) -> Option<String> {
    let words = own_words(node)?;
    let said = squashed(&words);
    let around = successors(node.parent(), |node| node.parent())
        .take_while(|around| around.live() != accesskit::Live::Off)
        .filter(|around| filter(around) == FilterResult::Include)
        .filter_map(|around| own_words(&around))
        .any(|around| squashed(&around).contains(&*said));
    (!around).then(|| words.clone())
}

#[cfg(test)]
#[path = "elements/tests.rs"]
mod tests;
