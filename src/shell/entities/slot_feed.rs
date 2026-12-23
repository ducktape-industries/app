//! What the sidebar slots hear from the shell: each window's panes' items and titles, each network's
//! rail, which of its programs have no door of their own, and its notification centre's unread items, published to `runtime::slot` as their slices
//! move (never a block); and what each console's slot seats: the `sidebar` role, in Sidebar layout.
//! A network covered in its console keeps its slot's view, which hears of no window of its own.
use super::{Derived, Nets, Prefs, Slice, Windows};
use crate::runtime::{WindowKey, slot};
use crate::shell::WindowKind;
use crate::ui::layout::Layout;
use gpui_kit::{AnyEntity, AppContext as _, Context, Entity, Subscription, WeakEntity};
use view_wire::methods::{
    SlotDoorless, SlotPane, SlotRail, SlotRow, SlotUnread, SlotUnreadItem, SlotWindow,
};

pub(crate) struct SlotFeed {
    windows: WeakEntity<Windows>,
    nets: Entity<Nets>,
    prefs: Entity<Slice<Prefs>>,
    heard: Vec<Subscription>,
    slices: Vec<AnyEntity>,
    _observing: [Subscription; 3],
}

impl SlotFeed {
    pub(crate) fn new(
        windows: &Entity<Windows>,
        nets: &Entity<Nets>,
        prefs: &Entity<Slice<Prefs>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            windows: windows.downgrade(),
            nets: nets.clone(),
            prefs: prefs.clone(),
            heard: Vec::new(),
            slices: Vec::new(),
            _observing: [
                cx.observe(windows, |this, _, cx| this.rewire(cx)),
                cx.observe(nets, |this, _, cx| this.rewire(cx)),
                cx.observe(prefs, |this, _, cx| this.publish(cx)),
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
                .map(|(key, own)| (*key, own.desk.clone()))
                .collect();
            (desks, self.nets.read(cx).held())
        };
        let (mut heard, mut slices) = (Vec::new(), Vec::new());
        for (key, desk) in desks {
            let listed = desk.clone();
            let listing = cx
                .new(|cx| Derived::new(move |reads| window_of(key, reads.read(&listed).get()), cx));
            heard.push(cx.observe(&listing, |this, _, cx| this.publish(cx)));
            slices.push(listing.into_any());
        }
        for net in nets {
            let session = net.session.clone();
            let chain_id = cx
                .new(|cx| Derived::new(move |reads| reads.read(&session).get().chain.clone(), cx));
            let chain = net.chain.clone();
            let role = cx.new(|cx| Derived::new(move |reads| sidebar_of(reads.read(&chain)), cx));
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
        let layout = self.prefs.read(cx).get().layout_or_default();
        let in_the_sidebar_layout = layout == crate::backend::Layout::Sidebar;
        let (front, owned, nets) = {
            let windows = windows.read(cx);
            let owned = windows.seatings();
            (windows.front(), owned, self.nets.read(cx).held())
        };
        for net in nets {
            let chain = net.session.read(cx).get().chain.clone();
            let sidebar = sidebar_of(net.chain.read(cx));
            let mut shown = Vec::new();
            for own in owned.iter().filter(|own| own.net == net) {
                let console = own.kind == WindowKind::Console;
                let seated = sidebar.filter(|_| console & in_the_sidebar_layout);
                own.sidebar.update(cx, |slot, cx| slot.seat(seated, cx));
                if !own.covered {
                    shown.push(window_of(own.key, own.desk.read(cx).get()));
                }
            }
            slot::publish_windows(&chain, front.map(number), shown);
            let rail = net.rail.read(cx);
            slot::publish_doorless(&chain, doorless_of(rail.rows()));
            let rows = rail
                .rows()
                .iter()
                .filter(|row| row.ships == crate::runtime::Ships::View)
                .map(|row| SlotRow {
                    program: row.program.to_owned(),
                    label: row.label.clone(),
                    group: row.group.clone(),
                    badge: rail.badge(row.program),
                })
                .collect();
            slot::publish_rail(&chain, SlotRail { rows });
            let items = (net.notifications.read(cx).unread_items().into_iter())
                .map(|item| SlotUnreadItem {
                    program: item.program,
                    item: item.item,
                    title: item.title,
                    unread: item.unread,
                    posted: u64::try_from(item.posted).unwrap_or(0),
                })
                .collect();
            slot::publish_unread(&chain, SlotUnread { items });
        }
    }
}

fn doorless_of(rows: &[crate::runtime::RailRow]) -> SlotDoorless {
    let programs = (rows.iter())
        .filter(|row| row.ships == crate::runtime::Ships::View)
        .filter(|row| row.door == crate::runtime::Door::LinksOnly)
        .map(|row| row.program.to_owned())
        .collect();
    SlotDoorless { programs }
}

fn sidebar_of(chain: &super::Chain) -> Option<&'static str> {
    (chain.node.as_ref())
        .and_then(|node| node.roles.bound(slot::ROLE).ok())
        .map(|program| crate::runtime::intern(program))
}

fn number(key: WindowKey) -> u32 {
    u32::try_from(key.0).unwrap_or(u32::MAX)
}

fn window_of(key: WindowKey, layout: &Layout) -> SlotWindow {
    let views: Vec<(usize, &crate::ui::layout::Pane)> = layout
        .panes
        .iter()
        .enumerate()
        .filter(|(_, pane)| pane.is_view())
        .collect();
    let front_pane = views
        .iter()
        .position(|(index, _)| *index == layout.focused)
        .unwrap_or(views.len());
    let panes = views
        .iter()
        .map(|(_, pane)| SlotPane {
            program: pane.program.to_owned(),
            item: pane.item.clone().unwrap_or_default(),
            title: pane.title.clone().unwrap_or_default(),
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
    fn the_slot_hears_which_views_on_the_rail_have_no_door_of_their_own() {
        let row = |program: &'static str, ships, door| crate::runtime::RailRow {
            program,
            label: program.into(),
            icon: String::new(),
            tint: view_wire::manifest::Tint::None,
            group: None,
            description: String::new(),
            note: None,
            ships,
            prep: crate::runtime::Prep::Settled,
            door,
        };
        use crate::runtime::{Door, Ships};
        let rows = [
            row("chat", Ships::View, Door::Rail),
            row("conversations", Ships::View, Door::LinksOnly),
            row("profile", Ships::View, Door::LinksOnly),
            row("identity", Ships::View, Door::Settings),
            row("blobs", Ships::Nothing, Door::Rail),
        ];
        assert_eq!(doorless_of(&rows).programs, ["conversations", "profile"]);
        assert!(doorless_of(&rows[..1]).programs.is_empty());
    }

    #[test]
    fn a_window_lists_its_views_with_their_items_and_titles_and_which_is_in_front() {
        let mut layout = Layout::default();
        let mut chat = crate::ui::layout::Pane::new("chat");
        chat.item = Some("general".into());
        chat.title = Some("#general".into());
        let pages = crate::ui::layout::Pane::new("pages");
        layout.panes = vec![chat, pages];
        layout.focused = 1;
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
    fn a_focused_pane_that_is_no_view_leaves_no_pane_in_front() {
        let mut layout = Layout::default();
        layout.panes = vec![
            crate::ui::layout::Pane::new("chat"),
            crate::ui::layout::Pane::new(crate::ui::layout::HELP),
        ];
        layout.focused = 1;
        let shown = window_of(WindowKey(1), &layout);
        assert_eq!(shown.panes.len(), 1);
        assert_eq!(shown.front_pane, 1);
    }
}
