//! This computer's own node while a network is away because of it: how it is down, in the words every shell says it
//! with (how it is, then why or what comes next), and what the press that brings it back is called.
use std::path::{Path, PathBuf};

use ducktape_locale::{Phrase, Tongue, Words};

/// How the node this computer runs for a network is down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Down {
    /// It is being started, after this exchange of its `ducktape` where there was one.
    Starting(Option<Renewal>),
    /// It was started, after this exchange where there was one, and has yet to answer, which one that hangs never does.
    ComingUp(Option<Renewal>),
    /// Its `ducktape` is being exchanged for the newest, this much of it fetched in percent; it starts after.
    Renewing(u8),
    /// The person stopped it.
    Stopped,
    /// It stopped on an error, said here.
    Failed(Failure),
    /// Its person runs it apart from the app, and it does not run.
    Apart(Outside),
}

/// What a node that did not run said, and how its `ducktape` was renewed for that start, where it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub said: Phrase,
    pub log: Option<PathBuf>,
    pub renewed: Option<Renewal>,
}

/// What a node its person runs apart from the app ended on, where no one stopped it, and why the press that asked for it
/// back left it as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outside {
    pub said: Option<Phrase>,
    pub log: Option<PathBuf>,
    pub untaken: Option<Phrase>,
}

/// Whether a node's `ducktape` was exchanged for the newest, or why not.
pub type Renewal = Result<(), Phrase>;

impl Down {
    /// Whether nothing but a press brings it back. One that comes up offers its press too, and mostly needs none.
    pub fn waits_for_a_press(&self) -> bool {
        match self {
            Self::Starting(_) | Self::ComingUp(_) | Self::Renewing(_) => false,
            Self::Stopped | Self::Failed(_) | Self::Apart(_) => true,
        }
    }

    pub fn state(&self, t: Tongue) -> Words {
        match self {
            Self::Starting(_) | Self::ComingUp(_) => say!(t, starting),
            Self::Renewing(_) => say!(t, updating),
            Self::Stopped | Self::Failed(_) | Self::Apart(_) => say!(t, not_running),
        }
    }

    pub fn press(&self) -> Option<Phrase> {
        match self {
            Self::Starting(_) | Self::Renewing(_) => None,
            Self::Stopped => Some(crate::sentences::start),
            Self::ComingUp(None)
            | Self::Failed(Failure { renewed: None, .. })
            | Self::Apart(Outside { untaken: None, .. }) => {
                Some(crate::sentences::update_and_start)
            }
            Self::ComingUp(Some(_))
            | Self::Failed(Failure {
                renewed: Some(_), ..
            })
            | Self::Apart(Outside {
                untaken: Some(_), ..
            }) => Some(crate::sentences::try_again),
        }
    }

    pub fn says(&self, network: &str, t: Tongue) -> (Words, Words) {
        let not_running = say!(t, network_s_node_on_this, network);
        match self {
            Self::Starting(_) => (
                say!(t, starting_network_s_node, network),
                say!(t, it_opens_by_itself_once_it),
            ),
            Self::ComingUp(_) => (
                say!(t, starting_network_s_node, network),
                say!(t, its_node_has_started_and),
            ),
            Self::Renewing(percent) => (
                say!(t, updating_network_s_node, network),
                say!(t, getting_newest_node_percent, percent),
            ),
            Self::Stopped => (not_running, say!(t, its_node_stays_stopped_until)),
            Self::Failed(failure) => (not_running, failure.how(t)),
            Self::Apart(outside) => (not_running, outside.how(t)),
        }
    }
}

impl Failure {
    fn how(&self, t: Tongue) -> Words {
        match &self.renewed {
            None => say!(t, its_node_stopped_on_error),
            Some(Ok(())) => say!(t, its_node_is_newest_and),
            Some(Err(_)) => say!(t, newest_node_could_not_be),
        }
    }

    pub fn more(&self, t: Tongue) -> Vec<Words> {
        let unfetched = match &self.renewed {
            Some(Err(why)) => Some(say!(t, not_fetched_because, why = why.said(t))),
            Some(Ok(())) | None => None,
        };
        let log = self.log.as_deref().map(|log| logged(log, t));
        unfetched.into_iter().chain(log).collect()
    }
}

impl Outside {
    pub fn how(&self, t: Tongue) -> Words {
        match &self.untaken {
            None => say!(t, it_was_started_outside_ducktape),
            Some(_) => say!(t, it_could_not_be_brought),
        }
    }

    pub fn more(&self, t: Tongue) -> Vec<Words> {
        let untaken = self
            .untaken
            .as_ref()
            .map(|why| say!(t, not_brought_back_because, why = why.said(t)));
        let log = self.log.as_deref().map(|log| logged(log, t));
        untaken.into_iter().chain(log).collect()
    }
}

fn logged(log: &Path, t: Tongue) -> Words {
    say!(t, its_log_log, log = log.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(renewed: Option<Renewal>) -> Down {
        Down::Failed(Failure {
            said: Phrase::as_is("the trust record could not be read"),
            log: Some(PathBuf::from("/a/service.log")),
            renewed,
        })
    }

    fn apart(untaken: Option<Phrase>) -> Down {
        Down::Apart(Outside {
            said: Some(Phrase::as_is("the trust record could not be read")),
            log: Some(PathBuf::from("/a/service.log")),
            untaken,
        })
    }

    #[test]
    fn each_way_down_is_said_and_offers_a_press_wherever_one_may_bring_it_back() {
        let unfetched = Phrase::as_is("no route to the server");
        let (by_itself, by_a_press) = (false, true);
        let ways = [
            (Down::Starting(None), None, by_itself),
            (Down::Renewing(42), None, by_itself),
            (Down::ComingUp(None), Some("Update and start"), by_itself),
            (Down::Stopped, Some("Start"), by_a_press),
            (failed(None), Some("Update and start"), by_a_press),
            (failed(Some(Ok(()))), Some("Try again"), by_a_press),
            (
                failed(Some(Err(unfetched.clone()))),
                Some("Try again"),
                by_a_press,
            ),
            (apart(None), Some("Update and start"), by_a_press),
            (apart(Some(unfetched)), Some("Try again"), by_a_press),
        ];
        let again = Down::ComingUp(Some(Ok(()))).press();
        assert_eq!(
            again.map(|label| label.english()).as_deref(),
            Some("Try again")
        );
        let mut said = Vec::new();
        for (down, press, waits) in ways {
            let label = down.press().map(|label| label.english());
            assert_eq!(label.as_deref(), press, "{down:?}");
            assert_eq!(down.waits_for_a_press(), waits, "{down:?}");
            let (how, next) = down.says("home-net", Tongue::ENGLISH);
            assert!(how.contains("home-net"), "{how}");
            assert!(how.contains("on this computer"), "{how}");
            said.push(format!("{how}. {next}"));
        }
        said.sort();
        said.dedup();
        assert_eq!(said.len(), 9, "two ways down read alike: {said:?}");
    }

    #[test]
    fn a_failure_names_its_log_and_why_the_newest_was_not_fetched() {
        let said = |more: Vec<Words>| more.iter().map(ToString::to_string).collect::<Vec<_>>();
        let more = |down: &Down| match down {
            Down::Failed(failure) => said(failure.more(Tongue::ENGLISH)),
            Down::Apart(outside) => said(outside.more(Tongue::ENGLISH)),
            other => panic!("{other:?}"),
        };
        let log = "Its log: /a/service.log";
        assert_eq!(more(&failed(None)), [log]);
        assert_eq!(more(&failed(Some(Ok(())))), [log]);
        let unfetched = failed(Some(Err(Phrase::as_is("no route to the server"))));
        assert_eq!(
            more(&unfetched),
            ["Not fetched: no route to the server", log]
        );
        assert_eq!(more(&apart(None)), [log]);
        let untaken = apart(Some(Phrase::as_is("no route to the server")));
        assert_eq!(
            more(&untaken),
            ["Not brought back: no route to the server", log]
        );
    }
}
