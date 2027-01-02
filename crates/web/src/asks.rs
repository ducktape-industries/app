//! What a page wishes to use (camera, microphone, screen, notifications and the rest CEF asks
//! for), one at a time for its owner to put to the person: a site's yes is kept in the page's
//! profile, a network document's while that document is open, and each no while the page is.

use crate::{Asking, Wish};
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
const LOCATION_THE_APP_CANNOT_GIVE: u32 = 256;

/// One thing a page may ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Camera,
    Microphone,
    Screen,
    Notifications,
    Clipboard,
    /// A permission CEF names by this bit and the app has no word for.
    Other(u32),
}

const UNNAMED: Kind = Kind::Other(0);

impl Kind {
    fn kept(self) -> bool {
        !matches!(self, Kind::Screen | UNNAMED)
    }

    fn key(self) -> String {
        match self {
            Kind::Camera => "camera".into(),
            Kind::Microphone => "microphone".into(),
            Kind::Screen => "screen".into(),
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
    match kinds.is_empty() {
        true => vec![UNNAMED],
        false => kinds,
    }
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

fn of_prompt(bits: u32) -> Option<Vec<Kind>> {
    let named = [
        (4, Kind::Camera),
        (16, Kind::Clipboard),
        (4096, Kind::Microphone),
        (32768, Kind::Notifications),
    ];
    let can_be_given = bits & LOCATION_THE_APP_CANNOT_GIVE == 0;
    can_be_given.then(|| kinds_of(bits, &named))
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

/// The document a page shows, by the address it was loaded from, whatever address it gives itself since, and what the
/// person allowed it.
#[derive(Default)]
pub(crate) struct Document {
    address: String,
    allowed: BTreeSet<Kind>,
}

impl Document {
    fn decided(&self, site: &str, kinds: &[Kind]) -> Option<bool> {
        let all = kinds.iter().all(|kind| self.allowed.contains(kind));
        match crate::scheme::ours(site) {
            true => all.then_some(true),
            false => Some(false),
        }
    }
}

/// Whom a yes is for, and how long it holds.
pub(crate) enum Yeses {
    /// A site of the web: every page of it in the profile, from then on.
    OfASite(Rc<RefCell<Answers>>),
    /// A document of a network. Chromium takes all of them for one site, whoever put each there, so a yes is for the
    /// open one alone, until another is loaded.
    OfTheDocument(RefCell<Document>),
}

impl Yeses {
    pub(crate) fn of_the_document() -> Self {
        Yeses::OfTheDocument(RefCell::default())
    }

    fn decided(&self, site: &str, kinds: &[Kind]) -> Option<bool> {
        match self {
            Yeses::OfASite(answers) => answers.borrow().decided(site, kinds),
            Yeses::OfTheDocument(document) => document.borrow().decided(site, kinds),
        }
    }

    fn allow(&self, site: &str, kinds: &[Kind]) {
        match self {
            Yeses::OfASite(answers) => answers.borrow_mut().allow(site, kinds),
            Yeses::OfTheDocument(document) => {
                let kept = kinds.iter().copied().filter(|kind| kind.kept());
                document.borrow_mut().allowed.extend(kept);
            }
        }
    }

    fn loaded(&self, address: &str) {
        if let Yeses::OfTheDocument(document) = self {
            document.replace(Document {
                address: address.to_owned(),
                ..Document::default()
            });
        }
    }

    fn asking(&self, site: &str) -> Asking {
        match self {
            Yeses::OfASite(_) => Asking::Site(shown_site(site).to_owned()),
            Yeses::OfTheDocument(document) => Asking::Document(document.borrow().address.clone()),
        }
    }
}

/// The asks of one page that wait, oldest first, what the person refused it, and what they allowed. CEF tells of a
/// prompt it let go (`dismissed`) while it hears the answer to it, so none of it is borrowed as one hears.
pub(crate) struct Asks<H = Callback> {
    yeses: Yeses,
    refused: RefCell<BTreeSet<(String, Kind)>>,
    waiting: RefCell<Vec<Ask<H>>>,
    asked: Cell<u64>,
}

impl<H: Hears> Asks<H> {
    pub(crate) fn new(yeses: Yeses) -> Self {
        Asks {
            yeses,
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
            false => self.yeses.decided(site, kinds),
        }
    }

    pub(crate) fn prompted(&self, site: String, bits: u32, hears: H) {
        match of_prompt(bits) {
            Some(kinds) => self.ask(site, kinds, hears),
            None => hears.hear(false),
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
            asking: self.yeses.asking(&ask.site),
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
            Some(true) => self.yeses.allow(&ask.site, &ask.kinds),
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

    pub(crate) fn loaded(&self, address: &str) {
        self.refuse_all();
        self.yeses.loaded(address);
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
            of_prompt(32768 | 64),
            Some(vec![Kind::Notifications, Kind::Other(64)])
        );
        assert_eq!(of_prompt(0), Some(vec![UNNAMED]), "no bit is no yes");
    }

    fn unkept() -> Answers {
        Answers {
            path: PathBuf::new(),
            by_site: BTreeMap::new(),
        }
    }

    fn of_sites() -> impl Fn() -> Yeses {
        let kept = Rc::new(RefCell::new(unkept()));
        move || Yeses::OfASite(kept.clone())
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
        let kept = of_sites();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = || Heard(heard.clone());
        let tab = Asks::new(kept());
        let other_tab = Asks::new(kept());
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
        assert_eq!(wish.asking, Asking::Site("meet.example".into()));
        assert!(wish.shows_the_screen);
        assert_eq!(wish.uses.said(Tongue::ENGLISH).as_str(), "screen");
        assert_eq!(wish.uses.said(Tongue::brought("ko")).as_str(), "화면");
    }

    #[test]
    fn a_no_holds_while_the_page_is_open_and_no_answer_holds_for_nothing() {
        let kept = of_sites();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = || Heard(heard.clone());
        let both = || vec![Kind::Camera, Kind::Microphone];
        let tab = Asks::new(kept());
        tab.ask(SITE.into(), both(), hears());
        answers(&tab, None);
        assert_eq!(*heard.borrow(), [false]);
        tab.ask(SITE.into(), both(), hears());
        answers(&tab, Some(false));
        tab.ask(SITE.into(), vec![Kind::Camera], hears());
        assert_eq!(*heard.borrow(), [false; 3], "asked again and again");
        assert_eq!(tab.first(), None);
        let opened_again = Asks::new(kept());
        opened_again.ask(SITE.into(), vec![Kind::Camera], hears());
        assert!(opened_again.first().is_some(), "refused for good");
    }

    #[test]
    fn where_this_computer_is_is_refused_with_no_question() {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = || Heard(heard.clone());
        let tab = Asks::new(of_sites()());
        tab.prompted(SITE.into(), 256, hears());
        tab.prompted(SITE.into(), 256 | 32768, hears());
        assert_eq!(tab.first(), None);
        assert_eq!(*heard.borrow(), [false; 2]);
        tab.prompted(SITE.into(), 32768, hears());
        let (_, wish) = tab.first().expect("notifications are put to the person");
        assert_eq!(wish.uses.said(Tongue::ENGLISH).as_str(), "notifications");
    }

    const NETWORK: &str = "duck://pond/";
    const PLAN: &str = "duck://pond/files/shared/plan.html";
    const OTHER: &str = "duck://pond/files/shared/other.html";

    #[test]
    fn a_yes_to_a_document_of_a_network_is_that_documents_alone_while_it_is_open() {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = || Heard(heard.clone());
        let page = Asks::new(Yeses::of_the_document());
        let asked_by = |page: &Asks<Heard>| page.first().map(|(_, wish)| wish.asking);
        let of = |address: &str| Some(Asking::Document(address.into()));
        page.loaded(PLAN);
        page.ask(NETWORK.into(), vec![Kind::Microphone], hears());
        assert_eq!(asked_by(&page), of(PLAN));
        answers(&page, Some(true));
        page.ask(NETWORK.into(), vec![Kind::Microphone], hears());
        assert_eq!(*heard.borrow(), [true, true], "asked again and again");
        page.ask(NETWORK.into(), vec![Kind::Screen], hears());
        answers(&page, Some(true));
        page.ask(NETWORK.into(), vec![Kind::Screen], hears());
        assert_eq!(asked_by(&page), of(PLAN), "a screen is asked each time");
        page.loaded(OTHER);
        assert_eq!(*heard.borrow(), [true, true, true, false]);
        page.ask(NETWORK.into(), vec![Kind::Microphone], hears());
        assert_eq!(asked_by(&page), of(OTHER), "another file's yes");
        page.loaded(PLAN);
        page.ask(NETWORK.into(), vec![Kind::Microphone], hears());
        assert_eq!(asked_by(&page), of(PLAN), "left and come back to");
        let beside = Asks::new(Yeses::of_the_document());
        beside.loaded(PLAN);
        beside.ask(NETWORK.into(), vec![Kind::Microphone], hears());
        assert_eq!(asked_by(&beside), of(PLAN), "open in another place");
    }

    #[test]
    fn what_a_document_frames_from_elsewhere_is_refused_with_no_question() {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let page = Asks::new(Yeses::of_the_document());
        page.loaded(PLAN);
        for site in ["", "null", SITE] {
            page.ask(site.into(), vec![Kind::Camera], Heard(heard.clone()));
        }
        assert_eq!(page.first(), None);
        assert_eq!(*heard.borrow(), [false; 3]);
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
        let tab = Rc::new(Asks::new(of_sites()()));
        let prompt = |id: u64| Prompt {
            id,
            asks: Rc::downgrade(&tab),
            heard: heard.clone(),
        };
        tab.ask(SITE.into(), vec![Kind::Camera], prompt(1));
        tab.ask(SITE.into(), vec![Kind::Camera], prompt(2));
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
