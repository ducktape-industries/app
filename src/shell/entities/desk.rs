//! One window's panes: which program is where, the places the desk is split
//! between and which pane has the keys (`ui::layout::Layout`), and the visits
//! Back walks, each pane's its own. Its layers observe it; its methods are its one
//! writer, each a compared edit of the layout (`Slice::edit`), so a move
//! that changes nothing notifies nobody. What crosses windows (a pane
//! popped out or back in, a pop-out closing with its pane) is `Windows`'.
use super::{Rail, Slice};
use crate::runtime::Network;
use crate::ui::layout::{Content, Landing, Layout, Pane, PaneMessage, Seat, Side};
use ducktape_host::history::{Arrival, History, Kept, Return, Steps, Stood};
use ducktape_host::session::TextSize;
use gpui_kit::{Context, Entity};
use std::sync::Arc;
use view_wire::methods::Navigation;

/// A pane on its way from one window to another, and the place its view last named.
pub(crate) struct Crossing {
    pub(crate) pane: Pane,
    pub(crate) stands_at: Option<Vec<u8>>,
}

/// Where a pane stands on the desk that takes it in.
#[derive(Clone, Copy)]
pub(crate) enum Lands {
    /// Over what is read, with the keys.
    InFront,
    /// A tab behind what is read, which stays and keeps the keys; on a desk that shows nothing, in front.
    Behind,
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

    pub(crate) fn steps(&self) -> Steps {
        self.history.steps()
    }

    pub(crate) fn visits(&self) -> Kept {
        self.history.kept()
    }

    /// Whether Back leads somewhere in the pane.
    pub(crate) fn leads_back_from(&self, instance: u64) -> bool {
        self.history.leads_back_in(instance)
    }

    #[cfg(test)]
    pub(crate) fn stands_at(&self, instance: u64) -> Option<Vec<u8>> {
        self.history.place_of(instance)
    }

    pub(crate) fn before(&self, instance: u64) -> bool {
        self.history.before_in(instance)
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

/// How far one press of the keys that size a pane takes its line.
const SIZED_BY_A_KEY: f32 = 32.;

/// The pane with the keys: what the visits go by.
#[derive(PartialEq)]
struct Standing {
    panes: usize,
    front: Option<u64>,
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.pane")
}

impl Desk {
    fn moved(&mut self, edit: impl FnOnce(&mut Layout), cx: &mut Context<Self>) -> bool {
        self.arrived(Arrival::Front, edit, cx)
    }

    fn arrived(
        &mut self,
        arrival: Arrival,
        edit: impl FnOnce(&mut Layout),
        cx: &mut Context<Self>,
    ) -> bool {
        let _timed = timed();
        let before = self.standing();
        let network = &self.network;
        let changed = self.layout.edit(
            |layout| {
                layout.initialized = true;
                edit(layout);
                let front = layout.panes.get(layout.focused());
                let is_handed_a_route = front.filter(|_| arrival != Arrival::Front);
                if let Some(instance) = is_handed_a_route.map(|pane| pane.instance) {
                    layout.handed_a_route(instance);
                }
                layout.settle(network);
            },
            cx,
        );
        self.visit_the_front(arrival, before, cx);
        changed
    }

    fn standing(&self) -> Standing {
        let layout = self.layout.get();
        let front = layout.panes.get(layout.focused()).map(|pane| pane.instance);
        Standing {
            panes: layout.panes.len(),
            front,
        }
    }

    fn visit_the_front(&mut self, arrival: Arrival, before: Standing, cx: &mut Context<Self>) {
        let stands = self.standing();
        if stands == before {
            return;
        }
        let steps = self.history.steps();
        let layout = self.layout.get();
        self.history
            .retain(|seat| layout.panes.iter().any(|pane| pane.instance == seat));
        if let Some(front) = stands.front {
            self.history.stand_in(front);
            self.history.arrive(front, arrival);
        }
        if steps != self.history.steps() {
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
        let steps = self.history.steps();
        let stood = match step {
            Navigation::Visit(place) => {
                self.history.visit(instance, place);
                None
            }
            Navigation::Replace(place) => self.history.replace(instance, place),
            Navigation::Done => return None,
            Navigation::Back => {
                let step = self.history.back_asked();
                self.returned(step, cx);
                return None;
            }
        };
        if steps != self.history.steps() {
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

    /// Back as a browser's tab takes it: on into the other panes once nothing is before the person in theirs.
    pub(crate) fn back_in_window(&mut self, cx: &mut Context<Self>) {
        let step = self.history.back_in_window();
        self.returned(step, cx);
    }

    pub(crate) fn forward_in_window(&mut self, cx: &mut Context<Self>) {
        let step = self.history.forward_in_window();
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
        if let Some((program, place)) = panes[index].program().zip(place) {
            let stood = self.history.stood();
            ducktape_host::runtime::return_to(&self.network, program, seat, place, stood);
        }
        self.moved(|layout| _ = layout.focus(index), cx);
        cx.notify();
    }

    pub(crate) fn select(&mut self, content: impl Into<Content>, cx: &mut Context<Self>) {
        self.moved(|layout| _ = layout.select(content), cx);
    }

    pub(crate) fn open(
        &mut self,
        content: impl Into<Content>,
        seat: Seat<'_>,
        cx: &mut Context<Self>,
    ) {
        self.moved(|layout| _ = layout.open(content, seat), cx);
    }

    pub(crate) fn open_for_link(
        &mut self,
        program: &'static str,
        seat: Seat<'_>,
        cx: &mut Context<Self>,
    ) {
        self.arrived(Arrival::Link, |layout| _ = layout.open(program, seat), cx);
    }

    pub(crate) fn focus_for_link(&mut self, index: usize, cx: &mut Context<Self>) {
        self.arrived(Arrival::Link, |layout| _ = layout.focus(index), cx);
    }

    pub(crate) fn another(&mut self, content: impl Into<Content>, cx: &mut Context<Self>) {
        self.moved(|layout| layout.another(content), cx);
    }

    pub(crate) fn open_new(
        &mut self,
        program: &'static str,
        opened_for: Option<String>,
        beside: Option<u64>,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> u64 {
        let mut opened = 0;
        self.arrived(
            arrival,
            |layout| opened = layout.open_new(program, opened_for, beside, true),
            cx,
        );
        opened
    }

    /// `program` to the right of the pane `asking`, or of the one with the keys, which has them after it:
    /// what the person reads stays. While one pane covers the split, nothing is seen beside it.
    pub(crate) fn open_aside(
        &mut self,
        program: &'static str,
        opened_for: Option<String>,
        asking: Option<u64>,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> u64 {
        let asking = asking.and_then(|instance| self.get().index_of(instance));
        if let Some(index) = asking {
            self.focus(index, cx);
        }
        let is_seen = self.get().shows_every_place();
        let onto = self.on_that_side(Side::Right).filter(|_| is_seen);
        let least = crate::ui::layout::least_width(&self.network, program);
        let has_nothing_to_stay = self.get().front_pane().is_none_or(Pane::is_empty);
        let front_arrival = match has_nothing_to_stay {
            true => arrival,
            false => Arrival::Front,
        };
        let mut opened = 0;
        self.arrived(
            front_arrival,
            |layout| opened = layout.open_aside(program, opened_for, onto, least),
            cx,
        );
        let is_handed_a_route_behind = front_arrival != arrival;
        if is_handed_a_route_behind {
            self.history.hand_behind(opened);
            self.edit(|layout| layout.handed_a_route(opened), cx);
        }
        opened
    }

    pub(crate) fn open_at(
        &mut self,
        program: &'static str,
        opened_for: Option<String>,
        landing: Landing,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> u64 {
        let mut opened = 0;
        self.arrived(
            arrival,
            |layout| opened = layout.open_at(program, opened_for, landing),
            cx,
        );
        opened
    }

    pub(crate) fn put(&mut self, index: usize, landing: Landing, cx: &mut Context<Self>) {
        self.moved(|layout| layout.put(index, landing), cx);
    }

    pub(crate) fn focus(&mut self, index: usize, cx: &mut Context<Self>) {
        self.moved(|layout| _ = layout.focus(index), cx);
    }

    pub(crate) fn close(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Pane> {
        let mut taken = None;
        self.moved(|layout| taken = layout.close(index), cx);
        taken
    }

    pub(crate) fn popin(&mut self, pane: Pane, arrival: Arrival, cx: &mut Context<Self>) {
        self.arrived(arrival, |layout| layout.popin(pane), cx);
    }

    pub(crate) fn take_out(&mut self, index: usize, cx: &mut Context<Self>) -> Option<Crossing> {
        let instance = self.get().panes.get(index)?.instance;
        let stands_at = self.history.place_of(instance);
        let pane = self.close(index, cx)?;
        Some(Crossing { pane, stands_at })
    }

    pub(crate) fn take_in(&mut self, crossing: Crossing, lands: Lands, cx: &mut Context<Self>) {
        let Crossing { pane, stands_at } = crossing;
        let instance = pane.instance;
        match lands {
            Lands::InFront => self.popin(pane, Arrival::Front, cx),
            Lands::Behind => _ = self.moved(|layout| layout.popin_behind(pane), cx),
        }
        if let Some(place) = stands_at {
            self.navigate(instance, Navigation::Replace(place), cx);
        }
    }

    pub(crate) fn cycle(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.moved(|layout| _ = layout.cycle(forward), cx);
    }

    pub(crate) fn turn(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.moved(|layout| _ = layout.turn(forward), cx);
    }

    pub(crate) fn turn_to_nth(&mut self, nth: usize, cx: &mut Context<Self>) {
        self.moved(|layout| _ = layout.turn_to_nth(nth), cx);
    }

    pub(crate) fn toggle_alone(&mut self, index: usize, cx: &mut Context<Self>) {
        self.moved(|layout| layout.toggle_alone(index), cx);
    }

    pub(crate) fn toggle_the_front_alone(&mut self, cx: &mut Context<Self>) {
        if let Some(front) = self.get().front() {
            self.toggle_alone(front, cx);
        }
    }

    pub(crate) fn go_to_nth(&mut self, nth: usize, cx: &mut Context<Self>) {
        self.moved(|layout| _ = layout.go_to_nth(nth), cx);
    }

    /// What stands on that side of the pane with the keys: of several, the one the person was in last.
    fn on_that_side(&self, side: Side) -> Option<u64> {
        let there = self.get().beside_the_front(side);
        let mut visited = self.history.seats().rev();
        let last = visited.find(|seat| there.contains(seat));
        last.or(there.first().copied())
    }

    pub(crate) fn go(&mut self, side: Side, cx: &mut Context<Self>) {
        let there = self.on_that_side(side);
        let index = there.and_then(|instance| self.get().index_of(instance));
        if let Some(index) = index {
            self.focus(index, cx);
        }
    }

    /// While one pane covers the split, nothing is seen beside it.
    pub(crate) fn carry(&mut self, side: Side, cx: &mut Context<Self>) {
        let is_seen = self.get().shows_every_place();
        let onto = self.on_that_side(side).filter(|_| is_seen);
        self.moved(|layout| layout.carry(side, onto), cx);
    }

    pub(crate) fn size(&mut self, side: Side, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.size(side, SIZED_BY_A_KEY), cx);
    }

    pub(crate) fn move_line(&mut self, line: usize, at: f32, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.move_line(line, at), cx);
    }

    pub(crate) fn even_out(&mut self, line: usize, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.even_out(line), cx);
    }

    pub(crate) fn settle(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let network = &self.network;
        self.layout.edit(|layout| layout.settle(network), cx);
    }

    pub(crate) fn say_title(&mut self, instance: u64, title: String, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.say_title(instance, title), cx);
    }

    pub(crate) fn turned(&mut self, instance: u64, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.turned(instance), cx);
    }

    pub(crate) fn came(&mut self, instance: u64, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.came(instance), cx);
    }

    pub(crate) fn stopped(&mut self, instance: u64, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.stopped(instance), cx);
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

    pub(crate) fn names_what_it_opened(
        &mut self,
        instance: u64,
        item: String,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.edit(|layout| layout.names_what_it_opened(instance, item), cx);
    }

    pub(crate) fn take_up(
        &mut self,
        mut kept: Layout,
        visits: Option<&Kept>,
        cx: &mut Context<Self>,
    ) {
        let handed_a_route = kept.panes.iter().filter(|pane| pane.showing.is_some());
        let handed_a_route: Vec<u64> = handed_a_route.map(|pane| pane.instance).collect();
        for instance in handed_a_route {
            self.history.hand_behind(instance);
            kept.handed_a_route(instance);
        }
        if let Some(visits) = visits {
            self.history.take_up(visits);
        }
        self.moved(
            |layout| {
                let opened = std::mem::replace(layout, kept);
                layout.set_unread(opened.unread());
                layout.over = opened.over;
                layout.desk = opened.desk.or(layout.desk);
                for pane in opened.panes {
                    layout.popin(pane);
                }
            },
            cx,
        );
    }

    pub(crate) fn resize(&mut self, desk: (f32, f32), cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|layout| layout.desk = Some(desk), cx);
    }

    pub(crate) fn stand_over(&mut self, over: f32, cx: &mut Context<Self>) {
        self.layout.edit(|layout| layout.over = over, cx);
    }

    pub(crate) fn seed(&mut self, program: &'static str, cx: &mut Context<Self>) {
        if self.get().initialized {
            return;
        }
        self.moved(|layout| _ = layout.select(program), cx);
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let steps = std::mem::take(&mut self.history).steps();
        self.edit(Layout::clear, cx);
        if steps != self.history.steps() {
            cx.notify();
        }
    }

    pub(crate) fn moved_by(&mut self, message: PaneMessage, cx: &mut Context<Self>) {
        match message {
            PaneMessage::Select(program) => self.select(program, cx),
            PaneMessage::Open(program) => self.open(program, Seat::Any, cx),
            PaneMessage::Aside(program) => {
                _ = self.open_aside(program, None, None, Arrival::Front, cx)
            }
            PaneMessage::Back => self.back(cx),
            PaneMessage::Forward => self.forward(cx),
            PaneMessage::Another(content) => self.another(content, cx),
            PaneMessage::Focus(index) => self.focus(index, cx),
            PaneMessage::Cycle { forward } => self.cycle(forward, cx),
            PaneMessage::Turn { forward } => self.turn(forward, cx),
            PaneMessage::Tab(nth) => self.turn_to_nth(nth, cx),
            PaneMessage::Alone(index) => self.toggle_alone(index, cx),
            PaneMessage::Place(nth) => self.go_to_nth(nth, cx),
            PaneMessage::Go(side) => self.go(side, cx),
            PaneMessage::Carry(side) => self.carry(side, cx),
            PaneMessage::Size(side) => self.size(side, cx),
            PaneMessage::Put(index, landing) => self.put(index, landing, cx),
            PaneMessage::Close(index) => _ = self.close(index, cx),
            PaneMessage::CloseTabs(index) => _ = self.moved(|layout| layout.close_tabs(index), cx),
            PaneMessage::PopOut { .. } | PaneMessage::PopIn => {}
        }
    }

    pub(crate) fn holds(&self, content: impl Into<Content>) -> bool {
        let content = content.into();
        self.get().panes.iter().any(|pane| pane.content == content)
    }
}
