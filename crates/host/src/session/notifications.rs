//! One network's rows of the notification centre as the bar and the panes draw them: the
//! unread count, the views asking for permission, and which rows stand (`EntriesRev`), all of one
//! read of the centre, so a change that leaves the count alone (clearing read rows) still moves it.
use super::{Prefs, Session, SessionEvent, Slice};
use crate::runtime::Network;
use crate::runtime::notify::{self, CenterHandle, EntriesRev, Entry, Permission};
use gpui_kit::{App, Context, Entity, EventEmitter};
use std::collections::BTreeSet;
use std::sync::Arc;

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

/// What one read of the centre says of a chain.
#[derive(Default, PartialEq)]
struct Read {
    entries_rev: EntriesRev,
    unread: usize,
    asking: BTreeSet<String>,
}

/// `network`'s chain's rows of the centre, read off it by `refresh`: after
/// each of the centre's methods here, on a view's `Intent::Notified`
/// (`Seats`), after a banner's click (`Windows`), and as the session
/// connects (`follow`).
pub struct Notifications {
    last_read: Read,
    center: CenterHandle,
    network: Arc<Network>,
}

/// The person cleared these rows, newest first; heard before the rows left are read again.
pub struct Cleared(pub Vec<Arc<Entry>>);

impl EventEmitter<Cleared> for Notifications {}

impl Notifications {
    pub fn new(center: CenterHandle, network: Arc<Network>) -> Self {
        let mut this = Self {
            last_read: Read::default(),
            center,
            network,
        };
        this.last_read = this.read();
        this
    }

    /// The chain whose rows these are: its network's, none before it binds.
    pub fn chain(&self) -> &str {
        self.network.chain().unwrap_or_default()
    }

    fn read(&self) -> Read {
        let chain = self.chain();
        let center = self.center.lock();
        let asking = (center.asking.iter())
            .filter(|(on, _)| on == chain)
            .map(|(_, program)| program.clone())
            .collect();
        Read {
            entries_rev: center.entries_rev(chain),
            unread: center.unread(chain),
            asking,
        }
    }

    /// Read again each time the centre moves, whoever moved it, and each
    /// time the session connects or leaves its network: the network binds
    /// its chain as it connects.
    pub fn follow(&self, session: &Entity<Session>, cx: &mut Context<Self>) {
        let mut heard = self.center.lock().heard();
        cx.spawn(async move |this, cx| {
            while heard.changed().await.is_ok() {
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.subscribe(session, |this, _, event: &SessionEvent, cx| {
            if let SessionEvent::Connected { .. } | SessionEvent::LeftNetwork = event {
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
        self.last_read.unread
    }

    pub fn entries_rev(&self) -> &EntriesRev {
        &self.last_read.entries_rev
    }

    /// The views waiting for a word on their notices.
    pub fn asking(&self, program: &str) -> bool {
        self.last_read.asking.contains(program)
    }

    pub fn unread_items(&self) -> Vec<notify::UnreadItem> {
        self.center.lock().unread_items(self.chain())
    }

    pub fn row_ids(&self) -> Vec<u64> {
        let center = self.center.lock();
        center.entries(self.chain()).map(|entry| entry.id).collect()
    }

    pub fn row_times(&self) -> Vec<i64> {
        let center = self.center.lock();
        center.entries(self.chain()).map(|entry| entry.at).collect()
    }

    pub fn row_at(&self, ix: usize) -> Option<(Arc<Entry>, Option<i64>)> {
        let center = self.center.lock();
        let mut rows = center.entries(self.chain()).skip(ix.saturating_sub(1));
        let above = match ix {
            0 => None,
            _ => Some(rows.next()?.at),
        };
        rows.next().map(|row| (row.clone(), above))
    }

    pub fn rows_where(&self, keep: impl Fn(&Entry) -> bool) -> Vec<Arc<Entry>> {
        let center = self.center.lock();
        center
            .entries(self.chain())
            .filter(|entry| keep(entry))
            .cloned()
            .collect()
    }

    /// How many notices `program` posted this week, as of the wall second
    /// `wall` (Settings' Notifications page).
    pub fn this_week(&self, program: &str, wall: i64) -> u32 {
        self.center.lock().this_week(self.chain(), program, wall)
    }

    /// A row picked in the bell: read, and handed back for the link or
    /// the seat it is about to open (`Windows::open_notice`).
    pub fn open(&mut self, id: u64, cx: &mut Context<Self>) -> Option<Entry> {
        let _timed = timed();
        let chain = self.chain().to_owned();
        let entry = self.center.lock().open(&chain, id);
        self.refresh(cx);
        entry
    }

    /// A notice its network's push carried to this device, as the OS showed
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

    /// Every row read; the chain's it read ([`notify::Center::mark_all_read`]).
    pub fn mark_all_read(&mut self, cx: &mut Context<Self>) -> Vec<Arc<Entry>> {
        let _timed = timed();
        let chain = self.chain().to_owned();
        let read = self.center.lock().mark_all_read(&chain);
        self.refresh(cx);
        read
    }

    /// The rows the person is done with gone; those, newest first.
    pub fn clear_read(&mut self, cx: &mut Context<Self>) -> Vec<Arc<Entry>> {
        let _timed = timed();
        let chain = self.chain().to_owned();
        let cleared = self.center.lock().clear_read(&chain);
        cx.emit(Cleared(cleared.clone()));
        self.refresh(cx);
        cleared
    }

    fn permission(&mut self, program: &str, permission: Permission, cx: &mut Context<Self>) {
        let _timed = timed();
        notify::set_permission(&mut self.center.lock(), self.chain(), program, permission);
        self.refresh(cx);
    }

    /// "Not now": the bar goes for this run; the view asks again next launch.
    pub fn not_now(&mut self, program: &str, cx: &mut Context<Self>) {
        let _timed = timed();
        notify::not_now(&mut self.center.lock(), self.chain(), program);
        self.refresh(cx);
    }

    /// The views asking, put back as they stood (the door's walk,
    /// `layers::Kept::restore`).
    #[cfg(feature = "door")]
    pub fn restore_asking(&mut self, asking: BTreeSet<(String, String)>, cx: &mut Context<Self>) {
        self.center.lock().asking = asking;
        self.refresh(cx);
    }

    /// Read off the centre again; notifies only when something moved.
    pub fn refresh(&mut self, cx: &mut Context<Self>) -> bool {
        let read = self.read();
        if read == self.last_read {
            return false;
        }
        self.last_read = read;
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
            other_network: Default::default(),
            unasked: None,
        };
        let post = view_wire::methods::Notification {
            title: "a".into(),
            body: "b".into(),
            tag: String::new(),
            link: String::new(),
            ..Default::default()
        };
        let _ = center.lock().post("", &settings, "chat", "Chat", post, 0);
    }

    #[gpui_kit::test]
    fn clear_read_moves_the_notifications_slice(cx: &mut TestAppContext) {
        let center = CenterHandle::default();
        post(&center);
        center.lock().mark_all_read("");
        let slice = cx.new(|_| Notifications::new(center.clone(), Network::new()));
        let (seen, _observing) = crate::session::tests::notifies(&slice, cx);
        assert!(!slice.update(cx, |slice, cx| slice.refresh(cx)));
        assert_eq!(seen.get(), 0, "a centre that moved nothing notified");

        center.lock().clear_read("");
        assert!(slice.update(cx, |slice, cx| slice.refresh(cx)));
        assert_eq!(seen.get(), 1, "the bell's list lost a row and said nothing");
        assert_eq!(slice.read_with(cx, |slice, _| slice.unread()), 0);
    }

    #[gpui_kit::test]
    fn what_the_person_clears_is_told_before_the_rows_left_are_read(cx: &mut TestAppContext) {
        let center = CenterHandle::default();
        for _ in 0..2 {
            post(&center);
        }
        center.lock().mark_all_read("");
        let slice = cx.new(|_| Notifications::new(center.clone(), Network::new()));
        let shown = slice.read_with(cx, |slice, _| slice.row_ids());
        post(&center);
        slice.update(cx, |slice, cx| slice.refresh(cx));
        let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let _subscribed = cx.update(|cx| {
            let heard = told.clone();
            cx.subscribe(&slice, move |_, Cleared(rows): &Cleared, _| {
                heard
                    .borrow_mut()
                    .push(rows.iter().map(|row| row.id).collect::<Vec<_>>());
            })
        });
        let (seen, _observing) = crate::session::tests::notifies(&slice, cx);
        slice.update(cx, |slice, cx| slice.clear_read(cx));
        assert_eq!(*told.borrow(), [shown], "not the read rows, newest first");
        assert_eq!(seen.get(), 1);
        assert_eq!(slice.read_with(cx, |slice, _| slice.row_ids().len()), 1);
    }

    #[gpui_kit::test]
    fn a_row_is_read_alone_with_when_the_row_above_it_came(cx: &mut TestAppContext) {
        let center = CenterHandle::default();
        for _ in 0..3 {
            post(&center);
        }
        let newest_first: Vec<u64> = center.lock().entries("").map(|entry| entry.id).collect();
        let slice = cx.new(|_| Notifications::new(center.clone(), Network::new()));
        slice.read_with(cx, |slice, _| {
            assert_eq!(slice.row_ids().len(), 3);
            let read = |ix| slice.row_at(ix).map(|(row, above)| (row.id, above));
            assert_eq!(read(0), Some((newest_first[0], None)));
            assert_eq!(read(2), Some((newest_first[2], Some(0))));
            assert_eq!(read(3), None, "a row past the log was read");
        });
        center.lock().mark_all_read("");
        center.lock().clear_read("");
        assert!(slice.update(cx, |slice, cx| slice.refresh(cx)));
        assert_eq!(slice.read_with(cx, |slice, _| slice.row_ids().len()), 0);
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
        app.session.update(cx, |_, cx| {
            cx.emit(SessionEvent::Connected {
                origin: String::new(),
            })
        });
        assert_eq!(
            unread(cx),
            1,
            "the bell kept the count from before the connect"
        );
    }
}
