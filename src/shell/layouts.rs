//! Each screen layout in a person's words, its name and what it shows: the one table the
//! launcher's layout step, Settings' Appearance page and Help all read. And how a window is drawn
//! in the one chosen: the sidebar gives way to a bar where it has no room or nothing to show.

use super::layers::{NETWORK_RAIL, SIDEBAR};
use crate::backend::Layout;
use crate::ui::layout::MIN_WIDTH;
use ducktape_host::locale::{Tongue, Words};

/// How a window's chrome is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawnLayout {
    /// The programs across the top, listed by the app itself.
    Bar,
    /// The column down the side, which the network's `sidebar` program fills.
    Sidebar,
    /// Each program's window by itself, and the control center: the column in a window of its own.
    Headless,
}

impl From<Layout> for DrawnLayout {
    fn from(chosen: Layout) -> Self {
        match chosen {
            Layout::Sidebar => Self::Sidebar,
            Layout::Headless => Self::Headless,
        }
    }
}

/// How a console is drawn. Nobody chooses the bar: it stands in for a column with too little room
/// beside it, and for one the network has no program to fill.
pub(crate) fn drawn(chosen: Layout, window_width: f32, has_no_sidebar: bool) -> DrawnLayout {
    let has_no_room = window_width < NETWORK_RAIL + SIDEBAR + MIN_WIDTH;
    match chosen {
        Layout::Sidebar if has_no_room | has_no_sidebar => DrawnLayout::Bar,
        chosen => chosen.into(),
    }
}

pub(crate) fn name(layout: Layout, t: Tongue) -> Words {
    match layout {
        Layout::Sidebar => say!(t, sidebar),
        Layout::Headless => say!(t, separate_windows),
    }
}

pub(crate) fn shows(layout: DrawnLayout, t: Tongue) -> Words {
    match layout {
        DrawnLayout::Bar => say!(t, programs_in_bar_across_top),
        DrawnLayout::Sidebar => say!(t, column_down_side_desk_what),
        DrawnLayout::Headless => say!(t, each_program_opens_window_of),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sidebar_is_told_by_its_sections_not_by_programs_with_their_windows() {
        let sidebar = shows(DrawnLayout::Sidebar, Tongue::ENGLISH);
        for section in ["Desk", "Workspace", "Resources"] {
            assert!(sidebar.contains(section));
        }
        assert!(!sidebar.contains("open windows under it"));
    }

    #[test]
    fn a_sidebar_with_no_room_beside_it_or_nothing_to_show_is_drawn_as_a_bar() {
        let least = NETWORK_RAIL + SIDEBAR + MIN_WIDTH;
        for (width, has_no_sidebar, expected) in [
            (least, false, DrawnLayout::Sidebar),
            (least - 1., false, DrawnLayout::Bar),
            (least, true, DrawnLayout::Bar),
        ] {
            let sidebar = drawn(Layout::Sidebar, width, has_no_sidebar);
            assert_eq!(sidebar, expected);
        }
        assert_eq!(drawn(Layout::Headless, 0., true), DrawnLayout::Headless);
    }

    #[test]
    fn every_layout_has_its_own_name_and_words_in_each_tongue() {
        for t in [Tongue::ENGLISH, Tongue::brought("ko")] {
            let layouts = crate::backend::layouts();
            for (at, &layout) in layouts.iter().enumerate() {
                for &other in &layouts[at + 1..] {
                    assert_ne!(name(layout, t), name(other, t));
                    assert_ne!(shows(layout.into(), t), shows(other.into(), t));
                }
            }
        }
    }
}
