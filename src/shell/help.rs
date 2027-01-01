//! The app's help, in a window on the desk: how to open a program, how the
//! windows and what stands around the sidebar, the bar or the window tops work, the account, and
//! the keys, in the words of the layout this window is drawn in; and beside them what each program
//! of the network says of itself, the one in the sidebar first. A new account, or a founder
//! once the team started, opens on it, greeted, in front; ⌘/, ⌘K's Help
//! and the empty desk's Help bring it back, with the keys first.

use super::layouts::DrawnLayout;
use super::shortcuts::{self, Does, Held, Toward};
use crate::a11y::Control as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::runtime::menus::Help;

pub(super) fn help_view(
    super::entities::HelpDrawn {
        welcome,
        words_open_messages,
        dark,
        layout,
        asks,
        sidebar,
        programs,
    }: super::entities::HelpDrawn,
    look: design::Look,
    held: &Held,
    t: Tongue,
) -> gpui_kit::AnyElement {
    use super::ink::*;
    use gpui_kit::*;
    let side = layout == DrawnLayout::Sidebar;
    let headless = layout == DrawnLayout::Headless;
    let ink = Ink::of(look, dark);
    let section = |id: &str, title: Words| {
        let id = SharedString::from(id.to_owned());
        mono(400, SECONDARY)
            .text_color(ink.muted)
            .pt(px(28.))
            .pb(px(8.))
            .child(capitals(id, title))
    };
    let lines = |section: &str, texts: Vec<Words>| {
        let section = section.to_owned();
        texts.into_iter().enumerate().map(move |(n, text)| {
            let id = SharedString::from(format!("{section}/{n}"));
            div().pb(px(6.)).child(note(id, text, ink.ink))
        })
    };
    let of_programs = |whose: &str, told: Vec<Help>| -> Vec<AnyElement> {
        let sections = told.iter().enumerate().flat_map(|(n, told)| {
            let id = format!("{whose}/{n}");
            let texts = told.says.iter().map(|text| text.said(t)).collect();
            let title = section(&id, told.title.said(t)).into_any_element();
            std::iter::once(title).chain(lines(&id, texts).map(IntoElement::into_any_element))
        });
        sections.collect()
    };
    let lists = super::layouts::shows(layout, t);
    let chrome = chrome_words(layout, t);
    let what_ducktape_is = say!(t, ducktape_is_shared_workspace_where);
    let (heading, lead_text) = match welcome {
        true => (
            say!(t, welcome_to_ducktape),
            say!(t, your_account_is_ready, what_ducktape_is, lists),
        ),
        false => (
            say!(t, ducktape_help_heading),
            Words::joined([what_ducktape_is, lists], " "),
        ),
    };
    let click = chrome
        .names_in
        .as_ref()
        .map(|names_in| say!(t, click_programs_name_in, names_in));
    let empty = held
        .label(Does::NewWindow)
        .map(|n| say!(t, opens_new_tab_next_to, n));
    let search = held.label(Does::Search);
    let ask = held.label(Does::Ask).filter(|_| asks);
    let searches = spotlight_words(search.as_deref(), asks.then_some(ask.as_deref()), t);
    let open = empty.into_iter().chain([searches]);
    let open: Vec<Words> = click.into_iter().chain(open).collect();
    let closes = match held.label(Does::CloseWindow) {
        Some(w) => say!(t, closes_tab_you_see_and, w),
        None => say!(t, closing_tab_you_see_shows),
    };
    let alone = match held.label(Does::Alone) {
        Some(alone) => say!(t, or_double_click_on_title, alone),
        None => say!(t, double_click_on_title_bar),
    };
    let sides = (held.together(&Toward::Go.sides())).zip(held.together(&Toward::Carry.sides()));
    let sides = sides.map(|(go, carry)| say!(t, goes_to_window_on_that, go, carry));
    let windows = [
        say!(t, windows_open_in_one_place, closes),
        say!(t, drag_programs_name_row_or),
        say!(t, drag_title_bar_to_move),
        chrome.buttons,
        alone,
    ];
    let windows: Vec<Words> = windows.into_iter().chain(sides).collect();
    let shift_click = (layout == DrawnLayout::Bar).then(|| {
        say!(
            t,
            shift_click_programs_name_or,
            key = super::panes::keep_key()
        )
    });
    let bar: Vec<Words> = std::iter::once(chrome.line).chain(shift_click).collect();
    let account = [
        match side {
            false => say!(t, key_that_signs_rest_under_name),
            true => say!(t, key_that_signs_rest_above_name),
        },
        say!(t, add_device_signs_another_device),
        match words_open_messages {
            true => say!(t, make_recovery_words_writes_down_and_opens),
            false => say!(t, make_recovery_words_writes_down),
        },
        say!(t, lock_puts_this_devices_key),
    ];
    let keys = shortcuts::listed(held, headless, t).into_iter().enumerate();
    let keys = keys.map(|(n, (chord, what))| {
        div()
            .flex()
            .items_start()
            .gap(px(16.))
            .py(px(6.))
            .border_b_1()
            .border_color(ink.line)
            .child(
                mono(400, SECONDARY)
                    .w(px(128.))
                    .flex_shrink_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("keys/{n}/chord")), chord)),
            )
            .child(
                sans(400, BODY)
                    .flex_1()
                    .min_w_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("keys/{n}")), what)),
            )
    });
    let keys = keys.map(IntoElement::into_any_element);
    let changes = say!(t, settings_shortcuts_changes_any_of);
    let changes = div()
        .pb(px(6.))
        .child(note("keys/changes", changes, ink.muted));
    let section_of_keys = [
        section("keys", say!(t, keys_heading)).into_any_element(),
        changes.into_any_element(),
    ];
    let keys = section_of_keys.into_iter().chain(keys);
    let (keys_first, keys_last) = match welcome {
        true => (None, Some(keys)),
        false => (Some(keys), None),
    };
    let page = div().id("help").size_full().overflow_scroll();
    crate::a11y::scrolls(page, Role::Document, say!(t, help), ink.ink)
        .child(
            div()
                .id("help/page")
                .control(Role::Group, heading.clone())
                .mx_auto()
                .w_full()
                .max_w(px(560.))
                .px(px(32.))
                .py(px(32.))
                .flex()
                .flex_col()
                .child(h1("heading", heading, &ink))
                .child(div().pt(px(12.)).child(lead("lead", lead_text, &ink)))
                .children(keys_first.into_iter().flatten())
                .child(section("open", say!(t, open_program)))
                .children(lines("open", open))
                .child(section("windows", say!(t, windows)))
                .children(lines("windows", windows))
                .child(section("bar", chrome.title))
                .children(lines("bar", bar))
                .children(of_programs("sidebar", sidebar))
                .child(section("account", say!(t, your_account)))
                .children(lines("account", account.into()))
                .children(of_programs("programs", programs))
                .children(keys_last.into_iter().flatten()),
        )
        .into_any_element()
}

/// `asks` is where an agent can be asked, with the key that asks where it has one.
fn spotlight_words(search: Option<&str>, asks: Option<Option<&str>>, t: Tongue) -> Words {
    let finds = match search {
        Some(search) => say!(t, searches_programs_networks_and_actions, search),
        None => say!(t, search_finds_programs_networks_and),
    };
    let sends = match asks {
        None => return finds,
        Some(Some(ask)) => say!(t, tab_there_or_key_switches_to_ask, ask),
        Some(None) => say!(t, tab_there_switches_it_to),
    };
    Words::joined([finds, sends], " ")
}

struct ChromeWords {
    names_in: Option<Words>,
    title: Words,
    buttons: Words,
    line: Words,
}

fn chrome_words(layout: DrawnLayout, t: Tongue) -> ChromeWords {
    let marks = say!(t, bell_for_notifications_dot_for);
    let tail = say!(t, your_name_for_account_menu, marks);
    let rail = say!(t, tiles_down_left_edge_are);
    let desk_buttons = say!(t, in_title_bar_dots_copies_windows);
    let column = say!(t, at_top_networks_name_and, tail, rail);
    match layout {
        DrawnLayout::Headless => ChromeWords {
            names_in: None,
            title: say!(t, control_center),
            buttons: say!(t, in_title_bar_closes_window),
            line: say!(t, control_center_is_one_small, column, marks),
        },
        DrawnLayout::Bar => ChromeWords {
            names_in: Some(say!(t, bar_in_text)),
            title: say!(t, bar),
            buttons: desk_buttons,
            line: say!(t, left_to_right_programs_search, tail, rail),
        },
        DrawnLayout::Sidebar => ChromeWords {
            names_in: Some(say!(t, column_in_text)),
            title: say!(t, above_and_below_sidebar),
            buttons: desk_buttons,
            line: column,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{chrome_words, spotlight_words};
    use crate::shell::entities::Prefs;
    use crate::shell::layouts::DrawnLayout;
    use crate::shell::shortcuts::{self, Held};
    use ducktape_host::locale::Tongue;

    #[test]
    fn only_separate_windows_switch_networks_by_name_and_list_their_programs_in_the_column() {
        let headless = chrome_words(DrawnLayout::Headless, Tongue::ENGLISH);
        let bar = chrome_words(DrawnLayout::Bar, Tongue::ENGLISH);
        let sidebar = chrome_words(DrawnLayout::Sidebar, Tongue::ENGLISH);
        assert!(headless.line.contains("name, to switch workspaces"));
        assert!(headless.line.contains(sidebar.line.as_str()));
        assert!(headless.line.contains("Open Ducktape"));
        assert_eq!(headless.names_in, None);
        assert!(
            headless
                .buttons
                .contains("⋯ makes the text of this window alone")
        );
        assert!(bar.buttons.contains("⋯ copies the window's link"));
        assert!(!bar.line.contains("workspace name"));
        assert!(!sidebar.line.contains("to switch workspaces;"));
        assert!(bar.line.contains("manage the list"));
        assert!(sidebar.line.contains("manage the list"));
    }

    /// A founder's desk opens on this window, so it calls what they made a workspace and what
    /// runs it a computer.
    #[test]
    fn help_says_workspace_and_computer_in_each_tongue() {
        for t in [Tongue::ENGLISH, Tongue::brought("ko")] {
            let mut said = vec![
                say!(t, ducktape_is_shared_workspace_where),
                say!(t, lock_puts_this_devices_key),
                spotlight_words(Some("K"), None, t),
                spotlight_words(None, None, t),
            ];
            let layouts = [
                DrawnLayout::Headless,
                DrawnLayout::Bar,
                DrawnLayout::Sidebar,
            ];
            for layout in layouts {
                let chrome = chrome_words(layout, t);
                said.extend(chrome.names_in);
                let lists = crate::shell::layouts::shows(layout, t);
                said.extend([lists, chrome.title, chrome.buttons, chrome.line]);
            }
            let held = Held::of(&Prefs::load(), false);
            for headless in [false, true] {
                let keys = shortcuts::listed(&held, headless, t);
                said.extend(keys.into_iter().map(|(_, what)| what));
            }
            for text in said {
                let text = text.as_str().to_lowercase();
                for word in ["network", "node", "네트워크", "노드"] {
                    assert!(!text.contains(word), "{text}");
                }
            }
        }
    }

    #[test]
    fn search_is_told_with_ask_only_where_an_agent_can_be_asked() {
        let told = |asks| spotlight_words(Some("K"), asks, Tongue::ENGLISH);
        assert!(told(Some(Some("E"))).contains("or E, switches it to Ask"));
        assert!(told(Some(None)).contains("Tab there switches it to Ask"));
        assert!(!told(None).contains("Ask"));
        assert!(told(None).contains("K searches programs"));
        let keyless = spotlight_words(None, None, Tongue::ENGLISH);
        assert!(keyless.contains("Search finds programs"));
    }

    #[test]
    fn what_a_sidebar_holds_is_its_programs_to_tell() {
        for layout in [DrawnLayout::Sidebar, DrawnLayout::Headless] {
            let shows = crate::shell::layouts::shows(layout, Tongue::ENGLISH);
            let line = chrome_words(layout, Tongue::ENGLISH).line;
            for held in ["Now", "Desk", "Workspace", "Resources"] {
                assert!(!shows.contains(held), "{shows}");
                assert!(!line.contains(held), "{line}");
            }
        }
    }
}
