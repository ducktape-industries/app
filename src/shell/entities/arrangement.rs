//! The windows each network last had, as `windows.json` beside the prefs keeps them: every window's
//! bounds and full size, its panes, each pane's route and its text size. Layout only, no view's
//! state; `Windows` keeps it as the windows move and takes it up once a network's desk first shows.
use crate::ui::layout::{self, Frame, Layout, Pane};
use ducktape_host::session::TextSize;
use gpui_kit::{Bounds, Pixels, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Arrangement {
    pub(crate) windows: Vec<KeptWindow>,
    #[serde(default)]
    pub(crate) open: bool,
    #[serde(default)]
    pub(crate) node: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptWindow {
    pub(crate) console: bool,
    pub(crate) state: State,
    pub(crate) frame: Frame,
    pub(crate) desk: KeptDesk,
    #[serde(default)]
    pub(crate) on_top: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Windowed,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptDesk {
    pub(crate) panes: Vec<KeptPane>,
    pub(crate) focused: usize,
    pub(crate) filled: bool,
    pub(crate) desk: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptPane {
    pub(crate) program: String,
    pub(crate) frame: Option<Frame>,
    pub(crate) z: u64,
    pub(crate) by_hand: bool,
    pub(crate) showing: Option<String>,
    #[serde(default)]
    pub(crate) text_size: Option<u64>,
}

pub(crate) struct Open<'a> {
    pub(crate) console: bool,
    pub(crate) floated: bool,
    pub(crate) on_top: bool,
    pub(crate) bounds: WindowBounds,
    pub(crate) layout: &'a Layout,
}

impl Arrangement {
    pub(crate) fn of<'a>(open: impl IntoIterator<Item = Open<'a>>) -> Self {
        let mut windows = Vec::new();
        let mut floated = Vec::new();
        for open in open {
            let desk = KeptDesk::of(open.layout);
            match (open.console, open.floated) {
                (_, true) => floated.extend(desk.panes),
                (false, false) if desk.panes.len() != 1 => {}
                (console, false) => {
                    let (state, frame) = kept_bounds(open.bounds);
                    windows.push(KeptWindow {
                        console,
                        state,
                        frame,
                        desk,
                        on_top: open.on_top,
                    });
                }
            }
        }
        if let Some(console) = windows.iter_mut().find(|window| window.console) {
            for mut pane in floated {
                let top = console.desk.panes.iter().map(|pane| pane.z).max();
                pane.z = top.unwrap_or(0) + 1;
                pane.frame = None;
                pane.by_hand = false;
                console.desk.panes.push(pane);
            }
        }
        Self {
            open: !windows.is_empty(),
            windows,
            node: None,
        }
    }
}

impl KeptWindow {
    pub(crate) fn bounds(&self) -> WindowBounds {
        let Frame { x, y, w, h } = self.frame;
        let at = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        match self.state {
            State::Windowed => WindowBounds::Windowed(at),
            State::Maximized => WindowBounds::Maximized(at),
            State::Fullscreen => WindowBounds::Fullscreen(at),
        }
    }
}

fn kept_bounds(bounds: WindowBounds) -> (State, Frame) {
    let (state, at) = match bounds {
        WindowBounds::Windowed(at) => (State::Windowed, at),
        WindowBounds::Maximized(at) => (State::Maximized, at),
        WindowBounds::Fullscreen(at) => (State::Fullscreen, at),
    };
    let frame = Frame {
        x: f32::from(at.origin.x),
        y: f32::from(at.origin.y),
        w: f32::from(at.size.width),
        h: f32::from(at.size.height),
    };
    (state, frame)
}

pub(crate) fn at_least(bounds: WindowBounds, min: gpui_kit::Size<Pixels>) -> WindowBounds {
    let grown = |at: Bounds<Pixels>| {
        let width = f32::from(at.size.width).max(f32::from(min.width));
        let height = f32::from(at.size.height).max(f32::from(min.height));
        Bounds::new(at.origin, size(px(width), px(height)))
    };
    match bounds {
        WindowBounds::Windowed(at) => WindowBounds::Windowed(grown(at)),
        WindowBounds::Maximized(at) => WindowBounds::Maximized(grown(at)),
        WindowBounds::Fullscreen(at) => WindowBounds::Fullscreen(grown(at)),
    }
}

pub(crate) fn on_a_display(at: Bounds<Pixels>, displays: &[Bounds<Pixels>]) -> bool {
    displays.is_empty() || displays.iter().any(|display| display.intersects(&at))
}

impl KeptDesk {
    fn of(layout: &Layout) -> Self {
        Self {
            panes: layout.panes.iter().map(KeptPane::of).collect(),
            focused: layout.focused,
            filled: layout.filled,
            desk: layout.desk,
        }
    }

    pub(crate) fn layout(&self) -> Layout {
        let made = |pane: &&KeptPane| !layout::retired(&pane.program);
        let focused = self.panes.iter().take(self.focused).filter(made).count();
        let panes = self.panes.iter().filter(made).map(KeptPane::pane).collect();
        let desk = self.desk.filter(|(w, h)| w.is_finite() && h.is_finite());
        Layout::restored(panes, focused, self.filled, desk)
    }
}

impl KeptPane {
    fn of(pane: &Pane) -> Self {
        Self {
            program: pane.program.to_owned(),
            frame: pane.frame,
            z: pane.z,
            by_hand: pane.by_hand,
            showing: pane.showing.clone(),
            text_size: pane.text_size.map(TextSize::points),
        }
    }

    fn pane(&self) -> Pane {
        let mut pane = Pane::new(crate::runtime::intern(&self.program));
        let finite = |frame: &Frame| {
            [frame.x, frame.y, frame.w, frame.h]
                .iter()
                .all(|v| v.is_finite())
        };
        pane.frame = self.frame.filter(finite);
        pane.z = self.z;
        pane.by_hand = self.by_hand;
        pane.showing = self.showing.clone().filter(|showing| !showing.is_empty());
        pane.text_size = self.text_size.and_then(TextSize::step_at);
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_pane_naming_a_host_view_no_build_makes_is_left_out() {
        let pane = |program: &str| KeptPane {
            program: program.to_owned(),
            frame: None,
            z: 0,
            by_hand: false,
            showing: None,
            text_size: None,
        };
        let desk = KeptDesk {
            panes: vec![pane("ducktape:guide"), pane("ducktape:help"), pane("chat")],
            focused: 2,
            filled: false,
            desk: None,
        };
        let layout = desk.layout();
        let programs: Vec<&str> = layout.panes.iter().map(|pane| pane.program).collect();
        assert_eq!(programs, ["ducktape:help", "chat"]);
        assert_eq!(layout.focused, 1);
    }

    #[test]
    fn a_windows_text_size_is_kept_and_a_file_from_before_reads_as_none() {
        let mut pane = Pane::new("chat");
        pane.text_size = Some(TextSize::of_points(Some(21)));
        let kept = KeptPane::of(&pane);
        assert_eq!(serde_json::to_value(&kept).unwrap()["text_size"], 21);
        assert_eq!(kept.pane().text_size, pane.text_size);
        let before = r#"{"program":"chat","frame":null,"z":0,"by_hand":false,"showing":null}"#;
        let before: KeptPane = serde_json::from_str(before).unwrap();
        assert_eq!(before.pane().text_size, None);
    }
}
