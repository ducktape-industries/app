//! The app's help, in a window on the desk: how to open a program, how the
//! windows and the bar (or the sidebar) work, the account, and the keys,
//! in the words of the layout the prefs pick. A new account, or a founder
//! once the team started, opens on it, greeted, in front; ⌘/, ⌘K's Help
//! and the empty desk's Help bring it back.

use super::*;
use crate::a11y::Control as _;

const CHORDED: [(&str, &str); 6] = [
    ("New window", "N"),
    ("Search", "K"),
    ("Help", "/"),
    ("Fill window", "⇧↩"),
    ("Move or size window", "⇧M"),
    ("Keep on top", "⇧T"),
];

pub(crate) fn chords() -> Vec<(String, String)> {
    CHORDED
        .iter()
        .map(|(name, key)| ((*name).to_owned(), chord_label(key)))
        .collect()
}

pub(super) fn help_view(
    welcome: bool,
    look: design::Look,
    dark: bool,
    layout: crate::backend::Layout,
    on_top: bool,
) -> gpui_kit::AnyElement {
    use super::ink::*;
    use gpui_kit::*;
    let side = layout == crate::backend::Layout::Sidebar;
    let ink = Ink::of(look, dark);
    let section = |id: &'static str, title: &'static str| {
        mono(400, 12.)
            .text_color(ink.muted)
            .pt(px(28.))
            .pb(px(8.))
            .child(words(id, title))
    };
    let lines = |section: &'static str, texts: Vec<String>| {
        texts.into_iter().enumerate().map(move |(n, text)| {
            let id = SharedString::from(format!("{section}/{n}"));
            div().pb(px(6.)).child(note(id, text, ink.ink))
        })
    };
    let (lists, chrome_line) = chrome_words(layout);
    let what_ducktape_is = "Ducktape is a shared workspace where people and agents work \
         together on one network. Everyone there works under the same rules, the programs \
         the network runs, and what is said, written and decided stays on the network your \
         team runs.";
    let (heading, lead_text) = match welcome {
        true => (
            "Welcome to Ducktape",
            format!("Your account is ready. {what_ducktape_is} {lists}"),
        ),
        false => ("Ducktape help", format!("{what_ducktape_is} {lists}")),
    };
    let (chrome, chrome_title) = match side {
        false => ("the bar", "THE BAR"),
        true => ("the column", "THE SIDEBAR"),
    };
    let (n, k, w) = (chord_label("N"), chord_label("K"), chord_label("W"));
    let open = [
        format!(
            "Click a program's name in {chrome}. It opens in the window you are \
                 in if that one is empty, brings its window to the front if it \
                 is already open, and otherwise opens a window of its own."
        ),
        format!(
            "{n} opens an empty window: type part of a program's name, pick it \
                 with ↑↓ and open it with ↵."
        ),
        format!(
            "{k} searches programs, networks and actions from anywhere. Tab there, or {}, \
                 switches it to Ask: what you type goes to an agent as a new quickchat.",
            chord_label("E")
        ),
    ];
    let windows = [
        "Drag a title bar to move a window, and any edge or corner to size it. \
             Double-click a title bar to fill the desk; again to put it back."
            .to_owned(),
        "In a title bar, + opens another window of the same program, the \
             arrow moves the window out into one of its own (its arrow brings it \
             back), and × closes it."
            .to_owned(),
        format!(
            "{} fills the desk with the window you are in; {} lets the arrows \
                 move it ({} sizes it).",
            chord_label("⇧↩"),
            chord_label("⇧M"),
            match super::keys::mac_labels() {
                true => "⌥",
                false => "Alt",
            }
        ),
        format!(
            "{} snaps the window you are in to the left, right, top or bottom \
                 half of the desk.",
            snap_label()
        ),
        format!(
            "While Fill is on, whichever window comes forward fills the desk; \
                 Restore or {} puts every window back.",
            chord_label("⇧↩")
        ),
    ];
    let bar = [
        chrome_line,
        format!(
            "Shift-click a program's name, or press Shift+{} on it, to show it \
                 in the window you are in.",
            super::pane_hold::keep_key()
        ),
    ];
    let account = [
        format!(
            "The key that signs for you is kept by this device's system. The \
                 account menu, {} your name, holds the rest:",
            match side {
                false => "under",
                true => "above",
            }
        ),
        "Add a device… signs another device in to this account: type the code \
             it shows, and approve only if both show the same fingerprint."
            .to_owned(),
        "Make a recovery key… writes down words that get you back in if you \
             lose every device. Keep them on paper, somewhere safe."
            .to_owned(),
        "Lock puts this device's key away until you unlock it. The node menu's Use … \
             moves to another node of this network; Manage networks… forgets one."
            .to_owned(),
    ];
    let keys = [
        Some((n, "An empty window: type to find a program for it")),
        Some((k, "Search programs, networks and actions")),
        Some((w, "Close the window")),
        Some((chord_label("`"), "The next window")),
        Some((chord_label("1–9"), "A window by its place")),
        Some((network_label(), "A network by its place in your networks")),
        Some((chord_label("⇧↩"), "Fill the desk with this window")),
        Some((chord_label("⇧M"), "Move this window with the arrows")),
        Some((snap_label(), "Snap this window to half the desk")),
        Some((
            text_size_label(),
            "This window's text larger, smaller, or back to Settings' text size",
        )),
        on_top.then(|| (chord_label("⇧T"), "Keep this window above other apps")),
        Some((chord_label("/"), "This help")),
        Some(("Esc".to_owned(), "Close search, a menu or settings")),
        Some((
            "Esc, then Tab".to_owned(),
            "In a text editor, move on (Tab alone indents)",
        )),
        Some((chord_label("Q"), "Quit")),
    ]
    .into_iter()
    .flatten()
    .enumerate()
    .map(|(n, (chord, what))| {
        div()
            .flex()
            .items_baseline()
            .gap(px(16.))
            .py(px(6.))
            .border_b_1()
            .border_color(ink.line)
            .child(
                mono(400, 12.)
                    .w(px(128.))
                    .flex_shrink_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("keys/{n}/chord")), chord)),
            )
            .child(
                sans(400, 13.)
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("keys/{n}")), what)),
            )
    });
    div()
        .id("help")
        .control(Role::Document, "Help")
        .size_full()
        .overflow_scroll()
        .child(
            div()
                .id("help/page")
                .control(Role::Group, heading)
                .mx_auto()
                .w_full()
                .min_w(px(360.))
                .max_w(px(560.))
                .px(px(32.))
                .py(px(32.))
                .flex()
                .flex_col()
                .child(h1("heading", heading, &ink))
                .child(div().pt(px(12.)).child(lead("lead", lead_text, &ink)))
                .child(section("open", "OPEN A PROGRAM"))
                .children(lines("open", open.into()))
                .child(section("windows", "WINDOWS"))
                .children(lines("windows", windows.into()))
                .child(section("bar", chrome_title))
                .children(lines("bar", bar.into()))
                .child(section("account", "YOUR ACCOUNT"))
                .children(lines("account", account.into()))
                .child(section("keys", "KEYS"))
                .children(keys),
        )
        .into_any_element()
}

fn snap_label() -> String {
    match super::keys::mac_labels() {
        true => "⌘⇧←→↑↓".to_owned(),
        false => "Ctrl Alt H L K J".to_owned(),
    }
}

fn network_label() -> String {
    match (super::keys::mac(), super::keys::mac_labels()) {
        (true, _) => "⌃1–9".to_owned(),
        (false, true) => "⌃⌘1–9".to_owned(),
        (false, false) => "Ctrl Alt 1–9".to_owned(),
    }
}

fn text_size_label() -> String {
    match super::keys::mac_labels() {
        true => "⌘= ⌘- ⌘0".to_owned(),
        false => "Ctrl = - 0".to_owned(),
    }
}

fn chrome_words(layout: crate::backend::Layout) -> (&'static str, String) {
    use crate::backend::Layout;
    let tail = "the bell, for notifications; the dot, for how your node is doing; \
         your name, for the account menu; and the gear, for Ducktape's settings \
         (appearance, notifications, networks).";
    let rail = "The tiles down the left edge are your networks: click one to switch \
         to it, drop one on another to reorder them, and Add a network… and Manage \
         networks… follow them.";
    let bar_lists = "The bar across the top lists the programs your network runs; \
         each one opens in a window on this desk.";
    match layout {
        Layout::Headless => (
            bar_lists,
            format!(
                "Left to right: the network's name, to switch networks; the \
                 programs; Search; {tail}"
            ),
        ),
        Layout::MenuBar => (
            bar_lists,
            format!("Left to right: the programs; Search; {tail} {rail}"),
        ),
        Layout::Sidebar => (
            "The column on the left holds Desk, what you starred over what you \
             opened and were told of, and under it the network's Workspace or its \
             Resources; each program opens in a window on this desk.",
            format!(
                "Top to bottom: the network's name; Search; Desk; then Workspace, \
                 the network's folders and your direct rooms, or Resources, every \
                 program the network runs. Along the foot: {tail} {rail}"
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::chrome_words;
    use crate::backend::Layout;

    #[test]
    fn only_the_headless_bar_switches_networks_by_name() {
        let (_, headless) = chrome_words(Layout::Headless);
        let (_, menu_bar) = chrome_words(Layout::MenuBar);
        let (_, sidebar) = chrome_words(Layout::Sidebar);
        assert!(headless.contains("the network's name, to switch networks"));
        assert!(!menu_bar.contains("network's name"));
        assert!(!sidebar.contains("to switch networks;"));
        assert!(menu_bar.contains("Manage networks…"));
        assert!(sidebar.contains("Manage networks…"));
    }

    #[test]
    fn the_sidebar_is_told_by_the_sidebar_programs_sections() {
        let (lists, line) = chrome_words(Layout::Sidebar);
        for section in ["Desk", "Workspace", "Resources"] {
            assert!(lists.contains(section));
            assert!(line.contains(section));
        }
        assert!(!line.contains("empty windows"));
    }
}
