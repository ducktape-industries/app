//! The launcher's key screen while the network keeps it waiting and not this device: its node on this computer is down,
//! it does not answer, or it answered without saying which of this device's keys the account holds.

use super::super::super::entities::{Account, Progress, Session, Waited, WayBack};
use super::super::super::ink::{self, *};
use super::{Footer, LauncherLayer, LauncherScreen, Step, progress, row, step_rows};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{Down, Failure, Link, Outside};
use gpui_kit::*;

impl LauncherLayer {
    pub(super) fn waiting(&self, on: Waited, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let network = self.session.read(cx).get().network.clone();
        let screen = match on {
            Waited::OwnNode(down) => self.own_node_down(&network, &down, &ink, cx),
            Waited::Network(link) => self.not_answering(&network, &link, &ink, cx),
            Waited::Unsaid(why) => self.unsaid(&network, &why, &ink, cx),
        };
        self.frame(screen, window, cx)
    }

    fn own_node_down(&self, network: &str, down: &Down, ink: &Ink, cx: &App) -> LauncherScreen {
        let t = Tongue::of(cx);
        let (headline, how) = down.says(network, t);
        let steps = steps_back(network, down, t);
        let its_own_words = match down {
            Down::Failed(failure) => told(Some(&failure.said), failure.more(t), ink, t),
            Down::Apart(outside) => told(outside.said.as_ref(), outside.more(t), ink, t),
            Down::Starting(_) | Down::Renewing(_) | Down::Stopped => Vec::new(),
        };
        let its_steps = (!steps.is_empty()).then(|| {
            let label = t.says("Getting the node back", "노드를 다시 켜는 중");
            progress(label, &steps, ink, t)
        });
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(its_own_words)
            .children(its_steps)
            .children(step_rows(&steps, ink, t));
        let press = down.press().map(|label| {
            let run = self.on_session(Session::poll_now);
            ink::button("bring-back", label.said(t), Kind::Primary, run, false, ink)
        });
        LauncherScreen {
            id: "sign-in",
            caption: self.node_caption(cx),
            now: None,
            footer: self.back_to_networks(None, next(down, t), press, t),
            label: t.says("Node", "노드"),
            headline,
            lead: Some(not_about_the_key(down, how, t)),
            body: vec![form.into_any_element()],
        }
    }

    fn not_answering(&self, network: &str, link: &Link, ink: &Ink, cx: &App) -> LauncherScreen {
        let t = Tongue::of(cx);
        let (headline, next) = link.away(network, t);
        let press = link.press(t).map(|label| {
            let run = self.on_session(Session::poll_now);
            ink::button("bring-back", label, Kind::Primary, run, false, ink)
        });
        LauncherScreen {
            id: "sign-in",
            caption: self.node_caption(cx),
            now: None,
            footer: self.back_to_networks(self.browse(ink, cx), None, press, t),
            label: t.says("Node", "노드"),
            headline,
            lead: Some(next),
            body: Vec::new(),
        }
    }

    fn unsaid(&self, network: &str, why: &Phrase, ink: &Ink, cx: &App) -> LauncherScreen {
        let t = Tongue::of(cx);
        let again = ink::button(
            "unlock",
            t.says("Try again", "다시 시도"),
            Kind::Primary,
            self.with_field(&self.fields.password, crate::shell::sign_in::unlock),
            Press::busy(self.account.read(cx).get().busy),
            ink,
        );
        LauncherScreen {
            id: "sign-in",
            caption: self.node_caption(cx),
            now: None,
            footer: self.back_to_networks(self.browse(ink, cx), None, Some(again), t),
            label: t.says("Node", "노드"),
            headline: t.says(
                format!("{network} didn't say which key is yours"),
                format!("{network}에서 어느 키가 내 것인지 답하지 않았습니다"),
            ),
            lead: Some(t.says(
                "This device has your key. The node refused to say which account it belongs to.",
                "키는 이 기기에 있습니다. 노드가 그 키의 계정을 답하지 않았습니다.",
            )),
            body: vec![alert("unlock-error", why.of(t).clone(), ink)],
        }
    }

    pub(super) fn browse(&self, ink: &Ink, cx: &App) -> Option<AnyElement> {
        let is_offered = self.account.read(cx).offers_reading(cx);
        is_offered.then(|| {
            link_running(
                "browse",
                Tongue::of(cx).says("Read without a key", "키 없이 읽기"),
                self.on_account(Account::browse_without_key),
                true,
                ink,
            )
        })
    }

    pub(super) fn back_to_networks(
        &self,
        link: Option<AnyElement>,
        nudge: Option<Words>,
        press: Option<AnyElement>,
        t: Tongue,
    ) -> Footer {
        Footer {
            back: Some((
                "disconnect",
                t.says("Networks", "네트워크"),
                Box::new(self.leaves(WayBack::Networks)),
            )),
            links: Vec::from_iter(link),
            nudge,
            actions: press.into_iter().collect(),
        }
    }
}

fn not_about_the_key(down: &Down, how: Words, t: Tongue) -> Words {
    match down {
        Down::Failed(Failure { renewed: None, .. })
        | Down::Apart(Outside { untaken: None, .. }) => {
            let not_the_key = t.says("This isn't about your key.", "키 문제가 아닙니다.");
            Words::joined([not_the_key, how], " ")
        }
        Down::Failed(_) | Down::Apart(_) | Down::Stopped => how,
        Down::Starting(_) | Down::Renewing(_) => t.says(
            "Your key and everything on the network stay as they are.",
            "키와 네트워크에 있는 것은 그대로입니다.",
        ),
    }
}

fn next(down: &Down, t: Tongue) -> Option<Words> {
    match down {
        Down::Failed(Failure { renewed: None, .. })
        | Down::Apart(Outside { untaken: None, .. }) => Some(t.says(
            "Gets the newest node and starts it.",
            "최신 노드를 받아 켭니다.",
        )),
        Down::Failed(_) | Down::Apart(_) | Down::Stopped => None,
        Down::Starting(_) | Down::Renewing(_) => Some(t.says(
            "This screen moves on by itself.",
            "이 화면은 저절로 넘어갑니다.",
        )),
    }
}

fn told(said: Option<&Phrase>, more: Vec<Words>, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let said = said.map(|said| alert("node-said", said.of(t).clone(), ink));
    let more = (more.into_iter().enumerate()).map(|(nth, words)| {
        let id = SharedString::from(format!("node-more/{nth}"));
        note(id, words, ink.muted).into_any_element()
    });
    said.into_iter().chain(more).collect()
}

fn steps_back(network: &str, down: &Down, t: Tongue) -> Vec<Step> {
    let get = |progress, percent: Words| {
        let title = t.says("Get the newest node", "최신 노드 받기");
        row(title, percent, progress)
    };
    let start = |progress| row(t.says("Start it", "노드 켜기"), Words::as_is(""), progress);
    let open = || {
        let title = t.says(format!("Open {network}"), format!("{network} 열기"));
        row(title, Words::as_is(""), Progress::Waiting)
    };
    match down {
        Down::Renewing(percent) => {
            let percent = Words::as_is(format!("{percent}%"));
            let get = get(Progress::Running, percent);
            vec![get, start(Progress::Waiting), open()]
        }
        Down::Starting(None) => vec![start(Progress::Running), open()],
        Down::Starting(Some(renewed)) => {
            let get = match renewed {
                Ok(()) => get(Progress::Done, Words::as_is("")),
                Err(why) => get(Progress::Failed, why.of(t).clone()),
            };
            vec![get, start(Progress::Running), open()]
        }
        Down::Failed(_) | Down::Apart(_) | Down::Stopped => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Down, Phrase, Progress, Tongue, steps_back};

    fn marks(down: &Down) -> Vec<Progress> {
        let steps = steps_back("home-net", down, Tongue::English);
        steps.iter().map(|step| step.progress).collect()
    }

    #[test]
    fn the_steps_back_go_on_from_the_newest_node_to_its_start_and_none_shows_where_a_press_is_owed()
    {
        use Progress::{Done, Failed, Running, Waiting};
        assert_eq!(marks(&Down::Renewing(42)), [Running, Waiting, Waiting]);
        let started = |renewed| marks(&Down::Starting(renewed));
        assert_eq!(started(Some(Ok(()))), [Done, Running, Waiting]);
        let unfetched = Err(Phrase::as_is("no route to the server"));
        assert_eq!(started(Some(unfetched)), [Failed, Running, Waiting]);
        assert_eq!(started(None), [Running, Waiting]);
        assert!(marks(&Down::Stopped).is_empty());
    }
}
