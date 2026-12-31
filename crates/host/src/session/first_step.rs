//! What the app does by itself before the first screen a person is on, by name, so that whoever opens it can be told
//! before that screen is drawn (the page's own words over its canvas). None once that screen stands, and none where a
//! step went nowhere or waits for the person: why is that screen's to say, and so is what they can do about it.
use super::{AccountState, Link, Reads, Screen, SessionState, Shared};
use crate::backend::KeySeat;
use noded_client::endpoint::host_of;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirstStep {
    /// The node at this host is asked which network it runs.
    Connecting(String),
    /// This device's key opens, and the network says whose it is.
    SigningIn,
}

impl FirstStep {
    pub fn of(shared: &Shared, reads: &Reads) -> Option<Self> {
        let session = reads.read(&shared.session).get();
        let account = reads.read(&shared.account).get();
        Self::under_way(*reads.read(&shared.screen).get(), session, account)
    }

    fn under_way(screen: Screen, session: &SessionState, account: &AccountState) -> Option<Self> {
        let went_nowhere = [
            &session.endpoint_error,
            &session.unreached,
            &session.error,
            &account.error,
        ];
        if went_nowhere.iter().any(|why| !why.is_empty()) | account.unanswered.is_some() {
            return None;
        }
        match screen {
            Screen::Connect if session.connecting => {
                Some(Self::Connecting(host_of(&session.reaching).to_owned()))
            }
            Screen::Unlock { .. } if !account.reads_only => {
                let asks_nobody = matches!(
                    account.key,
                    KeySeat::Closed | KeySeat::Opening | KeySeat::Open(_)
                );
                let is_answered = matches!(session.link, Link::Connected | Link::Unheard);
                (asks_nobody & is_answered).then_some(Self::SigningIn)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Silence;
    use super::super::Unanswered;
    use super::*;
    use ducktape_locale::Phrase;
    use noded_client::identity::Missed;

    const AT_THE_KEY: Screen = Screen::Unlock { awaiting: false };

    fn reaching() -> SessionState {
        SessionState {
            connecting: true,
            reaching: "https://demo.ducktape.industries".to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn each_step_to_the_first_screen_is_named_and_that_screen_ends_them() {
        let account = AccountState::default();
        let (reaching, connected) = (reaching(), SessionState::default());
        let step = |screen, session| FirstStep::under_way(screen, session, &account);
        let host = "demo.ducktape.industries".to_owned();
        assert_eq!(
            step(Screen::Connect, &reaching),
            Some(FirstStep::Connecting(host))
        );
        for awaiting in [false, true] {
            let at_the_key = step(Screen::Unlock { awaiting }, &connected);
            assert_eq!(at_the_key, Some(FirstStep::SigningIn));
        }
        for stands in [Screen::Connect, Screen::Layout, Screen::Desk] {
            assert_eq!(step(stands, &connected), None, "{stands:?}");
        }
    }

    #[test]
    fn a_step_that_went_nowhere_or_waits_for_the_person_is_left_to_its_screen() {
        let why = || Phrase::as_is("error sending request");
        let unreached = SessionState {
            error: why(),
            ..reaching()
        };
        let account = AccountState::default();
        assert_eq!(
            FirstStep::under_way(Screen::Connect, &unreached, &account),
            None
        );
        let away = SessionState {
            link: Link::Away(Silence::Unexplained),
            ..Default::default()
        };
        assert_eq!(FirstStep::under_way(AT_THE_KEY, &away, &account), None);
        let connected = SessionState::default();
        for account in [
            AccountState {
                key: KeySeat::Password,
                ..Default::default()
            },
            AccountState {
                key: KeySeat::Locked,
                ..Default::default()
            },
            AccountState {
                error: why(),
                ..Default::default()
            },
            AccountState {
                reads_only: true,
                ..Default::default()
            },
            AccountState {
                unanswered: Some(Unanswered::Failed(Missed::Otherwise(why()))),
                ..Default::default()
            },
            AccountState {
                unanswered: Some(Unanswered::Failed(Missed::Unanswered(why()))),
                ..Default::default()
            },
        ] {
            let step = FirstStep::under_way(AT_THE_KEY, &connected, &account);
            assert_eq!(step, None, "{account:?}");
        }
    }
}
