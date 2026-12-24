//! This computer's own node while a network is away because of it: how it is down, in the words every shell says it
//! with (how it is, then why or what comes next), and what the press that brings it back is called.
use std::path::PathBuf;

use ducktape_locale::{Both, Phrase, Tongue, Words};

/// How the node this computer runs for a network is down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Down {
    /// It is being started, after this exchange of its `ducktape` where there was one.
    Starting(Option<Renewal>),
    /// Its `ducktape` is being exchanged for the newest, this much of it fetched in percent; it starts after.
    Renewing(u8),
    /// The person stopped it.
    Stopped,
    /// It stopped on an error, said here.
    Failed(Failure),
}

/// What a node that did not run said, and how its `ducktape` was renewed for that start, where it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub said: Phrase,
    pub log: Option<PathBuf>,
    pub renewed: Option<Renewal>,
}

/// Whether a node's `ducktape` was exchanged for the newest, or why not.
pub type Renewal = Result<(), Phrase>;

impl Down {
    pub fn waits_for_a_press(&self) -> bool {
        self.press().is_some()
    }

    pub fn state(&self, t: Tongue) -> Words {
        match self {
            Self::Starting(_) => t.says("Starting", "시작하는 중"),
            Self::Renewing(_) => t.says("Updating", "새 버전으로 바꾸는 중"),
            Self::Stopped | Self::Failed(_) => t.says("Not running", "꺼짐"),
        }
    }

    pub fn press(&self) -> Option<Both<&'static str>> {
        match self {
            Self::Starting(_) | Self::Renewing(_) => None,
            Self::Stopped => Some(Both::new("Start", "시작")),
            Self::Failed(Failure { renewed: None, .. }) => {
                Some(Both::new("Update and start", "새 버전으로 시작"))
            }
            Self::Failed(Failure {
                renewed: Some(_), ..
            }) => Some(Both::new("Try again", "다시 시도")),
        }
    }

    pub fn says(&self, network: &str, t: Tongue) -> (Words, Words) {
        let not_running = t.says(
            format!("{network}'s node on this computer isn't running"),
            format!("이 컴퓨터의 {network} 노드가 꺼져 있습니다"),
        );
        match self {
            Self::Starting(_) => (
                t.says(
                    format!("Starting {network}'s node"),
                    format!("{network} 노드를 시작하는 중"),
                ),
                t.says(
                    "It opens by itself once it connects.",
                    "연결되면 저절로 열립니다.",
                ),
            ),
            Self::Renewing(percent) => (
                t.says(
                    format!("Updating {network}'s node"),
                    format!("{network} 노드를 새 버전으로 바꾸는 중"),
                ),
                t.says(
                    format!("Getting the newest node: {percent}%."),
                    format!("최신 노드를 받는 중: {percent}%."),
                ),
            ),
            Self::Stopped => (
                not_running,
                t.says(
                    "Its node stays stopped until you start it.",
                    "노드는 다시 시작할 때까지 멈춰 있습니다.",
                ),
            ),
            Self::Failed(failure) => (not_running, failure.how(t)),
        }
    }
}

impl Failure {
    fn how(&self, t: Tongue) -> Words {
        match &self.renewed {
            None => t.says(
                "Its node stopped on an error as it started.",
                "노드가 시작하다가 오류로 멈췄습니다.",
            ),
            Some(Ok(())) => t.says(
                "Its node is the newest and stopped on an error as it started.",
                "최신 노드인데도 시작하다가 오류로 멈췄습니다.",
            ),
            Some(Err(_)) => t.says(
                "The newest node could not be fetched, and the one here stopped again.",
                "최신 노드를 받지 못했고, 있던 노드는 또 멈췄습니다.",
            ),
        }
    }

    pub fn more(&self, t: Tongue) -> Vec<Words> {
        let unfetched = match &self.renewed {
            Some(Err(why)) => Some(t.says(
                format!("Not fetched: {}", why.of(t)),
                format!("받지 못한 까닭: {}", why.of(t)),
            )),
            Some(Ok(())) | None => None,
        };
        let log = self.log.as_ref().map(|log| {
            t.says(
                format!("Its log: {}", log.display()),
                format!("로그: {}", log.display()),
            )
        });
        unfetched.into_iter().chain(log).collect()
    }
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

    #[test]
    fn each_way_down_is_said_and_offers_a_press_only_where_nothing_else_brings_it_back() {
        let unfetched = Phrase::as_is("no route to the server");
        let ways = [
            (Down::Starting(None), None),
            (Down::Renewing(42), None),
            (Down::Stopped, Some("Start")),
            (failed(None), Some("Update and start")),
            (failed(Some(Ok(()))), Some("Try again")),
            (failed(Some(Err(unfetched))), Some("Try again")),
        ];
        let mut said = Vec::new();
        for (down, press) in ways {
            let label = down.press().map(|label| *label.of(Tongue::English));
            assert_eq!(label, press, "{down:?}");
            assert_eq!(down.waits_for_a_press(), press.is_some());
            let (how, next) = down.says("home-net", Tongue::English);
            assert!(how.contains("home-net's node"), "{how}");
            said.push(format!("{how}. {next}"));
        }
        said.sort();
        said.dedup();
        assert_eq!(said.len(), 6, "two ways down read alike: {said:?}");
    }

    #[test]
    fn a_failure_names_its_log_and_why_the_newest_was_not_fetched() {
        let more = |down: &Down| match down {
            Down::Failed(failure) => {
                let more = failure.more(Tongue::English);
                more.iter().map(ToString::to_string).collect::<Vec<_>>()
            }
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
    }
}
