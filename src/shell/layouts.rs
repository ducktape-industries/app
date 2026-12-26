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
        Layout::Sidebar => t.says("Sidebar", "사이드바"),
        Layout::Headless => t.says("Separate windows", "따로 뜨는 창"),
    }
}

pub(crate) fn shows(layout: DrawnLayout, t: Tongue) -> Words {
    match layout {
        DrawnLayout::Bar => t.says(
            "Programs in a bar across the top. Their windows open on one desk, to move, stack and split.",
            "프로그램이 위쪽 막대에 놓입니다. 창은 한 데스크에 열리고, 옮기고 겹치고 나눌 수 있습니다.",
        ),
        DrawnLayout::Sidebar => t.says(
            "A column down the side: Desk, what you starred over what you opened and were told of, then the network's Workspace or every program under Resources. Windows open on one desk.",
            "옆쪽 열에 데스크(별표한 것이 연 것과 알림받은 것 위에 옵니다)가 있고, 그 아래에 네트워크의 작업 공간이나 모든 프로그램이 있는 리소스가 있습니다. 창은 한 데스크에 열립니다.",
        ),
        DrawnLayout::Headless => t.says(
            "Each program opens a window of its own. One small window beside them, the control center, has the sidebar and what is happening now.",
            "프로그램마다 제 창이 열립니다. 그 옆의 작은 창 하나, 컨트롤 센터에 사이드바와 지금 일어나는 일이 있습니다.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sidebar_is_told_by_its_sections_not_by_programs_with_their_windows() {
        let sidebar = shows(DrawnLayout::Sidebar, Tongue::English);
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
        for t in [Tongue::English, Tongue::Korean] {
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
