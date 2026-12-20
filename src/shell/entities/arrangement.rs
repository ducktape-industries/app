//! The windows each network last had, as `windows.json` beside the prefs keeps them: every window's
//! display, bounds, panes, routes and text size, whether it was open at quit and which quit found it
//! in front, which says the network a launch opens. `Windows` keeps it and takes it up on a desk.
use crate::ui::layout::{self, Frame, Layout, Pane};
use ducktape_host::session::TextSize;
use gpui_kit::{
    App, Bounds, DisplayId, Pixels, PlatformDisplay, Window, WindowBounds, point, px, size,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Arrangement {
    pub(crate) windows: Vec<KeptWindow>,
    #[serde(default)]
    pub(crate) open: bool,
    #[serde(default)]
    pub(crate) node: Option<String>,
    #[serde(default)]
    pub(crate) sizes: BTreeMap<String, (f32, f32)>,
    #[serde(default)]
    pub(crate) fronted: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptWindow {
    pub(crate) console: bool,
    pub(crate) state: State,
    pub(crate) frame: Frame,
    #[serde(default)]
    pub(crate) display: Option<String>,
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

/// Where a window says it is: the lasting id of the display it is on, and its bounds on that display.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    pub(crate) display: Option<String>,
    pub(crate) bounds: WindowBounds,
}

/// A display a kept window can open on: its lasting id, its id in this run, and its bounds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Display {
    pub(crate) uuid: Option<String>,
    pub(crate) id: DisplayId,
    pub(crate) bounds: Bounds<Pixels>,
}

/// Where a window opens: on `display` (the primary one when none), at `bounds` on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub(crate) display: Option<DisplayId>,
    pub(crate) bounds: WindowBounds,
}

pub(crate) struct Open<'a> {
    pub(crate) console: bool,
    pub(crate) floated: bool,
    pub(crate) on_top: bool,
    pub(crate) seen: &'a Seen,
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
                    let (state, frame) = kept_bounds(open.seen.bounds);
                    windows.push(KeptWindow {
                        console,
                        state,
                        frame,
                        display: open.seen.display.clone(),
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
        let sizes = (windows.iter())
            .filter(|window| !window.console)
            .filter_map(|window| {
                let pane = window.desk.panes.first()?;
                Some((pane.program.clone(), (window.frame.w, window.frame.h)))
            })
            .collect();
        Self {
            open: !windows.is_empty(),
            windows,
            node: None,
            sizes,
            fronted: 0,
        }
    }

    pub(crate) fn keep_lasting_of(&mut self, before: Option<&Self>) {
        let mut sizes = before.map_or_else(BTreeMap::new, |before| before.sizes.clone());
        sizes.append(&mut self.sizes);
        self.sizes = sizes;
        self.fronted = before.map_or(0, |before| before.fronted);
    }

    pub(crate) fn in_front<'c, 'a>(
        kept: impl IntoIterator<Item = (&'c str, &'a Self)>,
    ) -> Option<(&'c str, String)> {
        let reachable = (kept.into_iter()).filter_map(|(chain, kept)| {
            let node = kept.node.clone()?;
            Some(((kept.open, kept.fronted), chain, node))
        });
        reachable
            .max_by_key(|(rank, _, _)| *rank)
            .map(|(_, chain, node)| (chain, node))
    }

    pub(crate) fn last_size(&self, program: &str) -> Option<gpui_kit::Size<Pixels>> {
        let (w, h) = *self.sizes.get(program)?;
        let finite = w.is_finite() && h.is_finite();
        finite.then(|| size(px(w), px(h)))
    }
}

impl Placement {
    pub(crate) fn windowed(at: Bounds<Pixels>) -> Self {
        Self {
            display: None,
            bounds: WindowBounds::Windowed(at),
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

    pub(crate) fn placement(&self, displays: &[Display], primary: Option<&Display>) -> Placement {
        let kept = self.bounds();
        let its_own = displays
            .iter()
            .find(|display| self.display.is_some() && display.uuid == self.display);
        if let Some(display) = its_own {
            return Placement {
                display: Some(display.id),
                bounds: kept,
            };
        }
        let Some(primary) = primary else {
            return Placement {
                display: None,
                bounds: kept,
            };
        };
        let at = kept.get_bounds();
        let bounds = match primary.bounds.intersects(&at) {
            true => kept,
            false => moved(
                kept,
                crate::shell::windows::centered(at.size, primary.bounds),
            ),
        };
        Placement {
            display: Some(primary.id),
            bounds,
        }
    }
}

impl Seen {
    pub(crate) fn of(window: &Window, cx: &App) -> Self {
        Self {
            display: window
                .display(cx)
                .and_then(|display| lasting_id(display.as_ref())),
            bounds: window.window_bounds(),
        }
    }
}

impl Display {
    pub(crate) fn of(display: &dyn PlatformDisplay) -> Self {
        Self {
            uuid: lasting_id(display),
            id: display.id(),
            bounds: display.bounds(),
        }
    }
}

fn lasting_id(display: &dyn PlatformDisplay) -> Option<String> {
    display.uuid().ok().map(|uuid| uuid.to_string())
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

fn moved(bounds: WindowBounds, to: Bounds<Pixels>) -> WindowBounds {
    match bounds {
        WindowBounds::Windowed(_) => WindowBounds::Windowed(to),
        WindowBounds::Maximized(_) => WindowBounds::Maximized(to),
        WindowBounds::Fullscreen(_) => WindowBounds::Fullscreen(to),
    }
}

pub(crate) fn at_least(bounds: WindowBounds, min: gpui_kit::Size<Pixels>) -> WindowBounds {
    let at = bounds.get_bounds();
    let width = f32::from(at.size.width).max(f32::from(min.width));
    let height = f32::from(at.size.height).max(f32::from(min.height));
    moved(bounds, Bounds::new(at.origin, size(px(width), px(height))))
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

    fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn kept(display: Option<&str>, bounds: WindowBounds) -> KeptWindow {
        let (state, frame) = kept_bounds(bounds);
        KeptWindow {
            console: false,
            state,
            frame,
            display: display.map(str::to_owned),
            desk: KeptDesk::default(),
            on_top: false,
        }
    }

    #[test]
    fn a_kept_window_opens_on_its_own_display_else_on_the_primary_one() {
        let laptop = Display {
            uuid: Some("laptop".into()),
            id: DisplayId::new(1),
            bounds: at(0., 0., 1512., 982.),
        };
        let wide = Display {
            uuid: Some("wide".into()),
            id: DisplayId::new(2),
            bounds: at(0., 0., 3440., 1440.),
        };
        let displays = [laptop.clone(), wide.clone()];
        let on_wide = WindowBounds::Windowed(at(1800., 100., 1400., 1200.));
        assert_eq!(
            kept(Some("wide"), on_wide).placement(&displays, Some(&laptop)),
            Placement {
                display: Some(wide.id),
                bounds: on_wide
            },
            "on its own display, at its own bounds there"
        );
        assert_eq!(
            kept(Some("gone"), on_wide).placement(std::slice::from_ref(&laptop), Some(&laptop)),
            Placement {
                display: Some(laptop.id),
                bounds: WindowBounds::Windowed(at(56., 0., 1400., 1200.))
            },
            "its display gone and off the primary one: centred there at its size"
        );
        let on_laptop = WindowBounds::Maximized(at(40., 30., 900., 700.));
        assert_eq!(
            kept(None, on_laptop).placement(&displays, Some(&laptop)),
            Placement {
                display: Some(laptop.id),
                bounds: on_laptop
            },
            "a record from before displays were kept stays where it was on the primary one"
        );
        assert_eq!(
            kept(None, on_laptop).placement(&[], None),
            Placement {
                display: None,
                bounds: on_laptop
            },
            "no display known: as it was kept"
        );
    }

    #[test]
    fn a_programs_last_size_outlasts_its_window_and_a_record_from_before_has_none() {
        let mut files = Layout::default();
        files.split("files");
        let seen = Seen {
            display: None,
            bounds: WindowBounds::Windowed(at(10., 20., 900., 700.)),
        };
        let open = |layout| Open {
            console: false,
            floated: false,
            on_top: false,
            seen: &seen,
            layout,
        };
        let with_files = Arrangement::of([open(&files)]);
        assert_eq!(
            with_files.last_size("files"),
            Some(size(px(900.), px(700.)))
        );
        let mut closed = Arrangement::default();
        closed.keep_lasting_of(Some(&with_files));
        assert_eq!(
            closed.last_size("files"),
            Some(size(px(900.), px(700.))),
            "its window closed, its size stays"
        );
        let before: Arrangement = serde_json::from_str(r#"{"windows":[]}"#).unwrap();
        assert_eq!(before.last_size("files"), None);
        assert_eq!(before.fronted, 0, "a record from before no quit stamped");
    }

    fn record(open: bool, fronted: u64, node: Option<&str>) -> Arrangement {
        Arrangement {
            open,
            fronted,
            node: node.map(str::to_owned),
            ..Arrangement::default()
        }
    }

    #[test]
    fn a_launch_opens_a_network_kept_open_before_one_a_later_quit_found_closed() {
        let duckpond = record(true, 3, Some("https://duckpond.example"));
        let reached_later = record(false, 9, Some("https://other.example"));
        let open_earlier = record(true, 1, Some("https://third.example"));
        let open = [
            ("other", &reached_later),
            ("duckpond", &duckpond),
            ("third", &open_earlier),
        ];
        assert_eq!(
            Arrangement::in_front(open),
            Some(("duckpond", "https://duckpond.example".to_owned())),
            "open beats closed, then the later quit in front"
        );
        let closed_earlier = record(false, 2, Some("https://first.example"));
        let closed = [("first", &closed_earlier), ("other", &reached_later)];
        assert_eq!(
            Arrangement::in_front(closed).map(|(chain, _)| chain),
            Some("other"),
            "none open: the one the last quit found in front"
        );
        let no_node = record(true, 5, None);
        let passed_over = [("no-node", &no_node), ("third", &open_earlier)];
        assert_eq!(
            Arrangement::in_front(passed_over).map(|(chain, _)| chain),
            Some("third"),
            "a record naming no node is passed over"
        );
        assert_eq!(Arrangement::in_front(std::iter::empty()), None);
    }

    #[test]
    fn a_windows_display_is_kept_and_a_record_from_before_reads_as_none() {
        let window = kept(Some("wide"), WindowBounds::Windowed(at(1., 2., 3., 4.)));
        let value = serde_json::to_value(&window).unwrap();
        assert_eq!(value["display"], "wide");
        let mut before = value;
        before.as_object_mut().unwrap().remove("display");
        let before: KeptWindow = serde_json::from_value(before).unwrap();
        assert_eq!(before.display, None);
    }
}
