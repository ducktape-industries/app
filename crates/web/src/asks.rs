//! What a page's site wishes to use (camera, microphone, screen, location, notifications and the
//! rest CEF asks for), one at a time for the page's owner to put to the person, each yes kept for
//! the site in the page's profile, and each no while the page is open.

use crate::Wish;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cef::{
    ImplMediaAccessCallback as _, ImplPermissionPromptCallback as _, MediaAccessCallback,
    PermissionPromptCallback, PermissionRequestResult,
};
use ducktape_locale::{InEach, Phrase, Tongue, Words};

const ANSWERS: &str = "site-permissions.json";

/// One thing a page may ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Camera,
    Microphone,
    Screen,
    Location,
    Notifications,
    Clipboard,
    /// A permission CEF names by this bit and the app has no word for.
    Other(u32),
}

impl Kind {
    fn kept(self) -> bool {
        !matches!(self, Kind::Screen)
    }

    fn key(self) -> String {
        match self {
            Kind::Camera => "camera".into(),
            Kind::Microphone => "microphone".into(),
            Kind::Screen => "screen".into(),
            Kind::Location => "location".into(),
            Kind::Notifications => "notifications".into(),
            Kind::Clipboard => "clipboard".into(),
            Kind::Other(bit) => format!("permission-{bit}"),
        }
    }

    fn said(self) -> Phrase {
        match self {
            Kind::Camera => crate::sentences::camera,
            Kind::Microphone => crate::sentences::microphone,
            Kind::Screen => crate::sentences::screen,
            Kind::Location => crate::sentences::location,
            Kind::Notifications => crate::sentences::notifications,
            Kind::Clipboard => crate::sentences::clipboard,
            Kind::Other(_) => crate::sentences::other_device_features,
        }
    }
}

fn kinds_of(bits: u32, named: &[(u32, Kind)]) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = (0..32)
        .map(|shift| 1u32 << shift)
        .filter(|bit| bits & bit != 0)
        .map(|bit| {
            (named.iter())
                .find(|(named_bit, _)| *named_bit == bit)
                .map_or(Kind::Other(bit), |(_, kind)| *kind)
        })
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

pub(crate) fn of_media(bits: u32) -> Vec<Kind> {
    let named = [
        (1, Kind::Microphone),
        (2, Kind::Camera),
        (4, Kind::Screen),
        (8, Kind::Screen),
    ];
    kinds_of(bits, &named)
}

pub(crate) fn of_prompt(bits: u32) -> Vec<Kind> {
    let named = [
        (4, Kind::Camera),
        (16, Kind::Clipboard),
        (256, Kind::Location),
        (4096, Kind::Microphone),
        (32768, Kind::Notifications),
    ];
    kinds_of(bits, &named)
}

/// How CEF hears the answer. Told `DENY`, Chromium keeps a no in the profile for good, and the app has no page to
/// take it back on, so it is told that the prompt was dismissed.
pub(crate) enum Callback {
    /// A camera, microphone or screen request: the bits allowed, or none.
    Media(MediaAccessCallback, u32),
    /// Any other prompt, by CEF's id for it.
    Prompt(u64, PermissionPromptCallback),
}

/// What hears the person's answer to one ask.
pub(crate) trait Hears {
    fn hear(self, allowed: bool);
    fn prompt(&self) -> Option<u64>;
}

impl Hears for Callback {
    fn hear(self, allowed: bool) {
        match (self, allowed) {
            (Callback::Media(callback, asked), true) => callback.cont(asked),
            (Callback::Media(callback, _), false) => callback.cancel(),
            (Callback::Prompt(_, callback), true) => callback.cont(PermissionRequestResult::ACCEPT),
            (Callback::Prompt(_, callback), false) => {
                callback.cont(PermissionRequestResult::DISMISS)
            }
        }
    }

    fn prompt(&self) -> Option<u64> {
        match self {
            Callback::Prompt(id, _) => Some(*id),
            Callback::Media(..) => None,
        }
    }
}

struct Ask<H> {
    id: u64,
    site: String,
    kinds: Vec<Kind>,
    hears: H,
}

/// Each site's answers by kind, kept in a profile's file: one for all the profile's pages.
/// A screen share is never kept, so it is asked each time.
pub(crate) struct Answers {
    path: PathBuf,
    by_site: BTreeMap<String, BTreeMap<String, bool>>,
}

impl Answers {
    pub(crate) fn read(profile: &Path) -> Self {
        let path = profile.join(ANSWERS);
        let by_site = (std::fs::read(&path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Answers { path, by_site }
    }

    fn decided(&self, site: &str, kinds: &[Kind]) -> Option<bool> {
        let answers = self.by_site.get(site)?;
        let said: Option<Vec<bool>> = (kinds.iter())
            .map(|kind| answers.get(&kind.key()).copied().filter(|_| kind.kept()))
            .collect();
        said.map(|said| said.into_iter().all(|allowed| allowed))
    }

    fn allow(&mut self, site: &str, kinds: &[Kind]) {
        let kept: Vec<Kind> = kinds.iter().copied().filter(|kind| kind.kept()).collect();
        if kept.is_empty() {
            return;
        }
        let answers = self.by_site.entry(site.to_owned()).or_default();
        for kind in kept {
            answers.insert(kind.key(), true);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.by_site) {
            let _ = std::fs::write(&self.path, bytes);
        }
    }
}

/// The asks of one page that wait, oldest first, what the person refused it, and its profile's answers. CEF tells
/// of a prompt it let go (`dismissed`) while it hears the answer to it, so none of it is borrowed as one hears.
pub(crate) struct Asks<H = Callback> {
    answers: Rc<RefCell<Answers>>,
    refused: RefCell<BTreeSet<(String, Kind)>>,
    waiting: RefCell<Vec<Ask<H>>>,
    asked: Cell<u64>,
}

impl<H: Hears> Asks<H> {
    pub(crate) fn new(answers: Rc<RefCell<Answers>>) -> Self {
        Asks {
            answers,
            refused: RefCell::default(),
            waiting: RefCell::default(),
            asked: Cell::new(0),
        }
    }

    fn decided(&self, site: &str, kinds: &[Kind]) -> Option<bool> {
        let refused = self.refused.borrow();
        let is_refused = |kind: &Kind| refused.contains(&(site.to_owned(), *kind));
        match kinds.iter().any(is_refused) {
            true => Some(false),
            false => self.answers.borrow().decided(site, kinds),
        }
    }

    pub(crate) fn ask(&self, site: String, kinds: Vec<Kind>, hears: H) {
        if let Some(allowed) = self.decided(&site, &kinds) {
            return hears.hear(allowed);
        }
        let id = self.asked.get() + 1;
        self.asked.set(id);
        self.waiting.borrow_mut().push(Ask {
            id,
            site,
            kinds,
            hears,
        });
    }

    pub(crate) fn first(&self) -> Option<(u64, Wish)> {
        let waiting = self.waiting.borrow();
        let ask = waiting.first()?;
        let wish = Wish {
            site: shown_site(&ask.site).to_owned(),
            uses: InEach::made(|t| named(&ask.kinds, t)),
            shows_the_screen: ask.kinds.contains(&Kind::Screen),
        };
        Some((ask.id, wish))
    }

    pub(crate) fn answer(&self, id: u64, answer: Option<bool>) {
        let at = self.waiting.borrow().iter().position(|ask| ask.id == id);
        let Some(at) = at else {
            return;
        };
        let ask = self.waiting.borrow_mut().remove(at);
        match answer {
            Some(true) => self.answers.borrow_mut().allow(&ask.site, &ask.kinds),
            Some(false) => {
                let kept = ask.kinds.iter().filter(|kind| kind.kept());
                let kept = kept.map(|kind| (ask.site.clone(), *kind));
                self.refused.borrow_mut().extend(kept);
            }
            None => {}
        }
        ask.hears.hear(answer == Some(true));
        self.hear_decided();
    }

    fn hear_decided(&self) {
        let decided = |ask: &Ask<H>| self.decided(&ask.site, &ask.kinds);
        let waiting = self.waiting.take();
        let (known, waiting) = waiting
            .into_iter()
            .partition::<Vec<_>, _>(|ask| decided(ask).is_some());
        self.waiting.replace(waiting);
        for ask in known {
            let allowed = decided(&ask) == Some(true);
            ask.hears.hear(allowed);
        }
    }

    pub(crate) fn dismissed(&self, prompt: u64) {
        let is_it = |ask: &Ask<H>| ask.hears.prompt() == Some(prompt);
        self.waiting.borrow_mut().retain(|ask| !is_it(ask));
    }

    pub(crate) fn refuse_all(&self) {
        for ask in self.waiting.take() {
            ask.hears.hear(false);
        }
    }
}

fn named(kinds: &[Kind], t: Tongue) -> Words {
    let words: Vec<Words> = kinds.iter().map(|kind| kind.said().said(t)).collect();
    match words.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => {
            let listed = Words::joined(rest.iter().cloned(), ", ");
            say!(t, listed_and_last, listed, last)
        }
        None => crate::sentences::other_device_features.said(t),
    }
}

fn shown_site(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    rest.trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cefs_bits_read_as_the_kinds_a_person_is_asked() {
        assert_eq!(of_media(3), [Kind::Camera, Kind::Microphone]);
        assert_eq!(of_media(12), [Kind::Screen]);
        assert_eq!(
            of_prompt(256 | 32768 | 64),
            [Kind::Location, Kind::Notifications, Kind::Other(64)]
        );
    }

    fn unkept() -> Answers {
        Answers {
            path: PathBuf::new(),
            by_site: BTreeMap::new(),
        }
    }

    struct Heard(Rc<RefCell<Vec<bool>>>);

    impl Hears for Heard {
        fn hear(self, allowed: bool) {
            self.0.borrow_mut().push(allowed);
        }

        fn prompt(&self) -> Option<u64> {
            None
        }
    }

    const SITE: &str = "https://meet.example";

    fn answers<H: Hears>(tab: &Asks<H>, answer: Option<bool>) {
        let (id, _) = tab.first().expect("an ask waits");
        tab.answer(id, answer);
    }

    #[test]
    fn a_yes_holds_for_every_page_of_the_profile_and_for_what_waits_behind_it() {
        let kept = Rc::new(RefCell::new(unkept()));
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = || Heard(heard.clone());
        let tab = Asks::new(kept.clone());
        let other_tab = Asks::new(kept);
        tab.ask(SITE.into(), vec![Kind::Camera], hears());
        tab.ask(SITE.into(), vec![Kind::Camera], hears());
        answers(&tab, Some(true));
        assert_eq!(*heard.borrow(), [true, true]);
        assert_eq!(tab.first(), None);
        other_tab.ask(SITE.into(), vec![Kind::Camera], hears());
        assert_eq!(*heard.borrow(), [true, true, true]);
        tab.ask(SITE.into(), vec![Kind::Screen], hears());
        answers(&tab, Some(true));
        tab.ask(SITE.into(), vec![Kind::Screen], hears());
        let (_, wish) = tab.first().expect("a screen share is asked each time");
        assert_eq!(wish.site, "meet.example");
        assert!(wish.shows_the_screen);
        assert_eq!(wish.uses.said(Tongue::ENGLISH).as_str(), "screen");
        assert_eq!(wish.uses.said(Tongue::brought("ko")).as_str(), "화면");
    }

    #[test]
    fn a_no_holds_while_the_page_is_open_and_no_answer_holds_for_nothing() {
        let kept = Rc::new(RefCell::new(unkept()));
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = || Heard(heard.clone());
        let both = || vec![Kind::Camera, Kind::Microphone];
        let tab = Asks::new(kept.clone());
        tab.ask(SITE.into(), both(), hears());
        answers(&tab, None);
        assert_eq!(*heard.borrow(), [false]);
        tab.ask(SITE.into(), both(), hears());
        answers(&tab, Some(false));
        tab.ask(SITE.into(), vec![Kind::Camera], hears());
        assert_eq!(*heard.borrow(), [false; 3], "asked again and again");
        assert_eq!(tab.first(), None);
        let opened_again = Asks::new(kept);
        opened_again.ask(SITE.into(), vec![Kind::Camera], hears());
        assert!(opened_again.first().is_some(), "refused for good");
    }

    struct Prompt {
        id: u64,
        asks: std::rc::Weak<Asks<Prompt>>,
        heard: Rc<RefCell<Vec<bool>>>,
    }

    impl Hears for Prompt {
        fn hear(self, allowed: bool) {
            self.heard.borrow_mut().push(allowed);
            if let Some(asks) = self.asks.upgrade() {
                asks.dismissed(self.id);
            }
        }

        fn prompt(&self) -> Option<u64> {
            Some(self.id)
        }
    }

    #[test]
    fn a_prompt_cef_lets_go_of_as_it_hears_the_answer_is_answered() {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let tab = Rc::new(Asks::new(Rc::new(RefCell::new(unkept()))));
        let prompt = |id: u64| Prompt {
            id,
            asks: Rc::downgrade(&tab),
            heard: heard.clone(),
        };
        tab.ask(SITE.into(), vec![Kind::Location], prompt(1));
        tab.ask(SITE.into(), vec![Kind::Location], prompt(2));
        tab.ask(SITE.into(), vec![Kind::Notifications], prompt(3));
        answers(&tab, Some(true));
        assert_eq!(*heard.borrow(), [true, true]);
        tab.dismissed(3);
        assert_eq!(tab.first(), None, "the site took it back");
        tab.ask(SITE.into(), vec![Kind::Clipboard], prompt(4));
        tab.refuse_all();
        assert_eq!(*heard.borrow(), [true, true, false]);
    }

    #[test]
    fn a_site_is_decided_only_when_every_kind_asked_was_answered() {
        let mut answers = unkept();
        answers.allow(SITE, &[Kind::Camera]);
        assert_eq!(answers.decided(SITE, &[Kind::Camera]), Some(true));
        let both = [Kind::Camera, Kind::Microphone];
        assert_eq!(answers.decided(SITE, &both), None);
        answers.allow(SITE, &[Kind::Microphone]);
        assert_eq!(answers.decided(SITE, &both), Some(true));
        assert_eq!(
            answers.decided("https://other.example", &[Kind::Camera]),
            None
        );
        answers.allow(SITE, &[Kind::Screen]);
        assert_eq!(answers.decided(SITE, &[Kind::Screen]), None);
        assert_eq!(shown_site("https://meet.example/"), "meet.example");
    }
}
