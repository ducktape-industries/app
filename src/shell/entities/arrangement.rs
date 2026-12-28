//! The windows each network last had, as `windows.json` beside the prefs keeps them: each one's display, bounds, panes,
//! routes and text size, where the control center was, and each program's last window size. `Windows` keeps it and
//! takes it up on a desk; which networks a launch opens is `OpenNetworks`'.
use crate::ui::layout::{Content, Frame, Layout, Pane, Place, Split};
use ducktape_host::history::Kept;
use ducktape_host::session::TextSize;
use gpui_kit::{
    App, Bounds, DisplayId, Pixels, PlatformDisplay, Window, WindowBounds, point, px, size,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const KEPT_ARTIFACT: &str = "ducktape:canvas";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Arrangement {
    pub(crate) windows: Vec<KeptWindow>,
    #[serde(default)]
    pub(crate) control_center: Option<KeptWindow>,
    #[serde(default)]
    pub(crate) sizes: BTreeMap<String, (f32, f32)>,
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

/// `split` is how the desk was shared, its panes by their place in `panes`, and `shown` the ones its places
/// showed. An app from before places had tabs reads a place as showing its last pane, and one it wrote
/// has no `shown` and is read so. `visits` are those of a browser's tab, each in the pane at its place in
/// `panes`: a tab loaded again takes them up, and no other app keeps them. An app from before desks were shared reads the rest of this and of
/// `KeptPane` as windows, the ones that showed side by side where they stood; one it wrote has no
/// `split`, and its windows open in one place, `z` their order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptDesk {
    pub(crate) panes: Vec<KeptPane>,
    pub(crate) focused: usize,
    pub(crate) filled: bool,
    pub(crate) desk: Option<(f32, f32)>,
    #[serde(default)]
    pub(crate) split: Option<Split>,
    #[serde(default)]
    pub(crate) shown: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) visits: Option<Kept>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptPane {
    pub(crate) program: String,
    pub(crate) frame: Option<Frame>,
    pub(crate) z: u64,
    pub(crate) by_hand: bool,
    pub(crate) showing: Option<String>,
    #[serde(default)]
    pub(crate) item: Option<String>,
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
    pub(crate) control_center: bool,
    pub(crate) floated: bool,
    pub(crate) on_top: bool,
    pub(crate) seen: &'a Seen,
    pub(crate) layout: &'a Layout,
    pub(crate) visits: Option<Kept>,
}

impl Arrangement {
    pub(crate) fn of<'a>(open: impl IntoIterator<Item = Open<'a>>) -> Self {
        let mut windows = Vec::new();
        let mut control_center = None;
        let mut floated = Vec::new();
        for open in open {
            let desk = KeptDesk::of(open.layout).visited(open.layout, open.visits);
            let (state, frame) = kept_bounds(open.seen.bounds);
            let kept = |desk| KeptWindow {
                console: open.console,
                state,
                frame,
                display: open.seen.display.clone(),
                desk,
                on_top: open.on_top,
            };
            match (open.console, open.floated) {
                _ if open.control_center => control_center = Some(kept(KeptDesk::default())),
                (_, true) => floated.extend(desk.panes),
                (false, false) if desk.panes.len() != 1 => {}
                (_, false) => windows.push(kept(desk)),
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
            windows,
            control_center,
            sizes,
        }
    }

    pub(crate) fn keep_lasting_of(&mut self, before: Option<&Self>) {
        let mut sizes = before.map_or_else(BTreeMap::new, |before| before.sizes.clone());
        sizes.append(&mut self.sizes);
        self.sizes = sizes;
        let kept_before = before.and_then(|before| before.control_center.clone());
        self.control_center = self.control_center.take().or(kept_before);
    }

    /// `word` is what the window held, as [`Content::word`] says it.
    pub(crate) fn last_size(&self, word: &str) -> Option<gpui_kit::Size<Pixels>> {
        let (w, h) = *self.sizes.get(word)?;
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
        let (split, shown, focused) = (layout.split(), layout.shown(), layout.focused());
        let index_of = |instance: u64| {
            let mut panes = layout.panes.iter();
            panes.position(|pane| pane.instance == instance)
        };
        let places = split.places().into_iter();
        let held = places.clone().flat_map(Place::held).copied();
        let mut order: Vec<usize> = held.filter_map(index_of).collect();
        order.sort_by_key(|&index| (index == focused, shown.contains(&index)));
        let placed: BTreeMap<usize, Frame> = layout.placed().into_iter().collect();
        let kept = |(index, pane)| {
            let above = order.iter().position(|&at| at == index);
            let frame = placed.get(&index).copied();
            KeptPane::of(pane, frame, above.unwrap_or(0) as u64)
        };
        Self {
            panes: layout.panes.iter().enumerate().map(kept).collect(),
            focused,
            filled: layout.alone() || !split.is_shared(),
            desk: layout.desk,
            split: Some(split.map(&|instance| Some(index_of(instance)? as u64))),
            shown: places
                .filter_map(|place| Some(index_of(place.shown()?)? as u64))
                .collect(),
            visits: None,
        }
    }

    fn visited(self, layout: &Layout, visits: Option<Kept>) -> Self {
        let index_of = |instance: u64| {
            let mut panes = layout.panes.iter();
            Some(panes.position(|pane| pane.instance == instance)? as u64)
        };
        Self {
            visits: visits.map(|visits| visits.renamed(index_of)),
            ..self
        }
    }

    pub(crate) fn layout(&self, chain: &str) -> Layout {
        self.opened(chain).0
    }

    /// The desk of `chain` as it was left, and the visits made on it.
    pub(crate) fn opened(&self, chain: &str) -> (Layout, Option<Kept>) {
        let panes: Vec<Option<Pane>> = self.panes.iter().map(|pane| pane.pane(chain)).collect();
        let focused = panes.iter().take(self.focused).flatten().count();
        let instance_of = |index: u64| {
            let pane = panes.get(usize::try_from(index).ok()?)?;
            pane.as_ref().map(|pane| pane.instance)
        };
        let mut split = match &self.split {
            Some(split) => split.map(&instance_of),
            None => {
                let mut order: Vec<usize> = (0..panes.len()).collect();
                order.sort_by_key(|&index| self.panes[index].z);
                let held = order
                    .into_iter()
                    .filter_map(|index| instance_of(index as u64));
                Split::Place(held.collect::<Vec<_>>().into())
            }
        };
        let shown = self.shown.iter().filter_map(|&index| instance_of(index));
        shown.for_each(|instance| split.turn_to(instance));
        let visits = (self.visits.as_ref()).map(|visits| visits.renamed(instance_of));
        let desk = self.desk.filter(|(w, h)| w.is_finite() && h.is_finite());
        let panes = panes.into_iter().flatten().collect();
        let layout = Layout::restored(panes, split, focused, self.filled, desk);
        (layout, visits)
    }
}

impl KeptPane {
    fn of(pane: &Pane, frame: Option<Frame>, z: u64) -> Self {
        Self {
            program: pane.content.word().to_owned(),
            frame,
            z,
            by_hand: false,
            showing: pane.showing.clone(),
            item: pane.item().map(str::to_owned),
            text_size: pane.text_size.map(TextSize::points),
        }
    }

    /// None where no build makes what it held any more, or a desk of `chain` holds it no more.
    fn pane(&self, chain: &str) -> Option<Pane> {
        let (held, showing) = self.held(chain)?;
        let mut pane = Some(Pane::new(held)).filter(Pane::pops_in)?;
        pane.showing = showing.filter(|showing| !showing.is_empty());
        pane.opened_for = self.item.clone().filter(|item| !item.is_empty());
        pane.text_size = self.text_size.and_then(TextSize::at);
        Some(pane)
    }

    /// What it held, and what that showed. An app from before a program's view drew an artifact kept
    /// it by its link, in a pane of the app's own: it is the pane of the program the link names, and
    /// none for a link of another network's, whose programs this desk does not hold, or for a blob,
    /// which no view opens.
    fn held(&self, chain: &str) -> Option<(Content, Option<String>)> {
        let showing = self.showing.clone();
        if self.program != KEPT_ARTIFACT {
            return Some((Content::read(&self.program)?, showing));
        }
        let link = ducklink::Link::parse(&showing?).ok()?;
        let has_a_view = link.program != abi::role::BLOBS;
        let opens_here = has_a_view && link.chain.to_string() == chain;
        let program = opens_here.then_some(&link.program)?;
        Some((Content::read(program)?, Some(link.tail.join("/"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: &str = "testkit#0a1b2c3d";

    #[test]
    fn a_kept_pane_no_build_makes_or_no_desk_holds_is_left_out() {
        let pane = |program: &str| KeptPane {
            program: program.to_owned(),
            frame: None,
            z: 0,
            by_hand: false,
            showing: None,
            item: None,
            text_size: None,
        };
        let desk = KeptDesk {
            panes: vec![
                pane("ducktape:guide"),
                pane("ducktape:help"),
                pane("ducktape:settings"),
                pane("chat"),
            ],
            focused: 3,
            filled: false,
            desk: None,
            split: None,
            shown: Vec::new(),
            visits: None,
        };
        let layout = desk.layout(CHAIN);
        let held: Vec<Content> = layout.panes.iter().map(|pane| pane.content).collect();
        assert_eq!(held, [Content::Help, "chat".into()]);
        assert_eq!(layout.focused(), 1);
    }

    #[test]
    fn a_kept_artifact_opens_in_the_view_of_the_program_its_link_names() {
        const PLAN: &str =
            "duck://testkit-0a1b2c3d/@ducktape-industries/files/shared/the%20plan.html";
        let artifact = |showing: Option<&str>| KeptPane {
            program: KEPT_ARTIFACT.to_owned(),
            frame: None,
            z: 0,
            by_hand: false,
            showing: showing.map(str::to_owned),
            item: None,
            text_size: Some(21),
        };
        let kept = |showing| artifact(showing).pane(CHAIN);
        let pane = kept(Some(PLAN)).expect("a pane");
        assert_eq!(pane.program(), Some("ducktape-industries/files"));
        assert_eq!(pane.showing.as_deref(), Some("shared/the plan.html"));
        assert_eq!(pane.text_size.map(TextSize::points), Some(21));
        assert!(kept(None).is_none(), "it named no page");
        assert!(kept(Some("plan.html")).is_none());
        let elsewhere = PLAN.replace("0a1b2c3d", "0a1b2c3e");
        assert!(kept(Some(&elsewhere)).is_none(), "another network's file");
        let blob = format!("duck://testkit-0a1b2c3d/blobs/{}", "00".repeat(32));
        assert!(kept(Some(&blob)).is_none(), "no view opens it");
    }

    fn seen_of(layout: &Layout) -> Vec<(&str, Frame)> {
        let frames = layout.frames().into_iter();
        frames
            .map(|(index, frame)| (layout.panes[index].content.word(), frame))
            .collect()
    }

    #[test]
    fn a_shared_desk_opens_as_it_was_left() {
        let mut layout = Layout::restored(Vec::new(), Split::default(), 0, false, None);
        layout.desk = Some((1000., 700.));
        for program in ["files", "task", "chat"] {
            layout.another(program);
        }
        layout.carry(crate::ui::layout::Side::Right, None);
        layout.move_line(0, 600.);
        let kept = serde_json::to_string(&KeptDesk::of(&layout)).unwrap();
        let back: KeptDesk = serde_json::from_str(&kept).unwrap();
        let mut back = back.layout(CHAIN);
        assert_eq!(seen_of(&back), seen_of(&layout));
        assert_eq!(seen_of(&back).len(), 2);
        assert_eq!(back.front_pane().and_then(Pane::program), Some("chat"));
        let task = back
            .panes
            .iter()
            .position(|pane| pane.program() == Some("task"));
        back.close(task.unwrap());
        let programs: Vec<&str> = seen_of(&back).iter().map(|(program, _)| *program).collect();
        assert_eq!(programs, ["files", "chat"], "what stood under it is there");
    }

    #[test]
    fn floating_windows_an_older_app_kept_open_in_one_place_with_none_lost() {
        let before = r#"{"panes":[
            {"program":"chat","frame":{"x":10,"y":10,"w":400,"h":300},"z":3,"by_hand":true,"showing":null},
            {"program":"files","frame":{"x":90,"y":80,"w":500,"h":400},"z":1,"by_hand":true,"showing":null},
            {"program":"task","frame":null,"z":2,"by_hand":false,"showing":null}
        ],"focused":0,"filled":false,"desk":[1000,700]}"#;
        let before: KeptDesk = serde_json::from_str(before).unwrap();
        let mut layout = before.layout(CHAIN);
        let whole = Frame {
            x: 0.,
            y: 0.,
            w: 1000.,
            h: 700.,
        };
        assert_eq!(seen_of(&layout), [("chat", whole)]);
        for under in ["task", "files"] {
            layout.close(layout.focused());
            assert_eq!(seen_of(&layout), [(under, whole)]);
        }
    }

    #[test]
    fn an_older_app_reads_a_shared_desk_as_windows_side_by_side() {
        let mut layout = Layout::restored(Vec::new(), Split::default(), 0, false, None);
        layout.desk = Some((1000., 700.));
        for program in ["files", "task", "chat"] {
            layout.another(program);
        }
        layout.carry(crate::ui::layout::Side::Right, None);
        let kept = serde_json::to_value(KeptDesk::of(&layout)).unwrap();
        assert_eq!(kept["filled"], false);
        assert_eq!(
            kept["panes"][kept["focused"].as_u64().unwrap() as usize]["program"],
            "chat"
        );
        let mut order: Vec<_> = kept["panes"].as_array().unwrap().iter().collect();
        order.sort_by_key(|pane| pane["z"].as_u64().unwrap());
        let programs: Vec<_> = order
            .iter()
            .map(|pane| pane["program"].as_str().unwrap())
            .collect();
        assert_eq!(programs, ["files", "task", "chat"]);
        assert!(
            order[0]["frame"].is_null(),
            "what does not show has no frame"
        );
        assert_eq!(order[1]["frame"]["x"], 0.);
        assert_eq!(order[2]["frame"]["x"], 501., "past the line between them");
        layout.toggle_alone(layout.focused());
        let alone = serde_json::to_value(KeptDesk::of(&layout)).unwrap();
        assert_eq!(alone["filled"], true);
    }

    #[test]
    fn a_windows_text_size_is_kept_and_a_file_from_before_reads_as_none() {
        let mut pane = Pane::new("chat");
        pane.text_size = Some(TextSize::of_points(Some(21)));
        let kept = KeptPane::of(&pane, None, 0);
        assert_eq!(serde_json::to_value(&kept).unwrap()["text_size"], 21);
        assert_eq!(kept.pane(CHAIN).unwrap().text_size, pane.text_size);
        let before = r#"{"program":"chat","frame":null,"z":0,"by_hand":false,"showing":null}"#;
        let before: KeptPane = serde_json::from_str(before).unwrap();
        assert_eq!(before.pane(CHAIN).unwrap().text_size, None);
    }

    #[test]
    fn a_pane_put_back_holds_what_it_showed_or_was_opened_for() {
        let mut opened = Pane::new("chat");
        opened.opened_for = Some("general".into());
        let mut showing = Pane::new("chat");
        showing.opened_for = Some("general".into());
        showing.item = Some("random".into());
        for (pane, item) in [(opened, "general"), (showing, "random")] {
            let kept = serde_json::to_string(&KeptPane::of(&pane, None, 0)).unwrap();
            let kept: KeptPane = serde_json::from_str(&kept).unwrap();
            let back = kept.pane(CHAIN).unwrap();
            assert!(back.holds("chat", item), "{item} is not held: {back:?}");
            assert_eq!(back.item, None, "its view has not said {item} yet");
        }
        let before = r#"{"program":"chat","frame":null,"z":0,"by_hand":false,"showing":null}"#;
        let before: KeptPane = serde_json::from_str(before).unwrap();
        assert_eq!(before.pane(CHAIN).unwrap().item(), None);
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
        files.another("files");
        let seen = Seen {
            display: None,
            bounds: WindowBounds::Windowed(at(10., 20., 900., 700.)),
        };
        let open = |layout| Open {
            console: false,
            control_center: false,
            floated: false,
            on_top: false,
            seen: &seen,
            layout,
            visits: None,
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
    }

    #[test]
    fn the_control_centers_place_outlasts_its_window_and_a_record_from_before_has_none() {
        let seen = Seen {
            display: None,
            bounds: WindowBounds::Windowed(at(10., 20., 272., 688.)),
        };
        let open = Arrangement::of([Open {
            console: true,
            control_center: true,
            floated: false,
            on_top: true,
            seen: &seen,
            layout: &Layout::default(),
            visits: None,
        }]);
        assert!(open.windows.is_empty(), "it was kept as the desk");
        let mut closed = Arrangement::default();
        closed.keep_lasting_of(Some(&open));
        let kept = closed.control_center.expect("its window closed");
        assert_eq!((kept.bounds(), kept.on_top), (seen.bounds, true));
        let before: Arrangement = serde_json::from_str(r#"{"windows":[]}"#).unwrap();
        assert_eq!(before.control_center, None);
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
