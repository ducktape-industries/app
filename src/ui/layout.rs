//! Which view is where: each native window's panes, their frames on the
//! desk, their stacking and focus. Each window's `Desk` (a
//! `shell::entities` slice) holds one and moves it by its methods; the
//! shell draws it and reports the desk's size. The desk seats each
//! program's view in a window of its own, free to move, resize and
//! overlap wholly inside the desk: a frame and a place in the stacking order.
//! While the network's programs are unread, the panes that need them are kept
//! where they are and are not on the desk: `stacking`, `covered`, `under` and
//! `front` answer over the panes that are, so no reader takes the others away.

use crate::runtime::Network;
use ducktape_host::session::TextSize;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const MIN_WIDTH: f32 = 320.;
pub(crate) const MIN_HEIGHT: f32 = 220.;
const CASCADE: f32 = 28.;
const NEW_WINDOW_DESK_SHARE: (f32, f32) = (0.6, 0.7);
pub(crate) const INSET: f32 = 12.;
pub(crate) const TITLE: f32 = 32.;
pub(crate) const BORDER: f32 = 1.;
pub(crate) use crate::render::GRAB;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Frame {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Frame {
    pub(crate) fn clamped(self, desk: (f32, f32), min_w: f32) -> Self {
        let w = self.w.max(min_w).min(desk.0.max(MIN_WIDTH));
        let h = self.h.max(MIN_HEIGHT).min(desk.1.max(MIN_HEIGHT));
        Self {
            x: self.x.min(desk.0 - w).max(0.),
            y: self.y.min(desk.1 - h).max(0.),
            w,
            h,
        }
    }

    /// The frame as drawn while `over` of the desk's top is stood over: its foot is where it was.
    pub(crate) fn below(self, over: f32) -> Self {
        let y = self.y.max(over);
        Self {
            y,
            h: (self.y + self.h - y).max(0.),
            ..self
        }
    }
}

pub(crate) const EMPTY: &str = "";
pub(crate) const HELP: &str = "ducktape:help";
pub(crate) const CHAT: &str = "chat";
pub(crate) const MEMORY: &str = "ducktape:memory";
pub(crate) const ARTIFACT: &str = "ducktape:canvas";
pub(crate) const SETTINGS: &str = "ducktape:settings";
pub(crate) const HALO_LOG: &str = "ducktape:halo-log";

pub(crate) fn retired(program: &str) -> bool {
    program.starts_with("ducktape:")
        && ![HELP, MEMORY, ARTIFACT, SETTINGS, HALO_LOG].contains(&program)
}

pub(crate) fn fresh_instance() -> u64 {
    static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);
    NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed)
}

/// Which pane of a program an opening takes, when the desk has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seat {
    /// Any pane of the program: a route goes to its seat.
    Any,
    /// Only a pane showing the program's root, with no item and no link in it or on its way there.
    Root,
}

impl Seat {
    pub(crate) fn takes(self, pane: &Pane, program: &str) -> bool {
        let shows_root = pane.item().is_none() & pane.showing.is_none();
        (pane.program == program)
            & match self {
                Seat::Any => true,
                Seat::Root => shows_root,
            }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pane {
    /// The program shown, or [`EMPTY`] / [`HELP`] / [`MEMORY`] / [`ARTIFACT`] / [`SETTINGS`] / [`HALO_LOG`]:
    /// `is_view` tells them apart.
    pub(crate) program: &'static str,
    pub(crate) instance: u64,
    pub(crate) frame: Option<Frame>,
    pub(crate) z: u64,
    pub(crate) title: Option<String>,
    pub(crate) by_hand: bool,
    pub(crate) showing: Option<String>,
    pub(crate) item: Option<String>,
    pub(crate) opened_for: Option<String>,
    pub(crate) text_size: Option<TextSize>,
}

impl Pane {
    pub(crate) fn new(program: &'static str) -> Self {
        Self {
            program,
            instance: fresh_instance(),
            frame: None,
            z: 0,
            title: None,
            by_hand: false,
            showing: None,
            item: None,
            opened_for: None,
            text_size: None,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.program == EMPTY
    }

    pub(crate) fn item(&self) -> Option<&str> {
        self.item.as_deref().or(self.opened_for.as_deref())
    }

    pub(crate) fn holds(&self, program: &str, item: &str) -> bool {
        (self.program == program) & (self.item() == Some(item))
    }

    /// A program's view is in it: not empty, not the app's help or memory.
    pub(crate) fn is_view(&self) -> bool {
        !matches!(
            self.program,
            EMPTY | HELP | MEMORY | ARTIFACT | SETTINGS | HALO_LOG
        )
    }

    /// What it shows is opened out of the network's programs.
    fn needs_programs(&self) -> bool {
        self.is_view() || self.is_empty()
    }

    pub(crate) fn pops_out(&self) -> bool {
        self.is_view() || self.program == ARTIFACT
    }

    pub(crate) fn links(&self) -> bool {
        self.is_view() || (self.program == ARTIFACT && self.showing.is_some())
    }

    pub(crate) fn link(&self, chain: &str) -> Option<String> {
        let showing = self.showing.as_deref().filter(|route| !route.is_empty());
        if self.program == ARTIFACT {
            return showing.map(str::to_owned);
        }
        if !self.is_view() {
            return None;
        }
        let route: Vec<&str> = showing.map_or_else(Vec::new, |route| route.split('/').collect());
        ducklink::mint(chain, self.program, &route)
            .or_else(|| ducklink::mint(chain, self.program, &[]))
    }

    pub(crate) fn min_width(&self, network: &Network) -> f32 {
        let view = self.is_view().then(|| network.min_width(self.program));
        view.flatten()
            .map_or(MIN_WIDTH, |min_width| MIN_WIDTH.max(min_width + 2.))
    }

    pub(crate) fn width(&self, network: &Network) -> Option<f32> {
        let view = self.is_view().then(|| network.width(self.program));
        view.flatten().map(|width| width + 2. * BORDER)
    }

    pub(crate) fn height(&self, network: &Network) -> Option<f32> {
        let view = self.is_view().then(|| network.height(self.program));
        view.flatten().map(|height| height + 2. * BORDER + TITLE)
    }
}

/// `over` is how much of the desk's top a notice stands over: the panes are drawn under it and
/// their frames keep still.
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Layout {
    pub(crate) panes: Vec<Pane>,
    focused: usize,
    top: u64,
    unread: bool,
    pub(crate) desk: Option<(f32, f32)>,
    pub(crate) over: f32,
    pub(crate) initialized: bool,
    pub(crate) held: Option<Held>,
    pub(crate) filled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Held {
    pub(crate) instance: u64,
    frame: Frame,
    filled: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum PaneMessage {
    Select(&'static str),
    Open(&'static str),
    Split(&'static str),
    Close(usize),
    Focus(usize),
    PopOut {
        index: usize,
        at: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
    },
    PopIn,
    Back,
    Cycle {
        forward: bool,
    },
    Fill,
    Hold(usize),
    Release {
        keep: bool,
    },
    Frame(usize, Frame),
    Snap(Side),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Layout {
    pub(crate) fn desk(&self) -> (f32, f32) {
        self.desk.unwrap_or_default()
    }

    /// The network's programs are unread: the panes that need them are off the desk.
    pub(crate) fn unread(&self) -> bool {
        self.unread
    }

    pub(crate) fn set_unread(&mut self, unread: bool) {
        self.unread = unread;
    }

    fn on_the_desk(&self, index: usize) -> bool {
        let pane = self.panes.get(index);
        pane.is_some_and(|pane| !(self.unread && pane.needs_programs()))
    }

    /// The pane in front of the ones on the desk: it has the keys, and is what a key acts on.
    pub(crate) fn front(&self) -> Option<usize> {
        let kept = Some(self.focused).filter(|&index| self.on_the_desk(index));
        kept.or_else(|| self.stacking().last().copied())
    }

    pub(crate) fn front_pane(&self) -> Option<&Pane> {
        self.front().map(|index| &self.panes[index])
    }

    /// The pane last put in front, on the desk or not: what an opening, the history and the
    /// arrangement on disk go by. What a person sees in front is `front`.
    pub(crate) fn focused(&self) -> usize {
        self.focused
    }

    pub(crate) fn fills(&self, index: usize) -> bool {
        self.filled && self.front() == Some(index)
    }

    pub(crate) fn covered(&self, index: usize, on_desk: bool) -> bool {
        match (self.filled, on_desk) {
            _ if !self.on_the_desk(index) => true,
            (true, _) => self.front() != Some(index),
            (false, false) => false,
            (false, true) => self.under_others(index),
        }
    }

    fn under_others(&self, index: usize) -> bool {
        let Some(frame) = self.panes.get(index).and_then(|pane| pane.frame) else {
            return false;
        };
        let order = self.stacking();
        let Some(rank) = order.iter().position(|&at| at == index) else {
            return false;
        };
        let above: Vec<Frame> = order[rank + 1..]
            .iter()
            .filter_map(|&at| self.panes[at].frame)
            .collect();
        let (left, top) = (frame.x - GRAB, frame.y - GRAB);
        let (right, bottom) = (frame.x + frame.w + GRAB, frame.y + frame.h + GRAB);
        let (right, bottom) = match self.desk {
            Some((w, h)) => (right.min(w), bottom.min(h)),
            None => (right, bottom),
        };
        let (left, top) = match self.desk {
            Some(_) => (left.max(0.), top.max(0.)),
            None => (left, top),
        };
        let reach = Frame {
            x: left,
            y: top,
            w: (right - left).max(0.),
            h: (bottom - top).max(0.),
        };
        covers(&above, reach)
    }

    pub(crate) fn shown(&self) -> Option<&'static str> {
        let focused = self.panes.get(self.focused).filter(|pane| pane.is_view());
        let front = || {
            let views = self.panes.iter().filter(|pane| pane.is_view());
            views.max_by_key(|pane| pane.z)
        };
        focused.or_else(front).map(|pane| pane.program)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            desk: self.desk,
            unread: self.unread,
            over: self.over,
            ..Self::default()
        };
    }

    pub(crate) fn restored(
        panes: Vec<Pane>,
        focused: usize,
        filled: bool,
        desk: Option<(f32, f32)>,
    ) -> Self {
        let top = panes.iter().map(|pane| pane.z).max().unwrap_or(0);
        Self {
            focused: focused.min(panes.len().saturating_sub(1)),
            filled: filled && !panes.is_empty(),
            panes,
            top,
            desk,
            over: 0.,
            initialized: true,
            held: None,
            unread: false,
        }
    }

    pub(crate) fn measure(&mut self, desk: (f32, f32)) {
        let Some(old) = self.desk.replace(desk).filter(|old| *old != desk) else {
            return;
        };
        let scale = |at: f32, old: f32, new: f32| {
            let (old, new) = (old - 2. * INSET, new - 2. * INSET);
            match old > 0. && new > 0. {
                true => INSET + (at - INSET) * new / old,
                false => at,
            }
        };
        let fit = |frame: Frame| {
            let (x0, x1) = (
                scale(frame.x, old.0, desk.0),
                scale(frame.x + frame.w, old.0, desk.0),
            );
            let (y0, y1) = (
                scale(frame.y, old.1, desk.1),
                scale(frame.y + frame.h, old.1, desk.1),
            );
            Frame {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            }
        };
        for pane in &mut self.panes {
            pane.frame = pane.frame.map(fit);
        }
    }

    pub(crate) fn settle(&mut self, network: &Network) {
        if let Some(desk) = self.desk {
            self.place(desk, network);
        }
        let front = self.front_pane().map(|pane| pane.instance);
        self.held = self.held.filter(|held| front == Some(held.instance));
    }

    fn raise(&mut self, index: usize) {
        self.top += 1;
        if let Some(pane) = self.panes.get_mut(index) {
            pane.z = self.top;
        }
    }

    pub(crate) fn select(&mut self, program: &'static str) -> bool {
        if self
            .panes
            .get(self.focused)
            .is_some_and(|pane| pane.program == program)
        {
            return self.focus(self.focused);
        }
        if let Some(index) = self.panes.iter().position(|pane| pane.program == program) {
            return self.focus(index);
        }
        self.load(program);
        true
    }

    pub(crate) fn open(&mut self, program: &'static str, seat: Seat) -> bool {
        if self.front_pane().is_some_and(Pane::is_empty) {
            self.load(program);
            return true;
        }
        if let Some(index) = self.panes.iter().position(|pane| seat.takes(pane, program)) {
            return self.focus(index);
        }
        self.split(program);
        true
    }

    pub(crate) fn load(&mut self, program: &'static str) {
        let mut pane = Pane::new(program);
        let Some(index) = self.front() else {
            self.panes.push(pane);
            self.focused = self.panes.len() - 1;
            return self.raise(self.focused);
        };
        let current = &mut self.panes[index];
        pane.frame = current.frame;
        pane.by_hand = current.by_hand;
        pane.z = current.z;
        pane.text_size = current.text_size;
        *current = pane;
        self.focused = index;
    }

    pub(crate) fn cycle(&mut self, forward: bool) -> bool {
        let mut order = self.stacking();
        if order.len() < 2 {
            return false;
        }
        match forward {
            true => order.rotate_left(1),
            false => order.rotate_right(1),
        }
        for &index in &order {
            self.raise(index);
        }
        self.focused = order[order.len() - 1];
        true
    }

    pub(crate) fn split(&mut self, program: &'static str) {
        let pane = Pane::new(program);
        let finds_nothing = self.unread && pane.is_empty();
        if finds_nothing {
            return;
        }
        let index = if self.panes.is_empty() {
            0
        } else {
            self.focused + 1
        };
        self.panes.insert(index, pane);
        self.focused = index;
        self.raise(index);
    }

    pub(crate) fn open_beside(&mut self, program: &'static str, showing: String) {
        let index = match self.panes.iter().position(|pane| pane.program == program) {
            Some(index) => {
                self.focus(index);
                index
            }
            None => {
                self.split(program);
                self.focused
            }
        };
        self.panes[index].showing = Some(showing);
    }

    pub(crate) fn open_new(
        &mut self,
        program: &'static str,
        opened_for: Option<String>,
        beside: Option<u64>,
        in_front: bool,
    ) -> u64 {
        let asking = beside
            .and_then(|instance| self.panes.iter().position(|pane| pane.instance == instance));
        let index = match (asking, self.panes.is_empty()) {
            (_, true) => 0,
            (Some(at), false) => at + 1,
            (None, false) => self.focused + 1,
        };
        let pane = Pane {
            opened_for,
            ..Pane::new(program)
        };
        let instance = pane.instance;
        self.panes.insert(index, pane);
        let shifted = self.panes.len() > 1 && index <= self.focused;
        let kept = self.focused + usize::from(shifted);
        self.raise(index);
        match in_front {
            true => self.focused = index,
            false => {
                self.focused = kept;
                self.raise(kept);
            }
        }
        instance
    }

    pub(crate) fn focus(&mut self, index: usize) -> bool {
        if index >= self.panes.len() {
            return false;
        }
        let on_top = self.panes[index].z == self.top;
        if self.focused == index && on_top {
            return false;
        }
        self.focused = index;
        self.raise(index);
        true
    }

    pub(crate) fn close(&mut self, index: usize) -> Option<Pane> {
        if index >= self.panes.len() {
            return None;
        }
        let pane = self.panes.remove(index);
        self.focused = (0..self.panes.len())
            .max_by_key(|&index| self.panes[index].z)
            .unwrap_or(0);
        if self.panes.is_empty() {
            self.filled = false;
        }
        Some(pane)
    }

    pub(crate) fn popin(&mut self, mut pane: Pane) {
        pane.frame = None;
        pane.by_hand = false;
        self.panes.push(pane);
        self.focused = self.panes.len() - 1;
        self.raise(self.focused);
    }

    pub(crate) fn place(&mut self, desk: (f32, f32), network: &Network) {
        for index in 0..self.panes.len() {
            if self.panes[index].frame.is_some() {
                continue;
            }
            let beneath = self
                .panes
                .iter()
                .filter(|pane| pane.frame.is_some())
                .max_by_key(|pane| pane.z)
                .and_then(|pane| pane.frame);
            let pane = &self.panes[index];
            let w = pane
                .width(network)
                .unwrap_or((desk.0 * NEW_WINDOW_DESK_SHARE.0).round())
                .max(pane.min_width(network))
                .min(desk.0.max(MIN_WIDTH));
            let h = pane
                .height(network)
                .unwrap_or((desk.1 * NEW_WINDOW_DESK_SHARE.1).round())
                .max(MIN_HEIGHT)
                .min(desk.1.max(MIN_HEIGHT));
            let frame = match beneath {
                None => Frame {
                    x: ((desk.0 - w) / 2.).round(),
                    y: ((desk.1 - h) / 2.).round(),
                    w,
                    h,
                },
                Some(under) => {
                    let mut x = under.x + CASCADE;
                    let mut y = under.y + CASCADE;
                    if x + w > desk.0 || y + h > desk.1 {
                        x = INSET;
                        y = INSET;
                    }
                    Frame { x, y, w, h }
                }
            };
            self.panes[index].frame = Some(frame);
        }
        for pane in &mut self.panes {
            let Some(mut frame) = pane.frame else {
                continue;
            };
            let sized_by_its_view = !pane.by_hand;
            let width = pane.width(network).filter(|_| sized_by_its_view);
            if let Some(width) = width {
                let w = width
                    .max(pane.min_width(network))
                    .min(desk.0.max(MIN_WIDTH));
                let x = frame.x + ((frame.w - w) / 2.).round();
                frame.x = x.min(desk.0 - w).max(0.);
                frame.w = w;
            }
            let height = pane.height(network).filter(|_| sized_by_its_view);
            if let Some(height) = height {
                let h = height.max(MIN_HEIGHT).min(desk.1.max(MIN_HEIGHT));
                let y = frame.y + ((frame.h - h) / 2.).round();
                frame.y = y.min(desk.1 - h).max(0.);
                frame.h = h;
            }
            pane.frame = Some(frame.clamped(desk, pane.min_width(network)));
        }
    }

    pub(crate) fn set_frame(
        &mut self,
        index: usize,
        frame: Frame,
        desk: (f32, f32),
        network: &Network,
    ) -> bool {
        let valid = [frame.x, frame.y, frame.w, frame.h]
            .iter()
            .all(|v| v.is_finite());
        match self.panes.get_mut(index) {
            Some(pane) if valid => {
                let frame = Some(frame.clamped(desk, pane.min_width(network)));
                pane.by_hand |= pane.frame != frame;
                pane.frame = frame;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn snap(&mut self, side: Side, network: &Network) {
        let Some(index) = self.front() else {
            return;
        };
        let desk = self.desk();
        let (w, h) = (desk.0 - 2. * INSET, desk.1 - 2. * INSET);
        if w <= 0. || h <= 0. {
            return;
        }
        let (half_w, half_h) = ((w / 2.).round(), (h / 2.).round());
        let frame = match side {
            Side::Left => Frame {
                x: INSET,
                y: INSET,
                w: half_w,
                h,
            },
            Side::Right => Frame {
                x: INSET + half_w,
                y: INSET,
                w: w - half_w,
                h,
            },
            Side::Top => Frame {
                x: INSET,
                y: INSET,
                w,
                h: half_h,
            },
            Side::Bottom => Frame {
                x: INSET,
                y: INSET + half_h,
                w,
                h: h - half_h,
            },
        };
        if self.set_frame(index, frame, desk, network) {
            self.filled = false;
        }
    }

    pub(crate) fn toggle_fill(&mut self) {
        self.filled = !self.filled && self.front().is_some();
    }

    pub(crate) fn hold(&mut self, index: usize) {
        let filled = self.filled;
        let held = self.panes.get(index).and_then(|pane| {
            pane.frame.map(|frame| Held {
                instance: pane.instance,
                frame,
                filled,
            })
        });
        self.held = match self.held {
            Some(_) => None,
            None => held,
        };
        if self.held.is_some() {
            self.filled = false;
        }
    }

    pub(crate) fn release(&mut self, keep: bool, desk: (f32, f32), network: &Network) {
        let Some(held) = self.held.take().filter(|_| !keep) else {
            return;
        };
        if let Some(pane) = self
            .panes
            .iter_mut()
            .find(|pane| pane.instance == held.instance)
        {
            pane.frame = Some(held.frame.clamped(desk, pane.min_width(network)));
            self.filled = held.filled;
        }
    }

    pub(crate) fn set_title(&mut self, instance: u64, title: Option<String>) -> bool {
        let title = title.filter(|title| !title.is_empty());
        match self.panes.iter_mut().find(|pane| pane.instance == instance) {
            Some(pane) if pane.title != title => {
                pane.title = title;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn set_text_size(&mut self, instance: u64, text_size: Option<TextSize>) -> bool {
        match self.panes.iter_mut().find(|pane| pane.instance == instance) {
            Some(pane) if pane.text_size != text_size => {
                pane.text_size = text_size;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn set_showing(&mut self, instance: u64, showing: Option<String>) -> bool {
        let showing = showing.filter(|showing| !showing.is_empty());
        match self.panes.iter_mut().find(|pane| pane.instance == instance) {
            Some(pane) if pane.showing != showing => {
                let went_elsewhere = pane.showing.is_some();
                if went_elsewhere {
                    pane.opened_for = None;
                }
                pane.showing = showing;
                pane.item = None;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn set_item(&mut self, instance: u64, item: Option<String>) -> bool {
        let item = item.filter(|item| !item.is_empty());
        match self.panes.iter_mut().find(|pane| pane.instance == instance) {
            Some(pane) if pane.item != item => {
                pane.item = item;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn under(&self, at: (f32, f32)) -> Option<usize> {
        let (w, h) = self.desk();
        if !(0. ..w).contains(&at.0) || !(self.over..h).contains(&at.1) {
            return None;
        }
        if self.filled {
            return self.front();
        }
        self.stacking().into_iter().rev().find(|&index| {
            self.panes[index].frame.is_some_and(|frame| {
                (frame.x - GRAB..frame.x + frame.w + GRAB).contains(&at.0)
                    && (frame.y - GRAB..frame.y + frame.h + GRAB).contains(&at.1)
            })
        })
    }

    pub(crate) fn stacking(&self) -> Vec<usize> {
        let panes = 0..self.panes.len();
        let mut order: Vec<usize> = panes.filter(|&index| self.on_the_desk(index)).collect();
        order.sort_by_key(|&index| self.panes[index].z);
        order
    }
}

fn covers(above: &[Frame], reach: Frame) -> bool {
    let cuts = |low: f32, high: f32, sides: &dyn Fn(&Frame) -> [f32; 2]| {
        let mut cuts: Vec<f32> = above
            .iter()
            .flat_map(sides)
            .filter(|at| (low..high).contains(at))
            .chain([low, high])
            .collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        cuts
    };
    let xs = cuts(reach.x, reach.x + reach.w, &|frame| {
        [frame.x, frame.x + frame.w]
    });
    let ys = cuts(reach.y, reach.y + reach.h, &|frame| {
        [frame.y, frame.y + frame.h]
    });
    xs.windows(2).all(|x| {
        ys.windows(2).all(|y| {
            let at = ((x[0] + x[1]) / 2., (y[0] + y[1]) / 2.);
            above.iter().any(|frame| {
                (frame.x..frame.x + frame.w).contains(&at.0)
                    && (frame.y..frame.y + frame.h).contains(&at.1)
            })
        })
    })
}

#[cfg(test)]
mod tests;
