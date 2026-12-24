//! The notices up, one of each kind; it hears the session's and the account's itself. What was done
//! passes by itself after `SHOWN_FOR`. What failed stands until the reader dismisses it, another
//! failure comes, or it is no longer so: a node not reached, once one is reached for again; a thing
//! still failing, once whoever said so says it is mended.
use super::{Account, AccountEvent, Session, SessionEvent};
use crate::locale::Phrase;
use gpui_kit::{Context, Entity, Subscription, Task, WeakEntity};
use std::time::Duration;
use view_wire::methods::Haptic;

/// How long a notice of something done stays up.
pub const SHOWN_FOR: Duration = Duration::from_millis(3600);

/// What takes a failure's notice down when neither the reader nor another failure does first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GoesBy {
    #[default]
    Nothing,
    TheNextReach,
    Mending(&'static str),
}

#[derive(Default)]
pub struct Toast {
    standing: Phrase,
    goes_by: GoesBy,
    passing: Phrase,
    passed: Option<Task<()>>,
    followed: Vec<(WeakEntity<Session>, [Subscription; 2])>,
}

impl Toast {
    pub fn new() -> Self {
        Self::default()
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

    /// The failure up until it is dismissed; empty when none.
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
        self.passed = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN_FOR).await;
            let _ = this.update(cx, |this, cx| this.pass(Phrase::default(), cx));
        }));
    }

    /// `said`, of something that failed: up until it is dismissed.
    pub fn failed(&mut self, said: Phrase, cx: &mut Context<Self>) {
        crate::haptics::play(Haptic::Failed);
        self.stand(said, GoesBy::Nothing, cx);
    }

    /// `said`, of a node that was not reached: up until it is dismissed or a node is reached for.
    pub fn unreached(&mut self, said: Phrase, cx: &mut Context<Self>) {
        self.stand(said, GoesBy::TheNextReach, cx);
    }

    /// `said`, of `what`, failing still: up until it is dismissed or `what` is `mended`.
    pub fn failing(&mut self, what: &'static str, said: Phrase, cx: &mut Context<Self>) {
        self.stand(said, GoesBy::Mending(what), cx);
    }

    /// `what` no longer fails: its notice down, if it is the one up.
    pub fn mended(&mut self, what: &'static str, cx: &mut Context<Self>) {
        if self.goes_by == GoesBy::Mending(what) {
            self.dismiss(cx);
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
    }

    fn pass(&mut self, said: Phrase, cx: &mut Context<Self>) {
        if self.passing != said {
            self.passing = said;
            cx.notify();
        }
    }
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.desk")
}
