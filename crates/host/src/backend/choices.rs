//! What the person chose about the app itself and finds on each of their devices: its language, its
//! colours, the view that lays Spotlight out and the keys of each shortcut they changed, each a key
//! of `prefs.json` beside how many choices of it came before (`chosen`). The sidebar's view carries
//! them (`slot.choices`); of two, the later stands (`Choice::is_later_than`). Each shortcut is a
//! choice of its own, so two changed apart on two devices both stand, and one names the kind of
//! keyboard it is for (`shortcut/linux/search`), so every device keeps those of the others too.
use std::collections::BTreeMap;

use serde_json::Value;
use view_wire::methods::{Choice, Choices};

use super::prefs::{edit_prefs, read_prefs};
use crate::disk::Landing;

const LANGUAGE: &str = "language";
const LOOK: &str = "look";
const SPOTLIGHT: &str = "spotlight";
const SHORTCUT: &str = "shortcut/";
const CHOSEN: &str = "chosen";

/// The keys of every shortcut the person changed, by its name after [`SHORTCUT`]; one with none is
/// heard by no key.
pub type Shortcuts = BTreeMap<String, Vec<String>>;

#[derive(Clone, Debug, PartialEq)]
pub enum Chosen {
    Language(Option<String>),
    Look(design::Look),
    /// A network's view, or the app's own.
    Spotlight(Option<SpotlightFrom>),
    /// The keys of one shortcut, or those it came with.
    Shortcut(String, Option<Vec<String>>),
}

/// The network a picked Spotlight is from, by its chain and by the name the person knew it by as
/// they picked, and its program there.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SpotlightFrom {
    pub chain: String,
    pub network: String,
    pub program: String,
}

impl Chosen {
    fn read(name: &str, value: &Value) -> Option<Self> {
        if let Some(shortcut) = name.strip_prefix(SHORTCUT) {
            let keys = serde_json::from_value(value.clone()).ok()?;
            return Some(Self::Shortcut(shortcut.to_owned(), keys));
        }
        match (name, value) {
            (LANGUAGE, Value::Null) => Some(Self::Language(None)),
            (LANGUAGE, Value::String(tag)) => Some(Self::Language(Some(tag.clone()))),
            (LOOK, Value::Null) => Some(Self::Look(design::Look::default())),
            (LOOK, Value::Object(keys)) => {
                let pairs = keys
                    .iter()
                    .filter_map(|(name, key)| Some((name.as_str(), key.as_str()?)));
                Some(Self::Look(design::Look::from_pairs(pairs)))
            }
            (SPOTLIGHT, Value::Null) => Some(Self::Spotlight(None)),
            (SPOTLIGHT, from) => Some(Self::Spotlight(Some(
                serde_json::from_value(from.clone()).ok()?,
            ))),
            _ => None,
        }
    }

    pub fn of(choice: &Choice) -> Option<Self> {
        Self::read(&choice.name, &serde_json::from_str(&choice.value).ok()?)
    }

    fn name(&self) -> String {
        match self {
            Self::Language(_) => LANGUAGE.to_owned(),
            Self::Look(_) => LOOK.to_owned(),
            Self::Spotlight(_) => SPOTLIGHT.to_owned(),
            Self::Shortcut(shortcut, _) => format!("{SHORTCUT}{shortcut}"),
        }
    }

    fn value(&self) -> Value {
        match self {
            Self::Language(tag) => serde_json::json!(tag),
            Self::Look(look) if *look == design::Look::default() => Value::Null,
            Self::Look(look) => {
                let pairs = look.pairs().into_iter();
                let keys = pairs.map(|(name, key)| (name.to_owned(), serde_json::json!(key)));
                Value::Object(keys.collect())
            }
            Self::Spotlight(from) => serde_json::json!(from),
            Self::Shortcut(_, keys) => serde_json::json!(keys),
        }
    }

    pub fn after(&self, standing: &Choices) -> Option<Choice> {
        let (name, value) = (self.name(), self.value());
        let own = of(standing, &name);
        let stands = own.map_or(value.is_null(), |own| Self::of(own).as_ref() == Some(self));
        (!stands).then(|| Choice {
            name,
            number: own.map_or(0, |own| own.number).saturating_add(1),
            value: value.to_string(),
        })
    }
}

fn of<'a>(choices: &'a Choices, name: &str) -> Option<&'a Choice> {
    choices.choices.iter().find(|own| own.name == name)
}

pub fn put(choices: &mut Choices, choice: &Choice) -> bool {
    match (choices.choices.iter_mut()).find(|own| own.name == choice.name) {
        Some(own) if !choice.is_later_than(own) => return false,
        Some(own) => own.clone_from(choice),
        None => choices.choices.push(choice.clone()),
    }
    true
}

fn kept_in(prefs: &Value, name: &str) -> Option<Choice> {
    let (value, number) = (&prefs[name], prefs[CHOSEN][name].as_u64());
    let is_chosen = number.is_some() || !value.is_null();
    is_chosen.then(|| Choice {
        name: name.to_owned(),
        number: number.unwrap_or_default(),
        value: value.to_string(),
    })
}

fn choices_in(prefs: &Value) -> Choices {
    let counted = prefs[CHOSEN].as_object().into_iter().flatten();
    let shortcuts = counted
        .map(|(name, _)| name.as_str())
        .filter(|name| name.starts_with(SHORTCUT));
    let names = [LANGUAGE, LOOK, SPOTLIGHT].into_iter().chain(shortcuts);
    Choices {
        choices: names.filter_map(|name| kept_in(prefs, name)).collect(),
    }
}

pub fn load_choices() -> Choices {
    choices_in(&read_prefs().unwrap_or_default())
}

pub fn save_choice(choice: Choice) -> Landing {
    edit_prefs(move |prefs| {
        let Ok(value) = serde_json::from_str::<Value>(&choice.value) else {
            return;
        };
        if !put(&mut choices_in(prefs), &choice) {
            return;
        }
        prefs[CHOSEN][&choice.name] = choice.number.into();
        match (value.is_null(), prefs.as_object_mut()) {
            (true, Some(prefs)) => _ = prefs.remove(&choice.name),
            _ => prefs[&choice.name] = value,
        }
    })
}

pub fn language_of(choices: &Choices) -> Option<String> {
    match Chosen::of(of(choices, LANGUAGE)?)? {
        Chosen::Language(tag) => tag,
        _ => None,
    }
}

pub fn look_of(choices: &Choices) -> design::Look {
    match of(choices, LOOK).and_then(Chosen::of) {
        Some(Chosen::Look(look)) => look,
        _ => design::Look::default(),
    }
}

pub fn spotlight_of(choices: &Choices) -> Option<SpotlightFrom> {
    match Chosen::of(of(choices, SPOTLIGHT)?)? {
        Chosen::Spotlight(from) => from,
        _ => None,
    }
}

pub fn shortcuts_of(choices: &Choices) -> Shortcuts {
    let chosen = choices.choices.iter().filter_map(Chosen::of);
    let keys = chosen.filter_map(|chosen| match chosen {
        Chosen::Shortcut(shortcut, keys) => Some((shortcut, keys?)),
        _ => None,
    });
    keys.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use design::look::{Accent, Preset};

    fn paper() -> design::Look {
        design::Look {
            preset: Preset::Paper,
            accent: Accent::Blue,
            ..design::Look::default()
        }
    }

    fn chooses(chosen: Chosen) {
        let choice = chosen.after(&load_choices()).expect("a new choice");
        assert!(save_choice(choice).stands());
    }

    fn numbers() -> Vec<(String, u64)> {
        let choices = load_choices().choices.into_iter();
        choices.map(|own| (own.name, own.number)).collect()
    }

    #[test]
    fn a_choice_reads_back_as_made_and_the_original_is_no_key_but_still_a_choice() {
        assert_eq!(load_choices(), Choices::default());
        assert_eq!(look_of(&load_choices()), design::Look::default());
        chooses(Chosen::Look(paper()));
        assert_eq!(look_of(&load_choices()), paper());
        chooses(Chosen::Look(design::Look::default()));
        assert_eq!(look_of(&load_choices()), design::Look::default());
        assert!(read_prefs().unwrap().get("look").is_none());
        assert_eq!(numbers(), [("look".to_owned(), 2)]);
        let again = Chosen::Look(design::Look::default());
        assert_eq!(again.after(&load_choices()), None, "chosen already");
        let system = Chosen::Language(None);
        assert_eq!(system.after(&load_choices()), None, "as it stands unasked");
    }

    #[test]
    fn a_choice_kept_before_they_were_counted_is_the_first_and_any_other_follows_it() {
        let kept = edit_prefs(|prefs| prefs["language"] = serde_json::json!("ko"));
        assert!(kept.stands());
        assert_eq!(language_of(&load_choices()).as_deref(), Some("ko"));
        assert_eq!(numbers(), [("language".to_owned(), 0)]);
        chooses(Chosen::Language(Some("en".into())));
        assert_eq!(numbers(), [("language".to_owned(), 1)]);
    }

    #[test]
    fn an_earlier_choice_leaves_a_later_one_as_it_is_kept() {
        let choice = |number, tag: &str| Choice {
            name: LANGUAGE.into(),
            number,
            value: serde_json::json!(tag).to_string(),
        };
        assert!(save_choice(choice(4, "ko")).stands());
        assert!(save_choice(choice(3, "en")).stands());
        assert_eq!(load_choices().choices, [choice(4, "ko")]);
        assert!(save_choice(choice(5, "en")).stands());
        assert_eq!(load_choices().choices, [choice(5, "en")]);
    }

    #[test]
    fn colours_a_later_app_named_are_kept_in_its_words_and_drawn_as_far_as_they_read() {
        let from_a_later_app = Choice {
            name: LOOK.into(),
            number: 7,
            value: r#"{"preset":"neon","accent":"blue"}"#.into(),
        };
        assert!(save_choice(from_a_later_app.clone()).stands());
        assert_eq!(load_choices().choices, [from_a_later_app]);
        let read = design::Look {
            accent: Accent::Blue,
            ..design::Look::default()
        };
        assert_eq!(look_of(&load_choices()), read);
    }

    #[test]
    fn a_picked_spotlight_reads_back_and_the_apps_own_is_a_choice_too() {
        let from = SpotlightFrom {
            chain: "picks#0".into(),
            network: "Picks".into(),
            program: "picks/spotlight".into(),
        };
        assert_eq!(spotlight_of(&load_choices()), None);
        chooses(Chosen::Spotlight(Some(from.clone())));
        assert_eq!(spotlight_of(&load_choices()), Some(from));
        chooses(Chosen::Spotlight(None));
        assert_eq!(spotlight_of(&load_choices()), None);
        assert_eq!(numbers(), [("spotlight".to_owned(), 2)]);
    }

    #[test]
    fn each_shortcut_is_a_choice_of_its_own_for_its_kind_of_keyboard() {
        let keys = |keys: &[&str]| Some(keys.iter().map(|key| (*key).to_owned()).collect());
        let chosen = |shortcut: &str, keys| Chosen::Shortcut(shortcut.to_owned(), keys);
        assert_eq!(shortcuts_of(&load_choices()), Shortcuts::default());
        chooses(chosen("linux/search", keys(&["ctrl-j"])));
        chooses(chosen("mac/search", keys(&["cmd-j"])));
        chooses(chosen("linux/quit", keys(&[])));
        let held = Shortcuts::from([
            ("linux/quit".to_owned(), vec![]),
            ("linux/search".to_owned(), vec!["ctrl-j".to_owned()]),
            ("mac/search".to_owned(), vec!["cmd-j".to_owned()]),
        ]);
        assert_eq!(shortcuts_of(&load_choices()), held);
        chooses(chosen("linux/search", None));
        assert!(!shortcuts_of(&load_choices()).contains_key("linux/search"));
        let mut counted = numbers().into_iter();
        let counted = counted.find(|(name, _)| name == "shortcut/linux/search");
        assert_eq!(counted.map(|(_, number)| number), Some(2));
        let untouched = chosen("linux/help", None);
        assert_eq!(untouched.after(&load_choices()), None, "as it came");
    }

    #[test]
    fn what_this_app_does_not_know_is_no_choice_of_its_own() {
        let of = |name: &str, value: &str| {
            Chosen::of(&Choice {
                name: name.into(),
                number: 1,
                value: value.into(),
            })
        };
        assert_eq!(of("text_size", "17"), None);
        assert_eq!(of(LANGUAGE, "17"), None);
        assert_eq!(of("shortcut/linux/search", "\"ctrl-j\""), None);
        assert_eq!(of(LOOK, "\"paper\""), None);
        assert_eq!(of(LANGUAGE, "ko"), None, "no JSON");
        assert_eq!(of(LANGUAGE, "null"), Some(Chosen::Language(None)));
    }
}
