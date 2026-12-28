//! The keys of shortcuts, so that no press is ever two of them (`Settled`), and the shortcuts views
//! hear for themselves (`Heard`): the acts they share, and each program's own. The app's page lists
//! them and keeps what the person picks (`Chosen`), and each view is told its own by the one rule.
use ducktape_locale::Phrase;
use std::collections::BTreeMap;
use view_wire::gpui::{Keystroke, OperatingSystem};
use view_wire::shortcuts::{Act, Declared, Keyed, Which, is_the_press, read};

pub fn written(key: &Keystroke, command: bool) -> String {
    key.unparse(match command {
        true => OperatingSystem::Mac,
        false => OperatingSystem::Linux,
    })
}

#[cfg(feature = "ui")]
pub fn pressed(press: &gpui_kit::Keystroke) -> Keystroke {
    crate::render::gpui_of::view::keystroke(press)
}

/// What a key does, told apart from whatever else keys do.
pub trait Shortcut: Clone + PartialEq {
    type Key: Clone + PartialEq;

    fn meets(&self, key: &Self::Key, other: &Self, its: &Self::Key) -> bool;

    fn stands(&self) -> usize;
}

/// The keys one shortcut came with, those it would have were none another's, and those it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Own<K> {
    pub given: Vec<K>,
    pub wanted: Vec<K>,
    pub keys: Vec<K>,
    pub is_chosen: bool,
}

/// One of those that have keys another would take, and what it is left with without them.
#[derive(Clone, Debug, PartialEq)]
pub struct Holder<S: Shortcut> {
    pub one: S,
    pub has: Vec<S::Key>,
    pub left: Vec<S::Key>,
}

/// Each shortcut whose keys change, with what is to be kept of them: nothing for those it came with.
pub type Picks<S> = Vec<(S, Option<Vec<<S as Shortcut>::Key>>)>;

/// The keys in force. Of two that would have one key, the one that `stands` first has it, then the
/// one it was chosen for, then the first in this order, which is the same on every computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Settled<S: Shortcut> {
    rows: Vec<(S, Own<S::Key>)>,
}

impl<S: Shortcut> Settled<S> {
    pub fn of(asked: impl IntoIterator<Item = (S, Vec<S::Key>, Option<Vec<S::Key>>)>) -> Self {
        let asked = asked.into_iter().map(|(one, given, chosen)| {
            let is_chosen = chosen.is_some();
            let wanted = chosen.unwrap_or_else(|| given.clone());
            let own = Own {
                given,
                wanted,
                keys: Vec::new(),
                is_chosen,
            };
            (one, own)
        });
        let mut rows: Vec<(S, Own<S::Key>)> = asked.collect();
        let mut turns: Vec<usize> = (0..rows.len()).collect();
        turns.sort_by_key(|&at| (rows[at].0.stands(), !rows[at].1.is_chosen));
        let mut taken: Vec<(usize, S::Key)> = Vec::new();
        for at in turns {
            let (one, own) = &rows[at];
            let is_free = |key: &&S::Key| {
                let mut taken = taken.iter();
                !taken.any(|(by, its)| one.meets(key, &rows[*by].0, its))
            };
            let keys: Vec<S::Key> = own.wanted.iter().filter(is_free).cloned().collect();
            taken.extend(keys.iter().map(|key| (at, key.clone())));
            rows[at].1.keys = keys;
        }
        Self { rows }
    }

    pub fn rows(&self) -> impl Iterator<Item = (&S, &Own<S::Key>)> {
        self.rows.iter().map(|(one, own)| (one, own))
    }

    pub fn own(&self, one: &S) -> Option<&Own<S::Key>> {
        let own = self.rows.iter().find(|(own, _)| own == one);
        own.map(|(_, own)| own)
    }

    pub fn keys(&self, one: &S) -> &[S::Key] {
        self.own(one).map(|own| &*own.keys).unwrap_or_default()
    }

    pub fn every_key(&self) -> impl Iterator<Item = (&S, &S::Key)> {
        let rows = self.rows.iter();
        rows.flat_map(|(one, own)| own.keys.iter().map(move |key| (one, key)))
    }

    pub fn holders(&self, one: &S, keys: &[S::Key]) -> Vec<Holder<S>> {
        let others = self.rows.iter().filter(|(other, _)| other != one);
        let parted = others.map(|(other, own)| {
            let is_met = |its: &S::Key| keys.iter().any(|key| one.meets(key, other, its));
            let (has, left) = own.keys.iter().cloned().partition(is_met);
            Holder {
                one: other.clone(),
                has,
                left,
            }
        });
        parted.filter(|holder| !holder.has.is_empty()).collect()
    }

    pub fn pick(&self, one: &S, keys: Option<Vec<S::Key>>) -> Picks<S> {
        let given = self.own(one).map(|own| &*own.given).unwrap_or_default();
        let keys = keys.filter(|keys| keys != given);
        let takes = keys.as_deref().unwrap_or(given);
        let left = self.rows.iter().filter_map(|(other, own)| {
            let is_met = |its: &S::Key| takes.iter().any(|key| one.meets(key, other, its));
            let has_it_first = own.is_chosen | (other.stands() < one.stands());
            let loses = has_it_first & (other != one) & own.wanted.iter().any(is_met);
            loses.then(|| {
                let kept = own.wanted.iter().filter(|key| !is_met(key)).cloned();
                (other.clone(), Some(kept.collect()))
            })
        });
        let left = left.collect::<Picks<S>>();
        [(one.clone(), keys)].into_iter().chain(left).collect()
    }
}

/// What the view of one program hears for itself, as its manifest says.
#[derive(Clone, Debug, PartialEq)]
pub struct Hears {
    pub program: &'static str,
    pub name: Phrase,
    pub shortcuts: Vec<Declared>,
}

/// One shortcut views hear: an act they share, or `program`'s own, heard `beside` its view's acts.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub program: Option<String>,
    pub says: Declared,
    beside: Vec<Act>,
}

impl Heard {
    pub fn act(act: Act) -> Self {
        Self {
            program: None,
            says: Declared::of_act(act),
            beside: Vec::new(),
        }
    }

    pub fn acts() -> impl Iterator<Item = Self> {
        Act::ALL.into_iter().map(Self::act)
    }

    pub fn own_of(program: &str, shortcuts: &[Declared]) -> impl Iterator<Item = Self> {
        let acts = shortcuts.iter().filter_map(|one| match one.which {
            Which::Act(act) => Some(act),
            Which::Own(_) => None,
        });
        let beside: Vec<Act> = acts.collect();
        let own = shortcuts
            .iter()
            .filter(|one| matches!(one.which, Which::Own(_)));
        own.map(move |says| Self {
            program: Some(program.to_owned()),
            says: says.clone(),
            beside: beside.clone(),
        })
    }

    pub fn word(&self) -> String {
        let program = self.program.as_deref().unwrap_or_default();
        match &self.says.which {
            Which::Act(act) => act.as_str().to_owned(),
            Which::Own(id) => format!("{program}/{id}"),
        }
    }

    pub fn is_heard_beside(&self, other: &Self) -> bool {
        let in_one_view = match (&self.says.which, &other.says.which) {
            (Which::Act(_), Which::Act(_)) => true,
            (Which::Act(act), Which::Own(_)) => other.beside.contains(act),
            (Which::Own(_), Which::Act(act)) => self.beside.contains(act),
            (Which::Own(_), Which::Own(_)) => self.program == other.program,
        };
        in_one_view & self.says.meets(&other.says)
    }
}

impl Shortcut for Heard {
    type Key = Keystroke;

    fn meets(&self, key: &Keystroke, other: &Self, its: &Keystroke) -> bool {
        is_the_press(key, its) & self.is_heard_beside(other)
    }

    fn stands(&self) -> usize {
        match self.says.which {
            Which::Act(_) => 0,
            Which::Own(_) => 1,
        }
    }
}

/// What the person chose on this kind of keyboard, by each shortcut's `word`, and whether people
/// read its keys as a Mac's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    pub keys: BTreeMap<String, Vec<String>>,
    pub mac: bool,
}

#[cfg(feature = "ui")]
impl gpui_kit::Global for Chosen {}

impl Chosen {
    pub fn keys_of(&self, heard: &Heard, command: bool) -> Option<Vec<Keystroke>> {
        let keys = self.keys.get(&heard.word())?;
        Some(keys.iter().filter_map(|key| read(key, command)).collect())
    }

    pub(crate) fn in_force(
        &self,
        program: &str,
        shortcuts: &[Declared],
        command: bool,
    ) -> Vec<Keyed> {
        if shortcuts.is_empty() {
            return Vec::new();
        }
        let every = Heard::acts().chain(Heard::own_of(program, shortcuts));
        let settled = Settled::of(every.map(|heard| {
            let chosen = self.keys_of(&heard, command);
            let given = heard.says.comes_with(command);
            (heard, given, chosen)
        }));
        let said = settled.rows().filter(|(heard, _)| {
            let mut shortcuts = shortcuts.iter();
            shortcuts.any(|one| one.which == heard.says.which)
        });
        said.map(|(heard, own)| Keyed {
            which: heard.says.which.clone(),
            keys: own.keys.iter().map(|key| written(key, command)).collect(),
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(id: &str, key: &str, typing: Option<bool>) -> Declared {
        Declared {
            which: Which::Own(id.to_owned()),
            names: vec![("en".to_owned(), id.to_owned())],
            part: None,
            keys: vec![key.to_owned()],
            mac: None,
            typing,
        }
    }

    fn page() -> Vec<Declared> {
        vec![
            Declared::of_act(Act::Bold),
            Declared::of_act(Act::Code),
            own("link", "secondary-k", Some(true)),
            own("save", "secondary-s", None),
        ]
    }

    fn chosen(keys: &[(&str, &[&str])]) -> Chosen {
        let keys = keys.iter().map(|(word, keys)| {
            let keys = keys.iter().map(|key| (*key).to_owned()).collect();
            ((*word).to_owned(), keys)
        });
        Chosen {
            keys: keys.collect(),
            mac: false,
        }
    }

    fn told(chosen: &Chosen, command: bool) -> Vec<String> {
        let told = chosen.in_force("page", &page(), command);
        let said = told.iter().map(|one| match &one.which {
            Which::Act(act) => format!("{} {}", act.as_str(), one.keys.join(" ")),
            Which::Own(id) => format!("{id} {}", one.keys.join(" ")),
        });
        said.collect()
    }

    fn table(chosen: &Chosen) -> Settled<Heard> {
        let page = page();
        let every = Heard::acts().chain(Heard::own_of("page", &page));
        Settled::of(every.map(|heard| {
            let keys = chosen.keys_of(&heard, false);
            let given = heard.says.comes_with(false);
            (heard, given, keys)
        }))
    }

    fn named(word: &str) -> Heard {
        let page = page();
        let mut every = Heard::acts().chain(Heard::own_of("page", &page));
        every.find(|heard| heard.word() == word).unwrap()
    }

    fn whose(holders: &[Holder<Heard>]) -> Vec<String> {
        holders.iter().map(|holder| holder.one.word()).collect()
    }

    fn kept(picks: Picks<Heard>) -> Vec<(String, Option<Vec<String>>)> {
        let said = |key: &Keystroke| written(key, false);
        let picks = picks.into_iter().map(|(heard, keys)| {
            let keys = keys.map(|keys| keys.iter().map(said).collect());
            (heard.word(), keys)
        });
        picks.collect()
    }

    #[test]
    fn a_view_is_told_the_keys_of_what_it_says_and_nothing_else() {
        let as_they_come = Chosen::default();
        assert_eq!(
            told(&as_they_come, false),
            ["bold ctrl-b", "code ctrl-e", "link ctrl-k", "save ctrl-s"]
        );
        assert_eq!(
            told(&as_they_come, true),
            ["bold cmd-b", "code cmd-e", "link cmd-k", "save cmd-s"]
        );
        let says_none = as_they_come.in_force("page", &[], false);
        assert_eq!(says_none, []);
        let changed = chosen(&[
            ("bold", &["f9"]),
            ("page/link", &[]),
            ("other/save", &["f8"]),
        ]);
        assert_eq!(
            told(&changed, false),
            ["bold f9", "code ctrl-e", "link ", "save ctrl-s"]
        );
    }

    #[test]
    fn an_acts_key_is_the_acts_in_every_view_and_never_two_shortcuts() {
        let clash = chosen(&[("page/save", &["ctrl-b"]), ("page/link", &["ctrl-i"])]);
        assert_eq!(
            told(&clash, false),
            ["bold ctrl-b", "code ctrl-e", "link ctrl-i", "save "],
            "bold is heard beside save, and italic is not one of this view's"
        );
    }

    #[test]
    fn a_views_own_takes_an_acts_key_only_as_the_act_lets_go_of_it() {
        let key = read("ctrl-b", false).unwrap();
        let save = named("page/save");
        let held = table(&Chosen::default());
        let by = held.holders(&save, std::slice::from_ref(&key));
        assert_eq!(whose(&by), ["bold"]);
        let picks = kept(held.pick(&save, Some(vec![key])));
        assert_eq!(
            picks,
            [
                ("page/save".to_owned(), Some(vec!["ctrl-b".to_owned()])),
                ("bold".to_owned(), Some(vec![])),
            ]
        );
        let moved = chosen(&[("page/save", &["ctrl-b"]), ("bold", &[])]);
        assert_eq!(
            told(&moved, false),
            ["bold ", "code ctrl-e", "link ctrl-k", "save ctrl-b"]
        );
        let back = table(&moved).pick(&named("bold"), None);
        assert_eq!(
            kept(back),
            [
                ("bold".to_owned(), None),
                ("page/save".to_owned(), Some(vec![])),
            ]
        );
    }

    #[test]
    fn an_act_takes_a_key_from_every_program_that_has_it() {
        let page = page();
        let own = ["page", "other"].map(|program| Heard::own_of(program, &page));
        let every = Heard::acts().chain(own.into_iter().flatten());
        let held = Settled::of(every.map(|heard| {
            let given = heard.says.comes_with(false);
            (heard, given, None)
        }));
        let keys = ["ctrl-k", "ctrl-j"].map(|key| read(key, false).unwrap());
        let by = held.holders(&named("bold"), &keys);
        assert_eq!(whose(&by), ["page/link", "other/link"]);
        for holder in by {
            assert_eq!((holder.has, holder.left), (vec![keys[0].clone()], vec![]));
        }
    }

    #[test]
    fn no_two_programs_shortcuts_meet() {
        let key = read("ctrl-k", false).unwrap();
        let link = named("page/link");
        let theirs = Heard::own_of("other", &page()).next().unwrap();
        assert!(link.meets(&key, &link, &key));
        assert!(!link.meets(&key, &theirs, &key));
    }
}
