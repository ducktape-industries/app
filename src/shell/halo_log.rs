//! Reading the halos' log for its window: the lines around the reader's place and no others, read out of
//! the log (`HaloLog`) as that place moves, every one or those a search asks for; the newest followed
//! until the reader scrolls up.
use ducktape_host::contract::{HaloLine, HaloLog, HaloLogLine};
use gpui_kit::{
    AnimationClock, App, AppContext as _, Context, EventEmitter, FollowMode, ListAlignment,
    ListOffset, ListState, Pixels, Subscription, Task, WeakEntity, Window, px,
};
use std::collections::VecDeque;
use std::future::poll_fn;
use std::io;
use std::ops::Range;
use std::sync::Arc;
use std::task::Poll;

mod asked;
pub(in crate::shell) mod drawn;

pub(in crate::shell) use asked::{Asked, Least, fields, said, written};

const AT_THE_END_WITHIN: f32 = 1.;

pub(in crate::shell) struct Reader {
    log: Arc<dyn HaloLog>,
    asked: Asked,
    rows: VecDeque<HaloLogLine>,
    read: Range<u64>,
    ends: u64,
    at_the_first: bool,
    list: ListState,
    line: Pixels,
    screen: usize,
    visible: bool,
    follows: bool,
    amid: bool,
    stands: bool,
    newer: Newer,
    arrived: u64,
    arrives: AnimationClock,
    opened: Option<u64>,
    unread: Option<String>,
    back: Option<Task<()>>,
    on: Option<Task<()>>,
    counting: Option<Task<()>>,
    _grows: Task<()>,
    _visible: Subscription,
}

#[derive(Clone, Copy, Default)]
struct Newer {
    lines: usize,
    counted_to: u64,
}

struct Found {
    lines: Vec<HaloLogLine>,
    reached: u64,
    no_more: bool,
}

/// What came since the lines a following reader holds, or the last screen of it: the lines from `from`,
/// past what it holds when it missed more than that.
struct Newest {
    lines: Vec<HaloLogLine>,
    from: u64,
    to: u64,
    no_more: bool,
}

/// The reader left its search for every line, by an act that wasn't the search's own.
pub(in crate::shell) struct SearchLeft;

impl EventEmitter<SearchLeft> for Reader {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) enum Showing {
    Lines,
    Nothing,
    NothingFound,
    Reading,
}

impl Reader {
    /// `line` is how high its lowest line is drawn, so how many lines a screen can hold.
    pub(in crate::shell) fn new(
        log: Arc<dyn HaloLog>,
        line: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut grows = log.grows();
        let ends = *grows.borrow_and_update();
        let hearing = cx.spawn(async move |this, cx| {
            while grows.changed().await.is_ok() {
                let ends = *grows.borrow_and_update();
                if this.update(cx, |this, cx| this.grew(ends, cx)).is_err() {
                    return;
                }
            }
        });
        let on_visible = cx.observe_window_visibility(window, |this, visibility, _, cx| {
            this.visible = visibility.is_visible();
            this.settle(cx);
        });
        let list = ListState::new(0, ListAlignment::Top, px(0.));
        list.set_measures_ahead(true);
        list.set_scroll_handler(scrolls(cx.weak_entity()));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            log,
            asked: Asked::default(),
            rows: VecDeque::new(),
            read: ends..ends,
            ends,
            at_the_first: false,
            list,
            line,
            screen: 0,
            visible: window.is_visible(),
            follows: true,
            amid: false,
            stands: true,
            newer: Newer::default(),
            arrived: ends,
            arrives: AnimationClock::default(),
            opened: None,
            unread: None,
            back: None,
            on: None,
            counting: None,
            _grows: hearing,
            _visible: on_visible,
        }
    }

    pub(in crate::shell) fn list(&self) -> &ListState {
        &self.list
    }

    pub(in crate::shell) fn asked(&self) -> &Asked {
        &self.asked
    }

    pub(in crate::shell) fn row(&self, at: usize) -> Option<&HaloLogLine> {
        self.rows.get(at)
    }

    /// The clock the line at `at` appears on: that of the lines that came last, while the newest is followed.
    pub(in crate::shell) fn arrives(&self, at: usize) -> Option<&AnimationClock> {
        let row = self.rows.get(at)?;
        (self.follows && row.place >= self.arrived).then_some(&self.arrives)
    }

    pub(in crate::shell) fn begins_with(&self, at: usize) -> bool {
        at == 0 && self.at_the_first
    }

    pub(in crate::shell) fn opened(&self) -> Option<u64> {
        self.opened
    }

    pub(in crate::shell) fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    /// How many lines came since the reader left the newest; `None` while it is followed.
    pub(in crate::shell) fn newer(&self) -> Option<usize> {
        (self.stands && !self.follows).then_some(self.newer.lines)
    }

    /// Whether earlier lines are being read right above what the reader sees.
    pub(in crate::shell) fn reads_above(&self) -> bool {
        self.back.is_some() && self.top() == 0 && !self.rows.is_empty()
    }

    pub(in crate::shell) fn showing(&self) -> Showing {
        let is_read = self.at_the_first && self.caught_up();
        match (self.rows.is_empty(), is_read) {
            (false, _) => Showing::Lines,
            (true, false) => Showing::Reading,
            (true, true) if self.asked == Asked::default() => Showing::Nothing,
            (true, true) => Showing::NothingFound,
        }
    }

    /// The lines on the screen now.
    pub(in crate::shell) fn seen(&self) -> impl Iterator<Item = &HaloLine> {
        let seen = |at: &usize| {
            let above = self.list.item_is_above_viewport(*at);
            let below = self.list.item_is_below_viewport(*at);
            (above, below) == (Some(false), Some(false))
        };
        (0..self.rows.len())
            .filter(seen)
            .filter_map(|at| self.rows.get(at).map(|row| &row.line))
    }

    pub(in crate::shell) fn drawn(&mut self, height: Pixels, cx: &mut Context<Self>) {
        let screen = (height / self.line).ceil().max(1.) as usize;
        if screen != self.screen {
            self.screen = screen;
            self.settle(cx);
        }
        let on_its_way = self.back.is_some() || self.on.is_some();
        match (self.stands || on_its_way, self.stands_at_the_newest()) {
            (true, _) => {}
            (false, true) => self.follow(cx),
            (false, false) => {
                self.stands = true;
                cx.notify();
            }
        }
    }

    pub(in crate::shell) fn ask(&mut self, asked: Asked, cx: &mut Context<Self>) {
        if asked != self.asked {
            self.asked = asked;
            self.opened = None;
            self.go_to(self.ends, cx);
        }
    }

    pub(in crate::shell) fn every_line(&mut self, cx: &mut Context<Self>) {
        self.ask(Asked::default(), cx);
        cx.emit(SearchLeft);
    }

    pub(in crate::shell) fn open(&mut self, place: u64, cx: &mut Context<Self>) {
        let was = self.opened;
        self.opened = (was != Some(place)).then_some(place);
        for changed in [was, Some(place)].into_iter().flatten() {
            self.drawn_anew(changed);
        }
        cx.notify();
    }

    /// Every line again, at the opened one, with those written around it.
    pub(in crate::shell) fn around(&mut self, place: u64, cx: &mut Context<Self>) {
        self.asked = Asked::default();
        self.go_to(place, cx);
        self.amid = true;
        cx.emit(SearchLeft);
    }

    pub(in crate::shell) fn newest(&mut self, cx: &mut Context<Self>) {
        match self.caught_up() {
            true => self.follow(cx),
            false => self.go_to(self.ends, cx),
        }
    }

    pub(in crate::shell) fn pressed(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let page = self.list.viewport_bounds().size.height - self.line;
        match key {
            "up" => self.list.scroll_by(-self.line),
            "down" => self.list.scroll_by(self.line),
            "pageup" => self.list.scroll_by(-page),
            "pagedown" => self.list.scroll_by(page),
            "home" => {
                self.go_to(0, cx);
                return true;
            }
            "end" => {
                self.newest(cx);
                return true;
            }
            _ => return false,
        }
        self.scrolled(self.list.is_following_tail(), cx);
        cx.notify();
        true
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        self.back_to_the_newest();
        self.settle(cx);
        cx.notify();
    }

    fn back_to_the_newest(&mut self) {
        self.follows = true;
        self.stands = true;
        self.arrived = self.read.end;
        self.counting = None;
        self.list.set_follow_mode(FollowMode::Tail);
    }

    fn go_to(&mut self, place: u64, cx: &mut Context<Self>) {
        self.back = None;
        self.on = None;
        self.unread = None;
        self.rows.clear();
        self.list.reset(0);
        self.read = place..place;
        self.at_the_first = false;
        self.arrived = self.ends;
        self.follows = place >= self.ends;
        self.stands = self.follows;
        self.amid = false;
        self.list.set_follow_mode(match self.follows {
            true => FollowMode::Tail,
            false => FollowMode::Normal,
        });
        self.count_from(self.ends);
        self.settle(cx);
        cx.notify();
    }

    fn count_from(&mut self, place: u64) {
        self.counting = None;
        self.newer = Newer {
            lines: 0,
            counted_to: place,
        };
    }

    fn grew(&mut self, ends: u64, cx: &mut Context<Self>) {
        self.ends = ends;
        self.settle(cx);
    }

    /// The list says whether a scroll left the newest: where its lines stand can't, while one that
    /// was told is still being read or drawn.
    fn scrolled(&mut self, list_follows: bool, cx: &mut Context<Self>) {
        self.amid = false;
        self.stands = true;
        if self.follows && !list_follows {
            self.follows = false;
            self.on = None;
            self.list.set_follow_mode(FollowMode::Normal);
            self.count_from(self.read.end);
            cx.notify();
        }
        match self.stands_at_the_newest() {
            true => self.follow(cx),
            false => self.settle(cx),
        }
    }

    fn stands_at_the_newest(&self) -> bool {
        !self.follows && self.caught_up() && self.at_the_lists_end()
    }

    fn at_the_lists_end(&self) -> bool {
        let at = -self.list.scroll_px_offset_for_scrollbar().y;
        let end = self.list.max_offset_for_scrollbar().y;
        !self.rows.is_empty() && at >= end - px(AT_THE_END_WITHIN)
    }

    fn caught_up(&self) -> bool {
        self.read.end >= self.ends
    }

    fn top(&self) -> usize {
        match self.follows {
            true => self.rows.len().saturating_sub(self.screen),
            false => self.list.logical_scroll_top().item_ix.min(self.rows.len()),
        }
    }

    /// Lets the lines two screens past the reader's place go, and reads on where a screen of them
    /// isn't there yet.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if !self.visible || self.screen == 0 || self.unread.is_some() {
            return;
        }
        let top = self.top();
        let above = top;
        let below = self.rows.len().saturating_sub(top + self.screen);
        self.let_go(above, below);
        let placed = self.follows || !self.rows.is_empty() || self.caught_up();
        if above < self.screen && !self.at_the_first && self.back.is_none() && placed {
            self.read_back(cx);
        }
        if !self.caught_up() && self.on.is_none() {
            match self.follows {
                true => self.read_newest(cx),
                false if below < self.screen => self.read_on(cx),
                false => {}
            }
        }
        let counted = self.newer.counted_to >= self.ends;
        if !self.follows && !counted && self.counting.is_none() {
            self.count(cx);
        }
    }

    fn let_go(&mut self, above: usize, below: usize) {
        let kept = 2 * self.screen;
        let last = below.saturating_sub(kept);
        if last > 0 && self.on.is_none() {
            let left = self.rows.len() - last;
            self.read.end = self.rows[left].place;
            self.rows.truncate(left);
            self.list.splice(left..left + last, 0);
        }
        let first = above.saturating_sub(kept);
        if first > 0 && self.back.is_none() {
            self.rows.drain(..first);
            self.read.start = self.rows[0].place;
            self.at_the_first = false;
            self.list.splice(0..first, 0);
        }
    }

    fn read_back(&mut self, cx: &mut Context<Self>) {
        let (log, asked) = (self.log.clone(), self.asked.clone());
        let (place, wants) = (self.read.start, self.screen);
        let read = cx.background_spawn(found_before(log, asked, place, 0, wants));
        self.back = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| this.landed_above(read, cx));
        }));
    }

    fn read_on(&mut self, cx: &mut Context<Self>) {
        let (log, asked) = (self.log.clone(), self.asked.clone());
        let (place, wants) = (self.read.end, self.screen);
        let read = cx.background_spawn(found_after(log, asked, place, wants));
        self.on = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| this.landed_below(read, cx));
        }));
    }

    fn read_newest(&mut self, cx: &mut Context<Self>) {
        let (log, asked) = (self.log.clone(), self.asked.clone());
        let (missed, wants) = (self.read.end..self.ends, self.screen);
        let read = cx.background_spawn(newest_of(log, asked, missed, wants));
        self.on = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| this.landed_newest(read, cx));
        }));
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        let (log, asked) = (self.log.clone(), self.asked.clone());
        let place = self.newer.counted_to;
        let counted = cx.background_spawn(counted_after(log, asked, place));
        self.counting = Some(cx.spawn(async move |this, cx| {
            let counted = counted.await;
            let _ = this.update(cx, |this, cx| {
                this.counting = None;
                match counted {
                    Ok((lines, reached)) => {
                        this.newer.lines += lines;
                        this.newer.counted_to = reached;
                        this.settle(cx);
                    }
                    Err(error) => this.unread = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn landed_above(&mut self, read: io::Result<Found>, cx: &mut Context<Self>) {
        self.back = None;
        match read {
            Ok(found) => {
                let came = found.lines.len();
                self.read.start = found.reached;
                self.at_the_first = found.no_more;
                for line in found.lines.into_iter().rev() {
                    self.rows.push_front(line);
                }
                self.keep_place_under(came);
                if std::mem::take(&mut self.amid) {
                    let half = self.list.viewport_bounds().size.height / 2.;
                    self.list.scroll_by(-half);
                }
                self.settle(cx);
            }
            Err(error) => self.unread = Some(error.to_string()),
        }
        cx.notify();
    }

    fn keep_place_under(&mut self, came: usize) {
        let held = self.list.logical_scroll_top();
        self.list.splice(0..0, came);
        if !self.follows {
            self.list.scroll_to(ListOffset {
                item_ix: held.item_ix + came,
                ..held
            });
        }
        if came < self.rows.len() {
            self.list.remeasure_items(came..came + 1);
        }
        if came > 0 {
            self.list.remeasure_items(0..1);
            self.guess_heights();
        }
    }

    /// A row not measured yet stands as high as the lowest one: at no height a scroll would pass over
    /// it, unseen.
    fn guess_heights(&self) {
        let _ = self.list.clone().with_uniform_item_height(self.line);
    }

    fn landed_below(&mut self, read: io::Result<Found>, cx: &mut Context<Self>) {
        self.on = None;
        match read {
            Ok(found) => {
                if found.reached >= self.ends && self.at_the_lists_end() {
                    self.back_to_the_newest();
                }
                self.append(found.lines, found.reached);
                self.settle(cx);
            }
            Err(error) => self.unread = Some(error.to_string()),
        }
        cx.notify();
    }

    fn landed_newest(&mut self, read: io::Result<Newest>, cx: &mut Context<Self>) {
        self.on = None;
        match read {
            Ok(newest) => {
                if newest.from > self.read.end {
                    self.back = None;
                    self.rows.clear();
                    self.list.reset(0);
                    self.read.start = newest.from;
                    self.at_the_first = newest.no_more;
                    self.arrived = newest.to;
                } else {
                    self.arrived = self.arrived.max(self.read.end);
                }
                self.arrives = AnimationClock::default();
                self.append(newest.lines, newest.to);
                self.settle(cx);
            }
            Err(error) => self.unread = Some(error.to_string()),
        }
        cx.notify();
    }

    fn append(&mut self, lines: Vec<HaloLogLine>, reached: u64) {
        let (had, came) = (self.rows.len(), lines.len());
        self.read.end = reached;
        self.rows.extend(lines);
        self.list.splice(had..had, came);
        if came > 0 && !self.follows {
            if had == 0 {
                self.list.scroll_to(ListOffset::default());
            }
            self.guess_heights();
        }
    }

    fn drawn_anew(&self, place: u64) {
        if let Ok(at) = self.rows.binary_search_by_key(&place, |row| row.place) {
            self.list.remeasure_items(at..at + 1);
        }
    }
}

fn scrolls(
    reader: WeakEntity<Reader>,
) -> impl FnMut(&gpui_kit::ListScrollEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        let (reader, list_follows) = (reader.clone(), event.is_following_tail);
        window.defer(cx, move |_, cx| {
            let _ = reader.update(cx, |reader, cx| reader.scrolled(list_follows, cx));
        });
    }
}

/// Gives its thread up once, where a reader that stopped waiting drops the rest.
async fn between_reads() {
    let mut gave_way = false;
    poll_fn(|cx| {
        if std::mem::replace(&mut gave_way, true) {
            return Poll::Ready(());
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await
}

/// The lines `asked` takes before `place`, one read at a time until there are `wants` of them, none
/// from `floor` on is left or there are no more: what a read holds that isn't taken is let go before the next, and a reader that stops
/// waiting stops it between two reads.
async fn found_before(
    log: Arc<dyn HaloLog>,
    asked: Asked,
    mut place: u64,
    floor: u64,
    wants: usize,
) -> io::Result<Found> {
    let mut reads = Vec::new();
    let mut found = 0;
    loop {
        let read = log.before(place)?;
        let no_more = read.reached == place;
        place = read.reached;
        let mut lines = read.lines;
        lines.retain(|it| it.place >= floor && asked.takes(&it.line));
        found += lines.len();
        reads.push(lines);
        if no_more || place <= floor || found >= wants {
            return Ok(Found {
                lines: reads.into_iter().rev().flatten().collect(),
                reached: place,
                no_more,
            });
        }
        between_reads().await;
    }
}

async fn found_after(
    log: Arc<dyn HaloLog>,
    asked: Asked,
    mut place: u64,
    wants: usize,
) -> io::Result<Found> {
    let mut lines = Vec::new();
    loop {
        let read = log.after(place)?;
        let no_more = read.reached == place;
        place = read.reached;
        lines.extend(read.lines.into_iter().filter(|it| asked.takes(&it.line)));
        if no_more || lines.len() >= wants {
            return Ok(Found {
                lines,
                reached: place,
                no_more,
            });
        }
        between_reads().await;
    }
}

/// The newest of what a following reader `missed`: all of it when one read goes to its end, and else
/// only the last `wants` lines `asked` takes, since what lies between would be drawn just to pass by.
async fn newest_of(
    log: Arc<dyn HaloLog>,
    asked: Asked,
    missed: Range<u64>,
    wants: usize,
) -> io::Result<Newest> {
    let on = log.after(missed.start)?;
    if on.reached >= missed.end {
        let mut lines = on.lines;
        lines.retain(|it| asked.takes(&it.line));
        return Ok(Newest {
            lines,
            from: missed.start,
            to: on.reached,
            no_more: false,
        });
    }
    let back = found_before(log, asked, missed.end, missed.start, wants).await?;
    Ok(Newest {
        lines: back.lines,
        from: back.reached,
        to: missed.end,
        no_more: back.no_more,
    })
}

/// How many lines `asked` takes from `place` on, and where the log ended.
async fn counted_after(
    log: Arc<dyn HaloLog>,
    asked: Asked,
    mut place: u64,
) -> io::Result<(usize, u64)> {
    let mut taken = 0;
    loop {
        let read = log.after(place)?;
        if read.reached == place {
            return Ok((taken, place));
        }
        place = read.reached;
        taken += (read.lines.iter())
            .filter(|it| asked.takes(&it.line))
            .count();
        between_reads().await;
    }
}

#[cfg(test)]
pub(in crate::shell) mod tests;
