//! Each screen layout in a person's words, its name and what it shows: the one table the
//! launcher's layout step, Settings' Appearance page and Help all read. And which one a window is
//! drawn with where it has too little room for the one chosen.

use super::layers::{NETWORK_RAIL, SIDEBAR};
use crate::backend::Layout;
use crate::ui::layout::MIN_WIDTH;
use ducktape_host::locale::{Tongue, Words};

pub(crate) fn standing(chosen: Layout, window_width: f32) -> Layout {
    match chosen {
        Layout::Sidebar if window_width < NETWORK_RAIL + SIDEBAR + MIN_WIDTH => Layout::MenuBar,
        chosen => chosen,
    }
}

pub(crate) fn name(layout: Layout, t: Tongue) -> Words {
    match layout {
        Layout::MenuBar => t.says("Menu bar", "메뉴 막대"),
        Layout::Sidebar => t.says("Sidebar", "사이드바"),
        Layout::Headless => t.says("Separate windows", "따로 뜨는 창"),
    }
}

pub(crate) fn shows(layout: Layout, t: Tongue) -> Words {
    match layout {
        Layout::MenuBar => t.says(
            "Programs in a bar across the top. Their windows open on one desk, to move, stack and split.",
            "프로그램이 위쪽 막대에 놓입니다. 창은 한 데스크에 열리고, 옮기고 겹치고 나눌 수 있습니다.",
        ),
        Layout::Sidebar => t.says(
            "A column down the side: Desk, what you starred over what you opened and were told of, then the network's Workspace or every program under Resources. Windows open on one desk.",
            "옆쪽 열에 데스크(별표한 것이 연 것과 알림받은 것 위에 옵니다)가 있고, 그 아래에 네트워크의 작업 공간이나 모든 프로그램이 있는 리소스가 있습니다. 창은 한 데스크에 열립니다.",
        ),
        Layout::Headless => t.says(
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
        let sidebar = shows(Layout::Sidebar, Tongue::English);
        for section in ["Desk", "Workspace", "Resources"] {
            assert!(sidebar.contains(section));
        }
        assert!(!sidebar.contains("open windows under it"));
    }

    #[test]
    fn a_sidebar_with_no_room_beside_it_is_drawn_as_the_menu_bar() {
        let least = NETWORK_RAIL + SIDEBAR + MIN_WIDTH;
        assert_eq!(standing(Layout::Sidebar, least), Layout::Sidebar);
        assert_eq!(standing(Layout::Sidebar, least - 1.), Layout::MenuBar);
        for chosen in [Layout::MenuBar, Layout::Headless] {
            assert_eq!(standing(chosen, 0.), chosen);
        }
    }

    #[test]
    fn every_layout_has_its_own_name_and_words_in_each_tongue() {
        for t in [Tongue::English, Tongue::Korean] {
            let layouts = crate::backend::layouts();
            for (at, &layout) in layouts.iter().enumerate() {
                for &other in &layouts[at + 1..] {
                    assert_ne!(name(layout, t), name(other, t));
                    assert_ne!(shows(layout, t), shows(other, t));
                }
            }
        }
    }
}
