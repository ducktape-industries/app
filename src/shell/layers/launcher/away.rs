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
        let t = Tongue::of(cx);
        let network = self.session.read(cx).get().network.clone();
        let screen = match on {
            Waited::OwnNode(down) => self.own_node_down(&network, &down, &ink, cx),
            Waited::Network(link) => {
                self.not_answering(link.away(&network, t), link.press(t), &ink, cx)
            }
            Waited::Unled(why) => {
                let lead = why.said(t);
                let link = Link::Disconnected(why);
                let (headline, _) = link.away(&network, t);
                self.not_answering((headline, lead), link.press(t), &ink, cx)
            }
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
            Down::Starting(_) | Down::ComingUp(_) | Down::Renewing(_) | Down::Stopped => Vec::new(),
        };
        let its_steps = (!steps.is_empty()).then(|| {
            let label = say!(t, getting_node_back);
            progress(label, &steps, ink, t)
        });
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(its_own_words)
            .children(its_steps)
            .children(step_rows(&steps, ink, t));
        let bring_back = down.press().map(|label| {
            let (label, run) = (label.said(t), self.on_session(Session::poll_now));
            match down.waits_for_a_press() {
                true => ink::button("bring-back", label, Kind::Primary, run, false, ink),
                false => link_running("bring-back", label, run, true, ink),
            }
        });
        let (press, link) = match down.waits_for_a_press() {
            true => (bring_back, None),
            false => (None, bring_back),
        };
        LauncherScreen {
            id: "sign-in",
            caption: self.node_caption(cx),
            now: None,
            footer: self.back_to_networks(link, next(down, t), press, t),
            label: say!(t, node),
            headline,
            lead: Some(not_about_the_key(down, how, t)),
            body: vec![form.into_any_element()],
        }
    }

    fn not_answering(
        &self,
        (headline, next): (Words, Words),
        press: Option<Words>,
        ink: &Ink,
        cx: &App,
    ) -> LauncherScreen {
        let t = Tongue::of(cx);
        let press = press.map(|label| {
            let run = self.on_session(Session::poll_now);
            ink::button("bring-back", label, Kind::Primary, run, false, ink)
        });
        LauncherScreen {
            id: "sign-in",
            caption: self.node_caption(cx),
            now: None,
            footer: self.back_to_networks(self.browse(ink, cx), None, press, t),
            label: say!(t, node),
            headline,
            lead: Some(next),
            body: Vec::new(),
        }
    }

    fn unsaid(&self, network: &str, why: &Phrase, ink: &Ink, cx: &App) -> LauncherScreen {
        let t = Tongue::of(cx);
        let again = ink::button(
            "unlock",
            say!(t, try_again),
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
            label: say!(t, node),
            headline: say!(t, network_didnt_say_which_key, network),
            lead: Some(say!(t, this_device_has_your_key)),
            body: vec![alert("unlock-error", why.said(t), ink)],
        }
    }

    pub(super) fn browse(&self, ink: &Ink, cx: &App) -> Option<AnyElement> {
        let is_offered = self.account.read(cx).offers_reading(cx);
        is_offered.then(|| {
            link_running(
                "browse",
                say!(Tongue::of(cx), read_without_key),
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
                say!(t, networks),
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
            let not_the_key = say!(t, this_isnt_about_your_key);
            Words::joined([not_the_key, how], " ")
        }
        Down::Failed(_) | Down::Apart(_) | Down::Stopped => how,
        Down::Starting(_) | Down::ComingUp(_) | Down::Renewing(_) => {
            say!(t, your_key_and_everything_on)
        }
    }
}

fn next(down: &Down, t: Tongue) -> Option<Words> {
    match down {
        Down::Failed(Failure { renewed: None, .. })
        | Down::Apart(Outside { untaken: None, .. }) => Some(say!(t, gets_newest_node_and_starts)),
        Down::Failed(_) | Down::Apart(_) | Down::Stopped => None,
        Down::Starting(_) | Down::ComingUp(_) | Down::Renewing(_) => {
            Some(say!(t, this_screen_moves_on_by))
        }
    }
}

fn told(said: Option<&Phrase>, more: Vec<Words>, ink: &Ink, t: Tongue) -> Vec<AnyElement> {
    let said = said.map(|said| alert("node-said", said.said(t), ink));
    let more = (more.into_iter().enumerate()).map(|(nth, words)| {
        let id = SharedString::from(format!("node-more/{nth}"));
        note(id, words, ink.muted).into_any_element()
    });
    said.into_iter().chain(more).collect()
}

fn steps_back(network: &str, down: &Down, t: Tongue) -> Vec<Step> {
    let get = |progress, percent: Words| {
        let title = say!(t, get_newest_node);
        row(title, percent, progress)
    };
    let start = |progress| row(say!(t, start_it), Words::as_is(""), progress);
    let open = || {
        let title = say!(t, open_network, network);
        row(title, Words::as_is(""), Progress::Waiting)
    };
    match down {
        Down::Renewing(percent) => {
            let percent = Words::as_is(format!("{percent}%"));
            let get = get(Progress::Running, percent);
            vec![get, start(Progress::Waiting), open()]
        }
        Down::Starting(None) | Down::ComingUp(None) => vec![start(Progress::Running), open()],
        Down::Starting(Some(renewed)) | Down::ComingUp(Some(renewed)) => {
            let get = match renewed {
                Ok(()) => get(Progress::Done, Words::as_is("")),
                Err(why) => get(Progress::Failed, why.said(t)),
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
        let steps = steps_back("home-net", down, Tongue::ENGLISH);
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
        let has_yet_to_answer = |renewed| marks(&Down::ComingUp(renewed));
        assert_eq!(has_yet_to_answer(Some(Ok(()))), [Done, Running, Waiting]);
        assert_eq!(has_yet_to_answer(None), [Running, Waiting]);
        assert!(marks(&Down::Stopped).is_empty());
    }
}
