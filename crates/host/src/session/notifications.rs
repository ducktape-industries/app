//! The notification centre as the bar and the panes draw it: the unread
//! count, the row count, the views asking for permission, and the log's revision, so a change that leaves the count alone
//! (clearing read rows) still moves it.
//! Read off the centre by `refresh`: after each of the centre's methods
//! here, on a view's `Intent::Notified` (`Seats`), after a banner's click
//! (`Windows`), and as the session connects (`follow`).
use super::{Prefs, Session, SessionEvent, Slice};
use crate::runtime::notify::{self, CenterHandle, Entry, Permission};
use gpui_kit::{App, Context, Entity};
use std::collections::BTreeSet;

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.notify")
}

/// The person answered `program`'s ask: the word is saved and its bar goes.
/// Two entities move: the centre (`Notifications`) and the saved settings
/// (`Prefs`, read off disk again), so the answer is one call here.
pub fn permission(
    notifications: &Entity<Notifications>,
    prefs: &Entity<Slice<Prefs>>,
    program: &str,
    permission: Permission,
    cx: &mut App,
) {
    notifications.update(cx, |notifications, cx| {
        notifications.permission(program, permission, cx)
    });
    prefs.update(cx, |prefs, cx| prefs.reload_notify(cx));
}

pub struct Notifications {
    unread: usize,
    rows: usize,
    asking: BTreeSet<String>,
    entries_rev: u64,
    center: CenterHandle,
}

impl Notifications {
    pub fn new(center: CenterHandle) -> Self {
        let (unread, rows, asking, entries_rev) = Self::read(&center);
        Self {
            unread,
            rows,
            asking,
            entries_rev,
            center,
        }
    }

    fn read(center: &CenterHandle) -> (usize, usize, BTreeSet<String>, u64) {
        let center = center.lock();
        (
            center.unread(),
            center.row_count(),
            center.asking.clone(),
            center.rev(),
        )
    }

    /// Read again each time the session connects or leaves its network:
    /// the centre has just taken up that chain's log, or let the one left
    /// go (`runtime::take_up`), and no view has posted to say so.
    pub fn follow(&self, session: &Entity<Session>, cx: &mut Context<Self>) {
        cx.subscribe(session, |this, _, event: &SessionEvent, cx| {
            if let SessionEvent::Connected | SessionEvent::LeftNetwork = event {
                this.refresh(cx);
            }
        })
        .detach();
    }

    /// The centre itself, for whoever tells it which window is in front.
    pub fn center(&self) -> &CenterHandle {
        &self.center
    }

    pub fn unread(&self) -> usize {
        self.unread
    }

    pub fn entries_rev(&self) -> u64 {
        self.entries_rev
    }

    /// The views waiting for a word on their notices.
    pub fn asking(&self, program: &str) -> bool {
        self.asking.contains(program)
    }

    pub fn row_count(&self) -> usize {
        self.rows
    }

    pub fn row_ids(&self) -> Vec<u64> {
        self.center.lock().entries().map(|entry| entry.id).collect()
    }

    pub fn row_at(&self, ix: usize) -> Option<(Entry, Option<i64>)> {
        let center = self.center.lock();
        let mut rows = center.entries().skip(ix.saturating_sub(1));
        let above = match ix {
            0 => None,
            _ => Some(rows.next()?.at),
        };
        rows.next().map(|row| (row.clone(), above))
    }

    pub fn rows_where(&self, keep: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let center = self.center.lock();
        center
            .entries()
            .filter(|entry| keep(entry))
            .cloned()
            .collect()
    }

    /// How many notices `program` posted this week, as of the wall second
    /// `wall` (Settings' Notifications page).
    pub fn this_week(&self, program: &str, wall: i64) -> u32 {
        self.center.lock().this_week(program, wall)
    }

    /// A row picked in the bell: read, and handed back for the link or
    /// the seat it is about to open (`Windows::open_notice`).
    pub fn open(&mut self, id: u64, cx: &mut Context<Self>) -> Option<Entry> {
        let _timed = timed();
        let (entry, chain) = {
            let mut center = self.center.lock();
            (center.open(id), center.network().to_owned())
        };
        if let Some(entry) = &entry {
            notify::row_opened(&chain, entry);
        }
        self.refresh(cx);
        entry
    }

    /// A notice the push server carried to this device, as the OS showed
    /// it at `at`, opened there or not ([`notify::Center::carried`]),
    /// judged by the person's word as last read.
    pub fn carried(
        &mut self,
        notice: &notify::Notice,
        at: i64,
        opened: bool,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        let settings = notify::Settings::kept();
        self.center.lock().carried(&settings, notice, at, opened);
        self.refresh(cx);
    }

    pub fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.center.lock().mark_all_read();
        self.refresh(cx);
    }

    pub fn clear_read(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.center.lock().clear_read();
        self.refresh(cx);
    }

    fn permission(&mut self, program: &str, permission: Permission, cx: &mut Context<Self>) {
        let _timed = timed();
        notify::set_permission(&mut self.center.lock(), program, permission);
        self.refresh(cx);
    }

    /// "Not now": the bar goes for this run; the view asks again next launch.
    pub fn not_now(&mut self, program: &str, cx: &mut Context<Self>) {
        let _timed = timed();
        notify::not_now(&mut self.center.lock(), program);
        self.refresh(cx);
    }

    /// The views asking, put back as they stood (the door's walk,
    /// `layers::Kept::restore`).
    #[cfg(any(test, feature = "ax-door"))]
    pub fn restore_asking(&mut self, asking: BTreeSet<String>, cx: &mut Context<Self>) {
        self.center.lock().asking = asking;
        self.refresh(cx);
    }

    /// Read off the centre again; notifies only when something moved.
    pub fn refresh(&mut self, cx: &mut Context<Self>) -> bool {
        let (unread, rows, asking, entries_rev) = Self::read(&self.center);
        let was = (self.unread, self.rows, &self.asking, self.entries_rev);
        if (unread, rows, &asking, entries_rev) == was {
            return false;
        }
        (self.unread, self.rows, self.asking, self.entries_rev) =
            (unread, rows, asking, entries_rev);
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::notify::Settings;
    use gpui_kit::{AppContext as _, TestAppContext};

    fn post(center: &CenterHandle) {
        let settings = Settings {
            banners: true,
            in_front: false,
            views: Default::default(),
            unasked: None,
        };
        let post = view_wire::methods::Notification {
            title: "a".into(),
            body: "b".into(),
            tag: String::new(),
            link: String::new(),
            ..Default::default()
        };
        let _ = center.lock().post(&settings, "chat", "Chat", post, 0);
    }

    #[gpui_kit::test]
    fn clear_read_moves_the_notifications_slice(cx: &mut TestAppContext) {
        let center = CenterHandle::default();
        post(&center);
        center.lock().mark_all_read();
        let slice = cx.new(|_| Notifications::new(center.clone()));
        let (seen, _observing) = crate::session::tests::notifies(&slice, cx);
        assert!(!slice.update(cx, |slice, cx| slice.refresh(cx)));
        assert_eq!(seen.get(), 0, "a centre that moved nothing notified");

        center.lock().clear_read();
        assert!(slice.update(cx, |slice, cx| slice.refresh(cx)));
        assert_eq!(seen.get(), 1, "the bell's list lost a row and said nothing");
        assert_eq!(slice.read_with(cx, |slice, _| slice.unread), 0);
    }

    #[gpui_kit::test]
    fn a_row_is_read_alone_with_when_the_row_above_it_came(cx: &mut TestAppContext) {
        let center = CenterHandle::default();
        for _ in 0..3 {
            post(&center);
        }
        let newest_first: Vec<u64> = center.lock().entries().map(|entry| entry.id).collect();
        let slice = cx.new(|_| Notifications::new(center.clone()));
        slice.read_with(cx, |slice, _| {
            assert_eq!(slice.row_count(), 3);
            let read = |ix| slice.row_at(ix).map(|(row, above)| (row.id, above));
            assert_eq!(read(0), Some((newest_first[0], None)));
            assert_eq!(read(2), Some((newest_first[2], Some(0))));
            assert_eq!(read(3), None, "a row past the log was read");
        });
        center.lock().mark_all_read();
        center.lock().clear_read();
        assert!(slice.update(cx, |slice, cx| slice.refresh(cx)));
        assert_eq!(slice.read_with(cx, |slice, _| slice.row_count()), 0);
    }

    #[gpui_kit::test]
    fn a_connect_reads_the_log_it_took_up(cx: &mut TestAppContext) {
        let center = CenterHandle::default();
        let app = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::session::Shared::for_test(Default::default(), center.clone(), cx)
        });
        post(&center);
        let unread = |cx: &mut TestAppContext| {
            app.notifications
                .read_with(cx, |notifications, _| notifications.unread())
        };
        assert_eq!(unread(cx), 0);
        app.session
            .update(cx, |_, cx| cx.emit(SessionEvent::Connected));
        assert_eq!(
            unread(cx),
            1,
            "the bell kept the count from before the connect"
        );
    }
}
