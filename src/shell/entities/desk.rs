//! One window's panes: which program is where, their frames on the desk,
//! their stacking, which is in front, which the keyboard holds
//! (`ui::layout::Layout`). Its layers observe it; its methods are its one
//! writer, each a compared edit of the layout (`Slice::edit`), so a move
//! that changes nothing notifies nobody. What crosses windows (a pane
//! popped out or back in, a pop-out closing with its pane) is `Windows`'.
use super::{Rail, Slice};
use crate::runtime::Network;
use crate::ui::layout::{Frame, Layout, Pane, PaneMessage, Seat, Side};
use ducktape_host::history::{Arrival, History, Return, Stood};
use ducktape_host::session::TextSize;
use gpui_kit::{Context, Entity};
use std::sync::Arc;
use view_wire::methods::Navigation;

/// A pane on its way from one window to another, and the place its view last named.
pub(crate) struct Crossing {
    pub(crate) pane: Pane,
    pub(crate) stands_at: Option<Vec<u8>>,
}

pub(crate) struct Desk {
    layout: Slice<Layout>,
    network: Arc<Network>,
    history: History,
}

impl Desk {
    pub(crate) fn new(layout: Layout, network: Arc<Network>) -> Self {
        Self {
            layout: Slice::new(layout),
            network,
            history: History::default(),
        }
    }

    /// Whether the network's programs are unread is `rail`'s to say, and which panes that leaves on
    /// the desk is the layout's.
    pub(crate) fn follow(&mut self, rail: &Entity<Rail>, cx: &mut Context<Self>) {
        self.set_unread(rail.read(cx).unread(), cx);
        cx.observe(rail, |desk, rail, cx| {
            let unread = rail.read(cx).unread();
            desk.set_unread(unread, cx);
        })
        .detach();
    }

    fn set_unread(&mut self, unread: bool, cx: &mut Context<Self>) {
        if self.get().unread() == unread {
            return;
        }
        let network = &self.network;
        self.layout.edit(
            |layout| {
                layout.set_unread(unread);
                layout.settle(network);
            },
            cx,
        );
    }

    pub(crate) fn network(&self) -> &Arc<Network> {
        &self.network
    }

    pub(crate) fn leads_back(&self) -> bool {
        self.history.leads_back()
    }

    pub(crate) fn before(&self, instance: u64) -> bool {
        self.history.before(instance).unwrap_or_default()
    }
}

impl std::ops::Deref for Desk {
    type Target = Slice<Layout>;

    fn deref(&self) -> &Slice<Layout> {
        &self.layout
    }
}

impl std::ops::DerefMut for Desk {
    fn deref_mut(&mut self) -> &mut Slice<Layout> {
        &mut self.layout
    }
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.pane")
}

impl Desk {
    fn moved(&mut self, edit: impl FnOnce(&mut Layout, &Network), cx: &mut Context<Self>) -> bool {
        self.arrived(Arrival::Front, edit, cx)
    }

    fn arrived(
        &mut self,
        arrival: Arrival,
        edit: impl FnOnce(&mut Layout, &Network),
        cx: &mut Context<Self>,
    ) -> bool {
        let _timed = timed();
        let network = &self.network;
        let panes_before = self.pane_instances();
        let changed = self.layout.edit(
            |layout| {
                layout.initialized = true;
                edit(layout, network);
                layout.settle(network);
            },
            cx,
        );
        self.visit_the_front(arrival, panes_before, cx);
        changed
    }

    fn pane_instances(&self) -> (usize, Option<u64>) {
        let layout = self.layout.get();
        let front = layout.panes.get(layout.focused()).map(|pane| pane.instance);
        (layout.panes.len(), front)
    }

    fn visit_the_front(
        &mut self,
        arrival: Arrival,
        panes_before: (usize, Option<u64>),
        cx: &mut Context<Self>,
    ) {
        let panes = self.pane_instances();
        if panes == panes_before {
            return;
        }
        let led_back = self.history.leads_back();
        let layout = self.layout.get();
        self.history
            .retain(|seat| layout.panes.iter().any(|pane| pane.instance == seat));
        if let Some(front) = panes.1 {
            self.history.arrive(front, arrival);
        }
        if led_back != self.history.leads_back() {
            cx.notify();
        }
    }

    pub(crate) fn left_at(&mut self, instance: u64, stood: Stood) {
        self.history.left_at(instance, stood);
    }

    pub(crate) fn navigate(
        &mut self,
        instance: u64,
        step: Navigation,
        cx: &mut Context<Self>,
    ) -> Option<Stood> {
        let led_back = self.history.leads_back();
        let stood = match step {
            Navigation::Visit(place) => {
                self.history.visit(instance, place);
                None
            }
            Navigation::Replace(place) => self.history.replace(instance, place),
            Navigation::Back => {
                let step = self.history.back_asked();
                self.returned(step, cx);
                return None;
            }
        };
        if led_back != self.history.leads_back() {
            cx.notify();
        }
        stood
    }

    pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
        let step = self.history.back();
        self.returned(step, cx);
    }

    pub(crate) fn forward(&mut self, cx: &mut Context<Self>) {
        let step = self.history.forward();
        self.returned(step, cx);
    }

    fn returned(&mut self, step: Return, cx: &mut Context<Self>) {
        let (seat, place) = match step {
            Return::Root => return,
            Return::Focus(seat) => (seat, None),
            Return::Restore(seat, place) => (seat, Some(place)),
        };
        let panes = &self.layout.get().panes;
        let Some(index) = panes.iter().position(|pane| pane.instance == seat) else {
            return;
        };
        let program = panes[index].program;
        if let Some(place) = place {
            let stood = self.history.stood();
            ducktape_host::runtime::return_to(&self.network, program, seat, place, stood);
        }
        self.moved(|layout, _| _ = layout.focus(index), cx);
        cx.notify();
    }

    pub(crate) fn select(&mut self, program: &'static str, cx: &mut Context<Self>) {
        self.moved(|layout, _| _ = layout.select(program), cx);
    }

    pub(crate) fn open(&mut self, program: &'static str, seat: Seat, cx: &mut Context<Self>) {
        self.moved(|layout, _| _ = layout.open(program, seat), cx);
    }

    pub(crate) fn open_for_link(
        &mut self,
        program: &'static str,
        seat: Seat,
        cx: &mut Context<Self>,
    ) {
        self.arrived(
            Arrival::Link,
            |layout, _| _ = layout.open(program, seat),
            cx,
        );
    }

    pub(crate) fn focus_for_link(&mut self, index: usize, cx: &mut Context<Self>) {
        self.arrived(Arrival::Link, |layout, _| _ = layout.focus(index), cx);
    }

    pub(crate) fn split(&mut self, program: &'static str, cx: &mut Context<Self>) {
        self.moved(|layout, _| layout.split(program), cx);
    }

    pub(crate) fn open_beside(
        &mut self,
        program: &'static str,
        showing: String,
        cx: &mut Context<Self>,
    ) {
        self.moved(|layout, _| layout.open_beside(program, showing), cx);
    }

    pub(crate) fn open_new(
        &mut self,
        program: &'static str,
        opened_for: Option<String>,
        beside: Option<u64>,
        in_front: bool,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> u64 {
        let mut opened = 0;
        let front_arrival = match in_front {
            true => arrival,
            false => Arrival::Front,
        };
        self.arrived(
            front_arrival,
            |layout, _| opened = layout.open_new(program, opened_for, beside, in_front),
            cx,
        );
        let is_handed_a_route_behind = front_arrival != arrival;
        if is_handed_a_route_behind {
            self.history.hand_behind(opened);
        }
        opened
    }

    pub(crate) fn focus(&mut self, index: usize, cx: &mut Context<Self>) {
        self.moved(|layout, _| _ = layout.focus(index), cx);
    }

    pub(crate) fn close(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Pane> {
        let mut taken = None;
        self.moved(|layout, _| taken = layout.close(index), cx);
        taken
    }

    pub(crate) fn popin(&mut self, pane: Pane, arrival: Arrival, cx: &mut Context<Self>) {
        self.arrived(arrival, |layout, _| layout.popin(pane), cx);
    }

    pub(crate) fn take_out(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Crossing> {
        let instance = self.get().panes.get(index)?.instance;
        let stands_at = self.history.place_of(instance);
        let pane = self.close(index, cx)?;
        Some(Crossing { pane, stands_at })
    }

    pub(crate) fn take_in(&mut self, crossing: Crossing, cx: &mut Context<Self>) {
        let Crossing { pane, stands_at } = crossing;
        let instance = pane.instance;
        self.popin(pane, Arrival::Front, cx);
        if let Some(place) = stands_at {
            self.navigate(instance, Navigation::Replace(place), cx);
        }
    }

    pub(crate) fn cycle(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.moved(|layout, _| _ = layout.cycle(forward), cx);
    }

    pub(crate) fn fill(&mut self, cx: &mut Context<Self>) {
        self.moved(|layout, _| layout.toggle_fill(), cx);
    }

    pub(crate) fn snap(&mut self, side: Side, cx: &mut Context<Self>) {
        self.moved(|layout, network| layout.snap(side, network), cx);
    }

    pub(crate) fn set_frame(&mut self, index: usize, frame: Frame, cx: &mut Context<Self>) {
        self.moved(
            |layout, network| {
                let desk = layout.desk();
                layout.set_frame(index, frame, desk, network);
            },
            cx,
        );
    }

    pub(crate) fn hold(&mut self, index: usize, cx: &mut Context<Self>) {
        self.moved(|layout, _| layout.hold(index), cx);
    }

    pub(crate) fn release(&mut self, keep: bool, cx: &mut Context<Self>) {
        self.moved(
            |layout, network| {
                let desk = layout.desk();
                layout.release(keep, desk, network);
            },
            cx,
        );
    }

    pub(crate) fn drop_hold(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.held = None, cx);
    }

    pub(crate) fn settle(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let network = &self.network;
        self.layout.edit(|layout| layout.settle(network), cx);
    }

    pub(crate) fn set_title(&mut self, instance: u64, title: String, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| _ = layout.set_title(instance, Some(title)), cx);
    }

    pub(crate) fn set_text_size(
        &mut self,
        instance: u64,
        text_size: Option<TextSize>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.edit(|layout| _ = layout.set_text_size(instance, text_size), cx);
    }

    pub(crate) fn set_showing(&mut self, instance: u64, route: String, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| _ = layout.set_showing(instance, Some(route)), cx);
    }

    pub(crate) fn set_item(&mut self, instance: u64, item: String, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| _ = layout.set_item(instance, Some(item)), cx);
    }

    pub(crate) fn take_up(&mut self, kept: Layout, cx: &mut Context<Self>) {
        let handed_a_route = kept.panes.iter().filter(|pane| pane.showing.is_some());
        for pane in handed_a_route {
            self.history.hand_behind(pane.instance);
        }
        self.moved(
            |layout, _| {
                let opened = std::mem::replace(layout, kept);
                layout.set_unread(opened.unread());
                layout.over = opened.over;
                if let Some(desk) = opened.desk {
                    layout.measure(desk);
                }
                for pane in opened.panes {
                    layout.popin(pane);
                }
            },
            cx,
        );
    }

    pub(crate) fn resize(&mut self, desk: (f32, f32), cx: &mut Context<Self>) {
        let _timed = timed();
        let network = &self.network;
        self.layout.edit(
            |layout| {
                layout.measure(desk);
                layout.settle(network);
            },
            cx,
        );
    }

    pub(crate) fn stand_over(&mut self, over: f32, cx: &mut Context<Self>) {
        self.layout.edit(|layout| layout.over = over, cx);
    }

    pub(crate) fn seed(&mut self, program: &'static str, cx: &mut Context<Self>) {
        if self.get().initialized {
            return;
        }
        self.moved(|layout, _| _ = layout.select(program), cx);
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let led_back = std::mem::take(&mut self.history).leads_back();
        self.edit(Layout::clear, cx);
        if led_back {
            cx.notify();
        }
    }

    pub(crate) fn moved_by(&mut self, message: PaneMessage, cx: &mut Context<Self>) {
        match message {
            PaneMessage::Select(program) => self.select(program, cx),
            PaneMessage::Open(program) => self.open(program, Seat::Any, cx),
            PaneMessage::Back => self.back(cx),
            PaneMessage::Forward => self.forward(cx),
            PaneMessage::Split(program) => self.split(program, cx),
            PaneMessage::Focus(index) => self.focus(index, cx),
            PaneMessage::Cycle { forward } => self.cycle(forward, cx),
            PaneMessage::Fill => self.fill(cx),
            PaneMessage::Snap(side) => self.snap(side, cx),
            PaneMessage::Frame(index, frame) => self.set_frame(index, frame, cx),
            PaneMessage::Hold(index) => self.hold(index, cx),
            PaneMessage::Release { keep } => self.release(keep, cx),
            PaneMessage::Close(index) => _ = self.close(index, cx),
            PaneMessage::PopOut { .. } | PaneMessage::PopIn => {}
        }
    }

    pub(crate) fn holds(&self, program: &str) -> bool {
        self.get().panes.iter().any(|pane| pane.program == program)
    }
}
