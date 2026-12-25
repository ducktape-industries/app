//! Each screen layout in a person's words, its name and what it shows: the one table the
//! launcher's layout step, Settings' Appearance page and Help all read. And when letters drawn larger
//! than the usual leave a window too little room for one: at the usual size nothing gives way.

use super::layers::{NETWORK_RAIL, SIDEBAR};
use crate::backend::Layout;
use crate::ui::layout::MIN_WIDTH;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::Window;

pub(crate) fn letters_are_large(window: &Window) -> bool {
    window.zoom() > 1.
}

pub(crate) fn least_page(window: &Window) -> f32 {
    match letters_are_large(window) {
        true => 0.,
        false => 360.,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Room {
    wide: f32,
    letters_are_large: bool,
}

impl Room {
    pub(crate) const UNMEASURED: Self = Self {
        wide: f32::INFINITY,
        letters_are_large: false,
    };

    pub(crate) fn of(window: &Window) -> Self {
        Self {
            wide: window.viewport_size().width.into(),
            letters_are_large: letters_are_large(window),
        }
    }

    pub(crate) fn within(self, wide: f32) -> Self {
        Self { wide, ..self }
    }

    pub(crate) fn gives_way_under(self, least: f32) -> bool {
        self.letters_are_large && self.wide < least
    }
}

pub(crate) fn standing(chosen: Layout, room: Room) -> Layout {
    match chosen {
        Layout::Sidebar if room.gives_way_under(NETWORK_RAIL + SIDEBAR + MIN_WIDTH) => {
            Layout::MenuBar
        }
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
            "No main window. Each program opens a window of its own; the tray icon or a shortcut finds the rest.",
            "기본 창이 없습니다. 프로그램마다 제 창이 열리고, 나머지는 트레이 아이콘이나 단축키로 찾습니다.",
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
    fn large_letters_with_no_room_beside_a_sidebar_are_drawn_with_the_menu_bar() {
        let least = NETWORK_RAIL + SIDEBAR + MIN_WIDTH;
        let room = |letters_are_large, wide| Room {
            wide,
            letters_are_large,
        };
        assert_eq!(
            standing(Layout::Sidebar, room(true, least)),
            Layout::Sidebar
        );
        assert_eq!(
            standing(Layout::Sidebar, room(true, least - 1.)),
            Layout::MenuBar
        );
        for chosen in [Layout::MenuBar, Layout::Headless] {
            assert_eq!(standing(chosen, room(true, 0.)), chosen);
        }
    }

    #[test]
    fn at_the_usual_size_every_layout_stands_however_narrow_the_window() {
        let narrow = Room::UNMEASURED.within(0.);
        for &chosen in crate::backend::layouts() {
            assert_eq!(standing(chosen, narrow), chosen);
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
