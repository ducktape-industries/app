//! The person's word on notices: this device's settings in the prefs file
//! (banners at all, banners in front, where another network's notice opens)
//! and their [`Permission`] for each view of each network, kept in that
//! network's record; read off disk once and kept, and saved by the settings
//! and permission-bar screens.

#[cfg(any(test, feature = "test-support"))]
use std::cell::RefCell;
use std::collections::BTreeMap;

use super::center::Center;
use crate::backend::{edit_prefs, network_moves, networks_in, read_prefs, save_notices};

pub(super) const NOTIFY_PREF: &str = "desktop_notifications";
pub(super) const FRONT_PREF: &str = "notify_in_front";
pub(super) const OTHER_NETWORK_PREF: &str = "notify_other_network";
pub(super) const PAUSE_PREF: &str = "notify_paused_until";

/// The person's word on one view's notices; no word yet is `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Allow,
    Silent,
    Block,
}

impl Permission {
    pub const ALL: [Self; 3] = [Self::Allow, Self::Silent, Self::Block];

    pub fn word(self) -> &'static str {
        match self {
            Self::Allow => "Allow",
            Self::Silent => "Silent",
            Self::Block => "Block",
        }
    }

    pub fn said(self, t: ducktape_locale::Tongue) -> ducktape_locale::Words {
        match self {
            Self::Allow => t.says("Allow", "허용"),
            Self::Silent => t.says("Silent", "조용히"),
            Self::Block => t.says("Block", "차단"),
        }
    }

    fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.word() == word)
    }
}

/// Where a notice of a network the console does not show opens. [`Settings::other_network`] is the
/// person's default, and a banner's button names the other one ([`super::Click::opened_in`]). Either
/// way, a network with a window of its own already opens there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpensIn {
    /// The console itself, switched to that network.
    #[default]
    ThisWindow,
    /// A console of that network's own, the one in front left as it is.
    NewWindow,
}

impl OpensIn {
    pub const ALL: [Self; 2] = [Self::ThisWindow, Self::NewWindow];

    pub fn word(self) -> &'static str {
        match self {
            Self::ThisWindow => "this_window",
            Self::NewWindow => "new_window",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.word() == word)
    }

    pub fn other(self) -> Self {
        match self {
            Self::ThisWindow => Self::NewWindow,
            Self::NewWindow => Self::ThisWindow,
        }
    }

    /// What every button, menu and setting that opens a network there says.
    pub fn said(self, t: ducktape_locale::Tongue) -> ducktape_locale::Words {
        match self {
            Self::ThisWindow => t.says("Open in this window", "지금 창에서 열기"),
            Self::NewWindow => t.says("Open in a new window", "새 창으로 열기"),
        }
    }
}

/// This device's notification settings, as the prefs file holds them.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Banners at all. Default on: only an explicit `false` turns it off.
    pub banners: bool,
    pub in_front: bool,
    pub other_network: OpensIn,
    /// The words said on each chain's programs, by chain and program: a name
    /// is no proof of the program it names on another network.
    pub views: BTreeMap<String, BTreeMap<String, Permission>>,
    /// The word on a program `views` holds none for: `None` logs its
    /// notices, rings its calls and asks the person (the permission bar); a
    /// device whose OS asks for the whole app answers for them
    /// (`OsFacts::os_asks_notices`): Allow.
    pub unasked: Option<Permission>,
}

#[cfg(not(any(test, feature = "test-support")))]
static KEPT: std::sync::Mutex<Option<(u64, Settings)>> = std::sync::Mutex::new(None);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static KEPT: RefCell<Option<(u64, Settings)>> = const { RefCell::new(None) };
}

fn kept<R>(change: impl FnOnce(&mut Option<(u64, Settings)>) -> R) -> R {
    #[cfg(not(any(test, feature = "test-support")))]
    return change(&mut KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    #[cfg(any(test, feature = "test-support"))]
    KEPT.with(|kept| change(&mut kept.borrow_mut()))
}

impl Settings {
    /// Off the prefs file, and kept for [`Settings::kept`].
    pub fn load() -> Self {
        let asks = crate::contract::os().facts().os_asks_notices;
        let moves = network_moves::count();
        let settings = Self::of(&read_prefs().unwrap_or_default(), asks);
        kept(|kept| *kept = Some((moves, settings.clone())));
        settings
    }

    /// As last read, or off the prefs file the first time and once a
    /// network's record moved: what each post is judged by, without a prefs
    /// read per post.
    pub fn kept() -> Self {
        let moves = network_moves::count();
        kept(|kept| kept.clone())
            .filter(|(read_at, _)| *read_at == moves)
            .map_or_else(Self::load, |(_, settings)| settings)
    }

    /// The word on `program`'s notices on `chain`: the person's, else the one
    /// this device answers with for them.
    pub fn word(&self, chain: &str, program: &str) -> Option<Permission> {
        (self.views.get(chain))
            .and_then(|views| views.get(program).copied())
            .or(self.unasked)
    }

    /// The programs of `chain` the person blocked.
    pub fn blocked(&self, chain: &str) -> Vec<String> {
        (self.views.get(chain).into_iter().flatten())
            .filter(|(_, word)| **word == Permission::Block)
            .map(|(program, _)| program.clone())
            .collect()
    }

    pub(super) fn of(prefs: &serde_json::Value, os_asks: bool) -> Self {
        let views = (networks_in(prefs).into_iter())
            .filter_map(|record| {
                let words = (record.notices.iter())
                    .filter_map(|(program, word)| Some((program.clone(), Permission::of(word)?)));
                Some((record.chain()?, words.collect()))
            })
            .collect();
        Self {
            banners: prefs[NOTIFY_PREF].as_bool().unwrap_or(true),
            in_front: match prefs.get(FRONT_PREF) {
                Some(choice) => choice == "show",
                None => prefs.is_object() && !os_asks,
            },
            other_network: (prefs[OTHER_NETWORK_PREF].as_str())
                .and_then(OpensIn::of)
                .unwrap_or_default(),
            views,
            unasked: os_asks.then_some(Permission::Allow),
        }
    }
}

fn edit(change: impl Fn(&mut serde_json::Value) + Send + Sync + 'static) {
    edit_prefs(change);
    kept(|kept| *kept = None);
}

pub fn save_banners(on: bool) {
    edit(move |prefs| prefs[NOTIFY_PREF] = serde_json::json!(on));
}

pub(super) fn saved_pause() -> u64 {
    read_prefs().unwrap_or_default()[PAUSE_PREF]
        .as_u64()
        .unwrap_or(0)
}

pub(super) fn save_pause(until: u64) {
    edit(move |prefs| prefs[PAUSE_PREF] = serde_json::json!(until));
}

pub fn save_in_front(show: bool) {
    edit(move |prefs| prefs[FRONT_PREF] = serde_json::json!(if show { "show" } else { "hide" }));
}

pub fn save_other_network(opens_in: OpensIn) {
    edit(move |prefs| prefs[OTHER_NETWORK_PREF] = serde_json::json!(opens_in.word()));
}

/// The person answered a view of `chain`: its bar goes, and the word is
/// kept for that network alone. A program blocked has no notifier running,
/// and one let through again has its own started (`runtime::notifier`).
pub fn set_permission(center: &mut Center, chain: &str, program: &str, permission: Permission) {
    let named = program.to_owned();
    save_notices(chain, move |words| {
        words.insert(named.clone(), permission.word().to_owned());
    });
    center.asking.remove(&asked(chain, program));
    crate::runtime::notifier::permission_moved(chain, program, permission);
}

/// A program and the chain it runs on, as the centre remembers which of them ask.
pub(super) fn asked(chain: &str, program: &str) -> (String, String) {
    (chain.to_owned(), program.to_owned())
}

/// `chain` renamed programs: each new name takes its old one's word there.
pub fn carry_permissions(chain: &str, renames: &[(String, String)]) {
    let renames = renames.to_vec();
    save_notices(chain, move |words| carried(words, &renames));
}

pub(super) fn carried(views: &mut BTreeMap<String, String>, renames: &[(String, String)]) {
    for (from, to) in renames.iter().rev() {
        let word = views.get(from).cloned();
        let unsaid = !views.contains_key(to);
        if let Some(word) = word.filter(|_| unsaid) {
            views.insert(to.clone(), word);
        }
    }
}

/// "Not now": the bar goes for this run; the view's notices stay logged
/// silently and its calls still ring, and the bar asks again next launch.
pub fn not_now(center: &mut Center, chain: &str, program: &str) {
    let asked = asked(chain, program);
    center.asking.remove(&asked);
    center.not_now.insert(asked);
}
