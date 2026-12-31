//! What the sidebar slots hear from the shell: each window's panes' items and titles, each network's
//! rail, which of its programs have no door of their own, its notification centre's unread items, and
//! whether the app still greets a new account there, published to `runtime::slot` as their slices move
//! (never a block); and what the slots of each window seat: a console's sidebar the `sidebar` role, its
//! bell the view that lists the person's notices (`Rail::notices`), ahead of the first press there, and
//! over every screen of it the view the network keeps there (`Rail::over_all`), but in the control
//! center, which has no screens. Another window's bell seats its view as it is first opened. A network
//! covered in its console keeps its slots' views, which hear of no window of its own.
use super::{Derived, Nets, Overlay, Overlays, Popover, Reads, Windows};
use crate::runtime::{ProgramList, WindowKey, slot};
use crate::shell::WindowKind;
use crate::shell::layouts::DrawnLayout;
use crate::ui::layout::Layout;
use ducktape_host::locale::{Languages, Tongue};
use ducktape_host::session::slot_feed::{publish_rail, publish_unread, sidebar_of};
use gpui_kit::{AnyEntity, AppContext as _, Context, Entity, Subscription, WeakEntity};
use view_wire::methods::{SlotPane, SlotWindow};

pub(crate) struct SlotFeed {
    windows: WeakEntity<Windows>,
    nets: Entity<Nets>,
    heard: Vec<Subscription>,
    slices: Vec<AnyEntity>,
    _observing: [Subscription; 3],
}

impl SlotFeed {
    pub(crate) fn new(
        windows: &Entity<Windows>,
        nets: &Entity<Nets>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            windows: windows.downgrade(),
            nets: nets.clone(),
            heard: Vec::new(),
            slices: Vec::new(),
            _observing: [
                cx.observe(windows, |this, _, cx| this.rewire(cx)),
                cx.observe(nets, |this, _, cx| this.rewire(cx)),
                cx.observe_global::<Languages>(|this, cx| this.publish(cx)),
            ],
        };
        this.rewire(cx);
        this
    }

    fn rewire(&mut self, cx: &mut Context<Self>) {
        let Some(windows) = self.windows.upgrade() else {
            return;
        };
        let (desks, nets) = {
            let windows = windows.read(cx);
            let desks: Vec<_> = (windows.by_window().iter())
                .map(|(key, own)| {
                    let layout = own.layout.clone();
                    (*key, own.desk.clone(), own.overlays.clone(), layout)
                })
                .collect();
            (desks, self.nets.read(cx).held())
        };
        let (mut heard, mut slices) = (Vec::new(), Vec::new());
        for (key, desk, overlays, layout) in desks {
            let listed = desk.clone();
            let listing = cx
                .new(|cx| Derived::new(move |reads| window_of(key, reads.read(&listed).get()), cx));
            heard.push(cx.observe(&listing, |this, _, cx| this.publish(cx)));
            let rung =
                cx.new(|cx| Derived::new(move |reads| bell_is_open(reads.read(&overlays)), cx));
            heard.push(cx.observe(&rung, |this, _, cx| this.publish(cx)));
            heard.push(cx.observe(&layout, |this, _, cx| this.publish(cx)));
            slices.extend([listing.into_any(), rung.into_any()]);
        }
        for net in nets {
            let session = net.session.clone();
            let chain_id = cx
                .new(|cx| Derived::new(move |reads| reads.read(&session).get().chain.clone(), cx));
            let (chain, rail) = (net.chain.clone(), net.rail.clone());
            let role = move |reads: &Reads| sidebar_of(reads.read(&chain), reads.read(&rail));
            let role = cx.new(|cx| Derived::new(role, cx));
            heard.push(cx.observe(&chain_id, |this, _, cx| this.publish(cx)));
            heard.push(cx.observe(&role, |this, _, cx| this.publish(cx)));
            heard.push(cx.observe(&net.rail, |this, _, cx| this.publish(cx)));
            heard.push(cx.observe(&net.notifications, |this, _, cx| this.publish(cx)));
            slices.extend([chain_id.into_any(), role.into_any()]);
        }
        self.heard = heard;
        self.slices = slices;
        self.publish(cx);
    }

    fn publish(&mut self, cx: &mut Context<Self>) {
        let Some(windows) = self.windows.upgrade() else {
            return;
        };
        let (front, owned, nets) = {
            let windows = windows.read(cx);
            let owned = windows.seatings();
            (windows.front(), owned, self.nets.read(cx).held())
        };
        for net in nets {
            let chain = net.session.read(cx).get().chain.clone();
            let sidebar = sidebar_of(net.chain.read(cx), net.rail.read(cx));
            let mut shown = Vec::new();
            for own in owned.iter().filter(|own| own.net == net) {
                let console = own.kind == WindowKind::Console;
                let seated = sidebar.filter(|_| console);
                own.sidebar.update(cx, |slot, cx| slot.seat(seated, cx));
                let is_open = bell_is_open(own.overlays.read(cx));
                let has = own.bell.read(cx).hosted().map(|hosted| hosted.program);
                let rail = net.rail.read(cx);
                let is_listed = rail.list() != ProgramList::Coming;
                let is_wanted = is_open | has.is_some() | (console & is_listed);
                let notices = rail.notices(has).filter(|_| is_wanted);
                let has = own.over_all.read(cx).hosted().map(|hosted| hosted.program);
                let has_screens = console & (*own.layout.read(cx).get() != DrawnLayout::Headless);
                let over_all = rail.over_all(has).filter(|_| has_screens);
                own.bell.update(cx, |slot, cx| slot.seat(notices, cx));
                own.over_all.update(cx, |slot, cx| slot.seat(over_all, cx));
                if !own.covered {
                    shown.push(window_of(own.key, own.desk.read(cx).get()));
                }
            }
            slot::publish_windows(&chain, front.map(number), shown);
            slot::publish_greeting(&chain, windows.read(cx).greets(&net, cx));
            publish_rail(&chain, net.rail.read(cx), Tongue::of(cx));
            publish_unread(net.notifications.read(cx));
        }
    }
}

/// Whether the person has the bell's menu open.
pub(super) fn bell_is_open(overlays: &Overlays) -> bool {
    *overlays.get() == Some(Overlay::Menu(Popover::Notifications))
}

fn number(key: WindowKey) -> u32 {
    u32::try_from(key.0).unwrap_or(u32::MAX)
}

fn window_of(key: WindowKey, layout: &Layout) -> SlotWindow {
    let views: Vec<(usize, &str, &crate::ui::layout::Pane)> = layout
        .panes
        .iter()
        .enumerate()
        .filter_map(|(index, pane)| Some((index, pane.program()?, pane)))
        .collect();
    let front_pane = views
        .iter()
        .position(|(index, ..)| layout.front() == Some(*index))
        .unwrap_or(views.len());
    let panes = views
        .iter()
        .map(|(_, program, pane)| SlotPane {
            program: (*program).to_owned(),
            item: pane.item.clone().unwrap_or_default(),
            title: pane.title().unwrap_or_default().to_owned(),
        })
        .collect();
    SlotWindow {
        window: number(key),
        panes,
        front_pane: u32::try_from(front_pane).unwrap_or(u32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_lists_its_views_with_their_items_and_titles_and_which_is_in_front() {
        let mut layout = Layout::default();
        let mut chat = crate::ui::layout::Pane::new("chat");
        chat.item = Some("general".into());
        let pages = crate::ui::layout::Pane::new("pages");
        let instance = chat.instance;
        layout.panes = vec![chat, pages];
        layout.set_title(instance, Some("#general".into()));
        layout.focus(1);
        let shown = window_of(WindowKey(3), &layout);
        assert_eq!(shown.window, 3);
        assert_eq!(shown.front_pane, 1);
        let said: Vec<(&str, &str, &str)> = shown
            .panes
            .iter()
            .map(|pane| {
                (
                    pane.program.as_str(),
                    pane.item.as_str(),
                    pane.title.as_str(),
                )
            })
            .collect();
        assert_eq!(said, [("chat", "general", "#general"), ("pages", "", "")]);
    }

    #[test]
    fn a_pane_is_listed_at_the_place_it_left_until_the_item_of_its_new_one_is_named() {
        let mut layout = Layout::default();
        layout.another("chat");
        let instance = layout.panes[0].instance;
        let turns = |layout: &mut Layout, room: &str| {
            layout.say_title(instance, format!("#{room}"));
            layout.set_showing(instance, Some(room.to_owned()));
            layout.turned(instance);
        };
        let named = |layout: &mut Layout, room: &str| {
            layout.set_item(instance, Some(room.to_owned()));
            layout.turned(instance);
        };
        let listed = |layout: &Layout| {
            let pane = window_of(WindowKey(1), layout).panes.remove(0);
            (pane.item, pane.title)
        };
        let room = |room: &str| (room.to_owned(), format!("#{room}"));
        turns(&mut layout, "general");
        assert_eq!(listed(&layout), (String::new(), String::new()));
        named(&mut layout, "general");
        assert_eq!(listed(&layout), room("general"));
        turns(&mut layout, "random");
        assert_eq!(listed(&layout), room("general"));
        named(&mut layout, "random");
        assert_eq!(listed(&layout), room("random"));
    }

    #[test]
    fn a_focused_pane_that_is_no_view_leaves_no_pane_in_front() {
        let mut layout = Layout::default();
        layout.panes = vec![
            crate::ui::layout::Pane::new("chat"),
            crate::ui::layout::Pane::new(crate::ui::layout::Content::Help),
        ];
        layout.focus(1);
        let shown = window_of(WindowKey(1), &layout);
        assert_eq!(shown.panes.len(), 1);
        assert_eq!(shown.front_pane, 1);
    }
}
