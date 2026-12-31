//! The camera and microphone grants the person gave the views the network sends: asked the first
//! time a view needs one, kept on this device by network and program until taken back in Settings.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, OnceLock};

use futures::future::{Either, select};
use tokio::sync::watch;

use super::consent;
use crate::backend::{edit_prefs, read_prefs};
use crate::locale::{InEach, Phrase, Words};

const PREF: &str = "view_devices";

pub fn not_allowed(device: Device) -> Phrase {
    match device {
        Device::Camera => crate::sentences::you_did_not_allow_camera,
        Device::Microphone => crate::sentences::you_did_not_allow_microphone,
    }
}

pub fn taken_back(device: Device) -> Phrase {
    match device {
        Device::Camera => crate::sentences::you_took_camera_back_in,
        Device::Microphone => crate::sentences::you_took_microphone_back_in,
    }
}

/// A device of the person's that a view may need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Device {
    /// Any camera.
    Camera,
    /// Any microphone.
    Microphone,
}

impl Device {
    const ALL: [Self; 2] = [Self::Camera, Self::Microphone];

    pub fn said(self) -> Phrase {
        match self {
            Self::Camera => crate::sentences::camera_in_text,
            Self::Microphone => crate::sentences::microphone_in_text,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
        }
    }

    fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|device| device.word() == word)
    }
}

/// The view a grant is for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Grantee {
    pub chain: String,
    pub program: String,
}

impl Grantee {
    /// The view as a person reads its program's name.
    pub fn screen(&self) -> String {
        super::name_as_read(&self.program)
    }

    /// Its network's name, without the salt that tells it from a namesake.
    pub fn network(&self) -> &str {
        self.chain
            .rsplit_once('#')
            .map_or(self.chain.as_str(), |(network, _)| network)
    }
}

/// A view the person let use devices of theirs, and which.
pub type Allowed = (Grantee, BTreeSet<Device>);

pub fn allowed_on(allowed: &[Allowed], chain: &str) -> Vec<Allowed> {
    let here = allowed.iter().filter(|(view, _)| view.chain == chain);
    here.cloned().collect()
}

/// The devices as a list of them is titled.
pub fn titled(devices: &BTreeSet<Device>) -> Phrase {
    let has = |device| devices.contains(&device);
    match (has(Device::Camera), has(Device::Microphone)) {
        (true, false) => crate::sentences::camera,
        (false, true) => crate::sentences::microphone,
        (true, true) | (false, false) => crate::sentences::camera_and_microphone,
    }
}

type Kept = BTreeMap<Grantee, BTreeSet<Device>>;

/// Every grant this device holds, and the word that they moved.
#[derive(Default)]
pub struct Grants {
    kept: Mutex<Option<Kept>>,
    moved: watch::Sender<()>,
}

#[cfg(not(any(test, feature = "test-support")))]
pub fn grants() -> &'static Grants {
    static GRANTS: OnceLock<Grants> = OnceLock::new();
    GRANTS.get_or_init(Grants::default)
}

#[cfg(any(test, feature = "test-support"))]
pub fn grants() -> &'static Grants {
    thread_local! {
        static GRANTS: OnceLock<&'static Grants> = const { OnceLock::new() };
    }
    GRANTS.with(|grants| *grants.get_or_init(|| Box::leak(Box::default())))
}

fn read(prefs: &serde_json::Value) -> Kept {
    let networks = prefs[PREF].as_object().into_iter().flatten();
    networks
        .flat_map(|(chain, programs)| {
            let programs = programs.as_object().into_iter().flatten();
            programs.map(move |(program, words)| {
                let words = words.as_array().into_iter().flatten();
                let devices = words.filter_map(|word| Device::of(word.as_str()?));
                let view = Grantee {
                    chain: chain.clone(),
                    program: program.clone(),
                };
                (view, devices.collect())
            })
        })
        .collect()
}

fn write(kept: &Kept) -> serde_json::Value {
    let mut networks = serde_json::json!({});
    for (view, devices) in kept {
        let words: Vec<&str> = devices.iter().map(|device| device.word()).collect();
        networks[&view.chain][&view.program] = serde_json::json!(words);
    }
    networks
}

impl Grants {
    fn kept(&self) -> MutexGuard<'_, Option<Kept>> {
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if kept.is_none() {
            *kept = Some(read(&read_prefs().unwrap_or_default()));
        }
        kept
    }

    fn change(&self, change: impl Fn(&mut Kept) + Send + Sync + 'static) {
        change(self.kept().get_or_insert_default());
        edit_prefs(move |prefs| {
            let mut kept = read(prefs);
            change(&mut kept);
            prefs[PREF] = write(&kept);
        });
        self.moved.send_replace(());
    }

    fn holds(&self, view: &Grantee, devices: &BTreeSet<Device>) -> bool {
        let kept = self.kept();
        let held = kept.as_ref().and_then(|kept| kept.get(view));
        held.is_some_and(|held| devices.is_subset(held))
    }

    pub fn allow(&self, view: &Grantee, devices: &BTreeSet<Device>) {
        let (view, devices) = (view.clone(), devices.clone());
        self.change(move |kept| kept.entry(view.clone()).or_default().extend(&devices));
    }

    pub fn remove(&self, view: &Grantee) {
        let view = view.clone();
        self.change(move |kept| {
            kept.remove(&view);
        });
    }

    pub fn listed(&self) -> Vec<Allowed> {
        let kept = self.kept().clone().unwrap_or_default();
        kept.into_iter().collect()
    }

    pub fn moved(&self) -> watch::Receiver<()> {
        self.moved.subscribe()
    }
}

/// A running view as it asks: who it is, and the queue its asks join.
#[derive(Clone)]
pub struct Asker {
    view: Grantee,
    program: &'static str,
    instance: u64,
    waiting: &'static consent::Queue,
    grants: &'static Grants,
}

impl Asker {
    pub fn new(chain: &str, program: &'static str, instance: u64) -> Self {
        Self {
            view: Grantee {
                chain: chain.to_owned(),
                program: program.to_owned(),
            },
            program,
            instance,
            waiting: consent::waiting(),
            grants: grants(),
        }
    }

    pub fn view(&self) -> &Grantee {
        &self.view
    }

    pub fn allows(&self, device: Device) -> bool {
        self.grants.holds(&self.view, &BTreeSet::from([device]))
    }

    pub fn moved(&self) -> watch::Receiver<()> {
        self.grants.moved()
    }

    /// One whole display, on a system without a picker. This answer is never kept.
    pub async fn ask_screen(&self, sound: bool) -> bool {
        let words = consent::sharing(&self.view, sound);
        let mut told = consent::queue_device_in(self.waiting, self.program, self.instance, words);
        consent::moved();
        told.answer().await == Some(true)
    }

    pub async fn ask_for_site(
        &self,
        site: &str,
        uses: &InEach<Words>,
        shows_the_screen: bool,
    ) -> Option<bool> {
        self.put(consent::for_site(&self.view, site, uses, shows_the_screen))
            .await
    }

    pub async fn ask_for_document(
        &self,
        address: &str,
        uses: &InEach<Words>,
        shows_the_screen: bool,
    ) -> Option<bool> {
        self.put(consent::for_document(
            &self.view,
            address,
            uses,
            shows_the_screen,
        ))
        .await
    }

    async fn put(&self, words: InEach<consent::Card>) -> Option<bool> {
        let mut told = consent::queue_device_in(self.waiting, self.program, self.instance, words);
        consent::moved();
        told.answer().await
    }

    pub async fn ask(&self, devices: &BTreeSet<Device>) -> bool {
        let moved = self.moved();
        if self.grants.holds(&self.view, devices) {
            return true;
        }
        let words = consent::devices(&self.view, devices);
        let mut told = consent::queue_device_in(self.waiting, self.program, self.instance, words);
        consent::moved();
        let answered = std::pin::pin!(told.answer());
        let elsewhere = std::pin::pin!(self.allowed_elsewhere(devices, moved));
        let allowed = match select(answered, elsewhere).await {
            Either::Left((yes, _)) => yes == Some(true),
            Either::Right(_) => return true,
        };
        if allowed {
            self.grants.allow(&self.view, devices);
        }
        allowed
    }

    async fn allowed_elsewhere(&self, devices: &BTreeSet<Device>, mut moved: watch::Receiver<()>) {
        while moved.changed().await.is_ok() {
            if self.grants.holds(&self.view, devices) {
                return;
            }
        }
        std::future::pending().await
    }

    pub async fn taken_back(&self, device: Device) {
        let mut moved = self.moved();
        while self.allows(device) {
            if moved.changed().await.is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Tongue;
    use consent::names_of;
    use futures::FutureExt as _;

    fn both() -> BTreeSet<Device> {
        BTreeSet::from(Device::ALL)
    }

    #[test]
    fn a_grant_is_one_networks_programs_and_outlives_the_app_until_it_is_removed() {
        let view = Grantee {
            chain: "net#1".into(),
            program: "@ducktape-industries/huddle".into(),
        };
        let elsewhere = Grantee {
            chain: "net#2".into(),
            ..view.clone()
        };
        let microphone = BTreeSet::from([Device::Microphone]);
        let grants = Grants::default();
        assert!(!grants.holds(&view, &microphone));
        grants.allow(&view, &microphone);
        let restarted = Grants::default();
        assert!(restarted.holds(&view, &microphone));
        assert!(!restarted.holds(&view, &both()));
        assert!(!restarted.holds(&elsewhere, &microphone));
        restarted.allow(&view, &BTreeSet::from([Device::Camera]));
        assert_eq!(restarted.listed(), vec![(view.clone(), both())]);
        restarted.remove(&view);
        assert!(Grants::default().listed().is_empty());
    }

    #[test]
    fn an_allow_is_remembered_and_a_refusal_is_asked_again() {
        let asker = Asker::new("net#1", "huddle", 1);
        let answer = |yes: bool| {
            let devices = both();
            let mut asked = std::pin::pin!(asker.ask(&devices));
            assert_eq!(asked.as_mut().now_or_never(), None);
            let (id, words) = consent::front().expect("the person is asked");
            let words = words.said(Tongue::ENGLISH);
            assert_eq!(
                words.head.as_str(),
                "Let Huddle use your camera and microphone?"
            );
            consent::answer(id, yes);
            asked.now_or_never()
        };
        assert_eq!(answer(false), Some(false));
        assert_eq!(answer(true), Some(true));
        assert_eq!(asker.ask(&both()).now_or_never(), Some(true));
        assert!(consent::front().is_none());
    }

    #[test]
    fn what_a_site_wishes_to_use_is_asked_on_a_card_that_goes_with_its_page() {
        let asker = Asker::new("net#1", "huddle", 1);
        let uses = InEach::made(|t| names_of(&[Device::Camera].into(), t));
        let mut asked = Box::pin(asker.ask_for_site("meet.example", &uses, false));
        assert_eq!(asked.as_mut().now_or_never(), None);
        let (id, words) = consent::front().expect("the person is asked");
        let words = words.said(Tongue::ENGLISH);
        assert_eq!(words.head.as_str(), "Let meet.example use your camera?");
        assert!(words.body.as_str().contains("open in Huddle"));
        consent::answer(id, false);
        assert_eq!(asked.now_or_never(), Some(Some(false)));
        assert!(!asker.allows(Device::Camera), "the view's own is its own");
        let mut asked = Box::pin(asker.ask_for_site("meet.example", &uses, true));
        assert_eq!(asked.as_mut().now_or_never(), None);
        let (_, words) = consent::front().expect("the person is asked");
        let words = words.said(Tongue::ENGLISH);
        assert!(words.body.as_str().contains("everything on your screen"));
        drop(asked);
        assert!(consent::front().is_none(), "its page is gone");
    }

    #[test]
    fn a_document_is_named_by_where_it_was_loaded_from_and_its_yes_is_said_to_end_with_it() {
        let asker = Asker::new("net#1", "huddle", 1);
        let uses = InEach::made(|t| names_of(&[Device::Camera].into(), t));
        let address = "duck://pond-1a2b3c4d/@ducktape-industries/files/shared/%ED%9A%8C%EC%9D%98.html?v=2#top";
        let mut asked = Box::pin(asker.ask_for_document(address, &uses, false));
        assert_eq!(asked.as_mut().now_or_never(), None);
        let (id, words) = consent::front().expect("the person is asked");
        let said = words.said(Tongue::ENGLISH);
        assert_eq!(said.head.as_str(), "Let this page use your camera?");
        assert!(said.body.as_str().contains("for this page alone"));
        let page = said.facts.first().expect("the page is named");
        assert_eq!(
            page.value.as_str(),
            "duck://pond-1a2b3c4d/@ducktape-industries/files/shared/회의.html"
        );
        let said = words.said(Tongue::brought("ko"));
        assert_eq!(
            said.head.as_str(),
            "이 페이지에서 카메라 사용을 허용할까요?"
        );
        consent::answer(id, true);
        assert_eq!(asked.now_or_never(), Some(Some(true)));
        assert!(!asker.allows(Device::Camera), "the view's own is its own");
        let mut asked = Box::pin(asker.ask_for_document(address, &uses, true));
        assert_eq!(asked.as_mut().now_or_never(), None);
        let (_, words) = consent::front().expect("the person is asked");
        let said = words.said(Tongue::ENGLISH);
        assert!(said.body.as_str().contains("everything on your screen"));
    }

    #[test]
    fn an_ask_waits_behind_the_card_its_view_already_has_up() {
        let asker = Asker::new("net#1", "huddle", 1);
        let op = consent::queue("huddle", 1, InEach::default()).expect("the op's card is up");
        let devices = both();
        let mut asked = std::pin::pin!(asker.ask(&devices));
        assert_eq!(asked.as_mut().now_or_never(), None);
        let (id, _) = consent::front().expect("the op is asked first");
        assert!(consent::answer(id, false), "the device's card is behind it");
        drop(op);
        assert_eq!(
            asked.as_mut().now_or_never(),
            None,
            "no word on the device yet"
        );
        let (id, _) = consent::front().expect("the device's turn");
        assert!(consent::queue("huddle", 1, InEach::default()).is_some());
        consent::answer(id, true);
        assert_eq!(asked.now_or_never(), Some(true));
    }

    #[test]
    fn an_allow_given_in_one_window_answers_the_same_views_ask_in_another() {
        let (first, second) = (
            Asker::new("net#1", "huddle", 1),
            Asker::new("net#1", "huddle", 2),
        );
        let devices = both();
        let mut asked = Box::pin(second.ask(&devices));
        assert_eq!(asked.as_mut().now_or_never(), None);
        first.grants.allow(first.view(), &devices);
        assert_eq!(asked.as_mut().now_or_never(), Some(true));
        drop(asked);
        assert!(consent::front().is_none(), "its card is withdrawn");
        let mut taken = std::pin::pin!(second.taken_back(Device::Camera));
        assert_eq!(taken.as_mut().now_or_never(), None);
        first.grants.remove(first.view());
        assert_eq!(taken.now_or_never(), Some(()));
    }
}
