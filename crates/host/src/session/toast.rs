//! The notices up, one of each kind; it hears the session's and the account's itself. What was done
//! passes by itself after `SHOWN_FOR`. What failed goes by itself too, once there was time to read it
//! (`time_to_read`), and before that where the reader dismisses it, another failure comes, or it is no
//! longer so: a node not reached, once one is reached for again; a thing still failing, once whoever
//! said so says it is mended. Its time begins anew where the same is said again. Nobody reads one with the
//! app in the background or no window in sight, so its time waits for the app to come back and is then
//! whole again.
use super::{Account, AccountEvent, Session, SessionEvent};
use crate::locale::{Phrase, Tongue};
use crate::runtime::Backgrounded;
use gpui_kit::{App, Context, Entity, Subscription, Task, WeakEntity};
use std::time::Duration;
use view_wire::methods::Haptic;

/// How long a notice of something done stays up.
pub const SHOWN_FOR: Duration = Duration::from_millis(3600);

const IS_SEEN: Duration = Duration::from_secs(1);
const A_LETTER_IS_READ: Duration = Duration::from_millis(60);
const LATIN_ENDS: char = '\u{250}';
const SHORTEST: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(15);

/// How long `said` stands to be read. A letter outside the Latin alphabet, a Korean syllable say, is
/// read as two of its letters are.
fn time_to_read(said: &str) -> Duration {
    let letters = said.chars().map(|letter| match letter < LATIN_ENDS {
        true => 1,
        false => 2,
    });
    let letters = letters.fold(0, u32::saturating_add);
    let read = IS_SEEN.saturating_add(A_LETTER_IS_READ.saturating_mul(letters));
    read.clamp(SHORTEST, LONGEST)
}

/// What takes a failure's notice down when neither its time, the reader nor another failure does first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GoesBy {
    #[default]
    Nothing,
    TheNextReach,
    Mending(&'static str),
}

pub struct Toast {
    standing: Phrase,
    goes_by: GoesBy,
    read: Option<Task<()>>,
    in_sight: bool,
    passing: Phrase,
    passed: Option<Task<()>>,
    followed: Vec<(WeakEntity<Session>, [Subscription; 2])>,
    _front: Subscription,
}

impl Toast {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            standing: Phrase::default(),
            goes_by: GoesBy::default(),
            read: None,
            in_sight: true,
            passing: Phrase::default(),
            passed: None,
            followed: Vec::new(),
            _front: cx.observe_global::<Backgrounded>(Self::sight_moved),
        }
    }

    pub fn follow(
        &mut self,
        session: &Entity<Session>,
        account: &Entity<Account>,
        cx: &mut Context<Self>,
    ) {
        self.followed
            .retain(|(session, _)| session.upgrade().is_some());
        let heard = [
            cx.subscribe(session, |this, _, event: &SessionEvent, cx| match event {
                SessionEvent::Reaching => this.reaching(cx),
                SessionEvent::Failed(said) => this.failed(said.clone(), cx),
                SessionEvent::LeftNetwork
                | SessionEvent::Connected { .. }
                | SessionEvent::NotReached { .. } => {}
            }),
            cx.subscribe(account, |this, _, event: &AccountEvent, cx| match event {
                AccountEvent::Done(said) => this.done(said.clone(), cx),
                AccountEvent::Failed(said) => this.failed(said.clone(), cx),
                AccountEvent::Welcome
                | AccountEvent::Approved
                | AccountEvent::Deleted
                | AccountEvent::Pictured { .. }
                | AccountEvent::OnlyKeyMayGo(_)
                | AccountEvent::WordsWritten => {}
            }),
        ];
        self.followed.push((session.downgrade(), heard));
    }

    /// The failure up until it was read; empty when none.
    pub fn standing(&self) -> &Phrase {
        &self.standing
    }

    /// What was done, or news that stands elsewhere, up for its time; empty when none.
    pub fn passing(&self) -> &Phrase {
        &self.passing
    }

    /// `said`, of something done: up for `SHOWN_FOR`.
    pub fn done(&mut self, said: Phrase, cx: &mut Context<Self>) {
        let _timed = timed();
        self.pass(said, cx);
        self.passed = Some(after(
            SHOWN_FOR,
            |this, cx| this.pass(Phrase::default(), cx),
            cx,
        ));
    }

    /// `said`, of something that failed: up until it was read.
    pub fn failed(&mut self, said: Phrase, cx: &mut Context<Self>) {
        crate::haptics::play(Haptic::Failed);
        self.stand(said, GoesBy::Nothing, cx);
    }

    /// `said`, of a node that was not reached: up until it was read or a node is reached for.
    pub fn unreached(&mut self, said: Phrase, cx: &mut Context<Self>) {
        self.stand(said, GoesBy::TheNextReach, cx);
    }

    /// `said`, of `what`, failing still: up until it was read or `what` is `mended`.
    pub fn failing(&mut self, what: &'static str, said: Phrase, cx: &mut Context<Self>) {
        self.stand(said, GoesBy::Mending(what), cx);
    }

    /// `what` no longer fails: its notice down, if it is the one up.
    pub fn mended(&mut self, what: &'static str, cx: &mut Context<Self>) {
        if self.goes_by == GoesBy::Mending(what) {
            self.dismiss(cx);
        }
    }

    /// Whether a window is in sight to read a notice in. A phone's always is; a desktop's shell says,
    /// since its app runs on with none open or every one covered.
    pub fn in_sight(&mut self, in_sight: bool, cx: &mut Context<Self>) {
        if self.in_sight != in_sight {
            self.in_sight = in_sight;
            self.sight_moved(cx);
        }
    }

    /// The failure down.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.stand(Phrase::default(), GoesBy::Nothing, cx);
    }

    fn reaching(&mut self, cx: &mut Context<Self>) {
        if self.goes_by == GoesBy::TheNextReach {
            self.dismiss(cx);
        }
    }

    fn stand(&mut self, said: Phrase, goes_by: GoesBy, cx: &mut Context<Self>) {
        let _timed = timed();
        self.goes_by = goes_by;
        if self.standing != said {
            self.standing = said;
            cx.notify();
        }
        self.gives_time(cx);
    }

    fn gives_time(&mut self, cx: &mut Context<Self>) {
        let counts = !self.standing.is_empty() && self.may_be_read(cx);
        self.read = counts.then(|| {
            let time = time_to_read(self.standing.of(Tongue::of(cx)));
            after(time, Self::dismiss, cx)
        });
    }

    fn may_be_read(&self, cx: &App) -> bool {
        let is_away = cx.try_global::<Backgrounded>().is_some_and(|away| away.0);
        self.in_sight && !is_away
    }

    fn sight_moved(&mut self, cx: &mut Context<Self>) {
        if self.read.is_none() || !self.may_be_read(cx) {
            self.gives_time(cx);
        }
    }

    fn pass(&mut self, said: Phrase, cx: &mut Context<Self>) {
        if self.passing != said {
            self.passing = said;
            cx.notify();
        }
    }
}

fn after(
    time: Duration,
    goes: impl FnOnce(&mut Toast, &mut Context<Toast>) + 'static,
    cx: &mut Context<Toast>,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(time).await;
        let _ = this.update(cx, goes);
    })
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.desk")
}

#[cfg(test)]
mod tests;
