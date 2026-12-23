//! What a page asks the person to allow (camera, microphone, screen, location, notifications and
//! the rest CEF asks for), the bar over the page that asks it, and each site's answers, kept in the
//! page's profile.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cef::{
    ImplMediaAccessCallback as _, ImplPermissionPromptCallback as _, MediaAccessCallback,
    PermissionPromptCallback, PermissionRequestResult,
};
use ducktape_locale::{Both, Tongue, Words};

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

    fn said(self) -> Both<&'static str> {
        match self {
            Kind::Camera => Both::new("camera", "카메라"),
            Kind::Microphone => Both::new("microphone", "마이크"),
            Kind::Screen => Both::new("screen", "화면"),
            Kind::Location => Both::new("location", "위치"),
            Kind::Notifications => Both::new("notifications", "알림"),
            Kind::Clipboard => Both::new("clipboard", "클립보드"),
            Kind::Other(_) => Both::new("another permission", "다른 권한"),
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

/// How CEF hears the answer.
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
            (Callback::Prompt(_, callback), false) => callback.cont(PermissionRequestResult::DENY),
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

    fn record(&mut self, site: &str, kinds: &[Kind], allowed: bool) {
        let kept: Vec<Kind> = kinds.iter().copied().filter(|kind| kind.kept()).collect();
        if kept.is_empty() {
            return;
        }
        let answers = self.by_site.entry(site.to_owned()).or_default();
        for kind in kept {
            answers.insert(kind.key(), allowed);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.by_site) {
            let _ = std::fs::write(&self.path, bytes);
        }
    }
}

/// The asks waiting over one page, oldest first, and its profile's answers.
pub(crate) struct Asks<H = Callback> {
    answers: Rc<RefCell<Answers>>,
    waiting: Vec<Ask<H>>,
}

impl<H: Hears> Asks<H> {
    pub(crate) fn new(answers: Rc<RefCell<Answers>>) -> Self {
        Asks {
            answers,
            waiting: Vec::new(),
        }
    }

    pub(crate) fn ask(&mut self, site: String, kinds: Vec<Kind>, hears: H) {
        let decided = self.answers.borrow().decided(&site, &kinds);
        match decided {
            Some(allowed) => hears.hear(allowed),
            None => self.waiting.push(Ask { site, kinds, hears }),
        }
    }

    pub(crate) fn shown(&self, t: Tongue) -> Option<Words> {
        let ask = self.waiting.first()?;
        let words: Vec<&str> = (ask.kinds.iter())
            .map(|kind| kind.said())
            .map(|said| *said.of(t))
            .collect();
        let words = match (words.split_last(), t) {
            (Some((last, [])), _) => (*last).to_owned(),
            (Some((last, rest)), Tongue::English) => format!("{} and {last}", rest.join(", ")),
            (Some(_), Tongue::Korean) => words.join(", "),
            (None, _) => t.says("a permission", "권한").to_string(),
        };
        let site = shown_site(&ask.site);
        Some(t.says(
            format!("{site} asks to use your {words}"),
            format!("{site}에서 {words} 사용을 요청합니다"),
        ))
    }

    pub(crate) fn answer(&mut self, allowed: bool) {
        if self.waiting.is_empty() {
            return;
        }
        let ask = self.waiting.remove(0);
        (self.answers.borrow_mut()).record(&ask.site, &ask.kinds, allowed);
        ask.hears.hear(allowed);
        self.hear_decided();
    }

    fn hear_decided(&mut self) {
        let answers = self.answers.borrow();
        for ask in std::mem::take(&mut self.waiting) {
            match answers.decided(&ask.site, &ask.kinds) {
                Some(allowed) => ask.hears.hear(allowed),
                None => self.waiting.push(ask),
            }
        }
    }

    pub(crate) fn dismissed(&mut self, id: u64) {
        self.waiting.retain(|ask| ask.hears.prompt() != Some(id));
    }

    pub(crate) fn refuse_all(&mut self) {
        for ask in self.waiting.drain(..) {
            ask.hears.hear(false);
        }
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

    #[test]
    fn an_answer_holds_for_every_page_of_the_profile_and_for_what_waits_behind_it() {
        let answers = Rc::new(RefCell::new(unkept()));
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut tab = Asks::new(answers.clone());
        let mut other_tab = Asks::new(answers);
        let site = "https://meet.example";
        tab.ask(site.into(), vec![Kind::Camera], Heard(heard.clone()));
        tab.ask(site.into(), vec![Kind::Camera], Heard(heard.clone()));
        tab.answer(true);
        assert_eq!(*heard.borrow(), [true, true]);
        assert_eq!(tab.shown(Tongue::English), None);
        other_tab.ask(site.into(), vec![Kind::Camera], Heard(heard.clone()));
        assert_eq!(*heard.borrow(), [true, true, true]);
        tab.ask(site.into(), vec![Kind::Screen], Heard(heard.clone()));
        tab.answer(true);
        tab.ask(site.into(), vec![Kind::Screen], Heard(heard.clone()));
        assert_eq!(
            tab.shown(Tongue::Korean)
                .expect("a screen share is asked each time"),
            "meet.example에서 화면 사용을 요청합니다"
        );
    }

    #[test]
    fn a_site_is_decided_only_when_every_kind_asked_was_answered() {
        let mut answers = unkept();
        let site = "https://meet.example";
        answers.record(site, &[Kind::Camera], true);
        assert_eq!(answers.decided(site, &[Kind::Camera]), Some(true));
        assert_eq!(
            answers.decided(site, &[Kind::Camera, Kind::Microphone]),
            None
        );
        answers.record(site, &[Kind::Microphone], false);
        assert_eq!(
            answers.decided(site, &[Kind::Camera, Kind::Microphone]),
            Some(false)
        );
        assert_eq!(
            answers.decided("https://other.example", &[Kind::Camera]),
            None
        );
        answers.record(site, &[Kind::Screen], true);
        assert_eq!(answers.decided(site, &[Kind::Screen]), None);
        assert_eq!(shown_site("https://meet.example/"), "meet.example");
    }
}
