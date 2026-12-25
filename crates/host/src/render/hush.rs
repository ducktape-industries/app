//! What of a view is read as a part of something else and not again by itself (AX-126): the words and
//! marks drawn in a button, a tick or a meter, and the text a heading, a status or a cell has said.

use super::*;
use gpui_kit::Role;

/// What the nodes being drawn stand in, as a reader has heard it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Within {
    #[default]
    Open,
    /// One thing: nothing drawn in it is a thing of its own but a control and what speaks up by
    /// itself.
    One,
    /// A line said whole: a text that is the whole of it was heard.
    Line(SharedString),
    /// A message told as it changes, or a row or a cell its view says in words of its own: a text
    /// whose words are a part of it was heard.
    Told(SharedString),
}

fn is_one_thing(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::DefaultButton
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Tab
            | Role::ListBoxOption
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::MenuListOption
            | Role::Image
            | Role::ProgressIndicator
            | Role::Meter
            | Role::Slider
            | Role::Splitter
            | Role::ScrollBar
    )
}

fn is_a_line(role: Role) -> bool {
    matches!(
        role,
        Role::Heading
            | Role::Link
            | Role::Row
            | Role::Cell
            | Role::GridCell
            | Role::ColumnHeader
            | Role::RowHeader
            | Role::TreeItem
            | Role::Article
            | Role::Tooltip
    )
}

fn is_a_message(role: Role) -> bool {
    matches!(role, Role::Status | Role::Alert)
}

/// A line that sums up what it holds where its view names it. A [`Role::GridCell`] is none: a room's
/// message is one, and is read paragraph by paragraph.
fn sums_up(role: Role) -> bool {
    matches!(
        role,
        Role::Row
            | Role::Cell
            | Role::ColumnHeader
            | Role::RowHeader
            | Role::TreeItem
            | Role::Article
    )
}

fn holds_words(said: &str, words: &str) -> bool {
    let ends_there = |beside: Option<char>| !beside.is_some_and(char::is_alphanumeric);
    said.match_indices(words).any(|(at, _)| {
        ends_there(said[..at].chars().next_back())
            && ends_there(said[at + words.len()..].chars().next())
    })
}

impl ViewTree {
    /// Whether `node` is `invisible()`: it keeps its room, or is shown under the pointer alone.
    pub(super) fn is_drawn_unseen(&self, node: &wire::Node) -> bool {
        let hidden = Some(gpui_kit::Visibility::Hidden);
        (node.style()).is_some_and(|style| self.styles[style].visibility == hidden)
    }

    /// Whether `node` is a node of its own to a reader.
    pub(super) fn is_heard(&self, node: &wire::Node) -> bool {
        !self.unseen && !self.within.has_said(node)
    }

    /// `handle` as a stop of the Tab key, where what is drawn can be seen.
    pub(super) fn tabbed(
        &self,
        handle: gpui_kit::FocusHandle,
        interactivity: &wire::Interactivity,
    ) -> gpui_kit::FocusHandle {
        let is_a_stop = interactivity
            .tab_stop
            .unwrap_or(interactivity.tab_index.is_some());
        handle
            .tab_stop(is_a_stop && !self.unseen)
            .tab_index(interactivity.tab_index.map_or(0, |index| index as isize))
    }
}

/// Whether what `role` holds is its name where it has none: a list, a menu, a group or a dialog is
/// named by its view, since its name is heard before every row of it.
pub(super) fn is_named_by_its_words(role: Role, interactivity: &wire::Interactivity) -> bool {
    interactivity.on_click.is_some()
        || is_one_thing(role)
        || is_a_line(role)
        || is_a_message(role)
        || role == Role::Label
}

fn takes_a_press(interactivity: &wire::Interactivity) -> bool {
    interactivity.focusable
        || interactivity.focus_handle.is_some()
        || interactivity.on_click.is_some()
        || !interactivity.aria.actions.is_empty()
}

/// Whether a reader hears it as it changes, wherever they are: a button says "Copied" so.
fn speaks_up(interactivity: &wire::Interactivity) -> bool {
    interactivity.role.is_some_and(is_a_message) || interactivity.aria.live.is_some()
}

fn words(node: &wire::Node) -> Option<&str> {
    match node {
        wire::Node::Text(view_wire::TextNode { content, .. })
        | wire::Node::RichText { text: content, .. } => Some(content),
        wire::Node::Image { label, .. } | wire::Node::Svg { label, .. } => label.as_deref(),
        _ => {
            let interactivity = node.interactivity()?;
            let label = interactivity.aria.label.as_ref()?;
            (interactivity.role == Some(Role::Label)).then_some(label.as_str())
        }
    }
}

impl Within {
    /// Whether `node` was heard with what it stands in.
    pub(super) fn has_said(&self, node: &wire::Node) -> bool {
        if node.interactivity().is_some_and(takes_a_press) || super::heirs::has_links(node) {
            return false;
        }
        let words = || words(node).map(str::trim).filter(|words| !words.is_empty());
        match self {
            Self::Open => false,
            Self::One => !node.interactivity().is_some_and(speaks_up),
            Self::Line(said) => words() == Some(said.trim()),
            Self::Told(said) => words().is_some_and(|words| holds_words(said, words)),
        }
    }

    /// What the children of `node`, itself drawn in this, stand in.
    pub(super) fn inside(&self, node: &wire::Node) -> Self {
        let interactivity = node.interactivity().unwrap_or(wire::Interactivity::none());
        let Some(role) = interactivity.role.filter(|_| *self != Self::One) else {
            return self.clone();
        };
        let aria = &interactivity.aria;
        let said = || {
            let words = aria.value.clone().or_else(|| aria.label.clone());
            words.or_else(|| accessibility::descendant_text(node).map(SharedString::from))
        };
        let line = || {
            let words = aria.label.clone();
            words.or_else(|| accessibility::descendant_text(node).map(SharedString::from))
        };
        match role {
            role if is_one_thing(role) => Self::One,
            Role::Label if aria.label.is_some() || aria.value.is_some() => Self::One,
            role if sums_up(role) && aria.label.is_some() => line().map_or(Self::Open, Self::Told),
            role if is_a_line(role) => line().map_or(Self::Open, Self::Line),
            role if is_a_message(role) => said().map_or(Self::Open, Self::Told),
            _ => self.clone(),
        }
    }
}
