//! Which view opens what a link names: a file by the first name along its path with an extension a
//! listed view's manifest opens (`opens`), a conversation by its resource type a listed view's
//! manifest on that chain takes (`takes`), the first view by program name when more do; and stills.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

type Views = BTreeMap<&'static str, Vec<String>>;
type Takers = BTreeMap<&'static str, (Vec<String>, u32)>;

fn openers() -> &'static Mutex<Views> {
    static VIEWS: Mutex<Views> = Mutex::new(BTreeMap::new());
    &VIEWS
}

fn takers() -> &'static Mutex<BTreeMap<String, Takers>> {
    static CHAINS: Mutex<BTreeMap<String, Takers>> = Mutex::new(BTreeMap::new());
    &CHAINS
}

fn still_drawers() -> &'static Mutex<BTreeSet<&'static str>> {
    static VIEWS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    &VIEWS
}

pub fn seen(program: &'static str, opens: Vec<String>, stills: bool) {
    list(&mut openers().lock().expect("openers"), program, opens);
    let mut drawers = still_drawers().lock().expect("still drawers");
    match stills {
        true => drawers.insert(program),
        false => drawers.remove(program),
    };
}

pub fn takes(chain: &str, program: &'static str, takes: Vec<String>, level: u32) {
    let mut chains = takers().lock().expect("takers");
    let views = chains.entry(chain.to_owned()).or_default();
    match takes.is_empty() {
        true => views.remove(program),
        false => views.insert(program, (takes, level)),
    };
    if views.is_empty() {
        chains.remove(chain);
    }
}

fn list(views: &mut Views, program: &'static str, listed: Vec<String>) {
    match listed.is_empty() {
        true => views.remove(program),
        false => views.insert(program, listed),
    };
}

pub fn draws_stills(program: &str) -> bool {
    still_drawers()
        .lock()
        .expect("still drawers")
        .contains(program)
}

pub fn view_for(path: &str, lists: impl Fn(&str) -> bool) -> Option<&'static str> {
    let views = openers().lock().expect("openers");
    (path.split('/'))
        .filter_map(|name| name.rsplit_once('.').map(|(_, extension)| extension))
        .find_map(|extension| first_listing(&views, extension, &lists))
}

pub fn taker(
    chain: &str,
    taken: &str,
    lists: impl Fn(&str) -> bool,
) -> Option<(&'static str, u32)> {
    let chains = takers().lock().expect("takers");
    (chains.get(chain)?.iter())
        .find(|(program, (types, _))| types.iter().any(|listed| listed == taken) && lists(program))
        .map(|(program, (_, level))| (*program, *level))
}

fn first_listing(
    views: &Views,
    entry: &str,
    lists: &impl Fn(&str) -> bool,
) -> Option<&'static str> {
    (views.iter())
        .find(|(program, listed)| listed.iter().any(|listed| listed == entry) && lists(program))
        .map(|(program, _)| *program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_opens_in_the_first_listed_view_that_opens_its_extension() {
        seen("opens-test-b", vec!["grida".into()], false);
        seen("opens-test-c", vec!["grida".into(), "md".into()], false);
        let listed = |program: &str| program.starts_with("opens-test-");
        assert_eq!(view_for("/shared/a.grida", listed), Some("opens-test-b"));
        assert_eq!(view_for("/shared/a.md", listed), Some("opens-test-c"));
        let only_c = |program: &str| program == "opens-test-c";
        assert_eq!(view_for("/shared/a.grida", only_c), Some("opens-test-c"));
        assert_eq!(view_for("/shared/a.json", listed), None);
        assert_eq!(
            view_for("/shared/a.grida/frame-1", listed),
            Some("opens-test-b")
        );
        assert_eq!(view_for("/shared/a.json/frame-1", listed), None);
        assert_eq!(
            view_for("/shared/notes.d/a.md", listed),
            Some("opens-test-c")
        );
        seen("opens-test-b", Vec::new(), false);
        assert_eq!(view_for("/shared/a.grida", listed), Some("opens-test-c"));
        seen("opens-test-c", Vec::new(), false);
    }

    #[test]
    fn a_resource_type_goes_to_the_first_listed_view_on_its_chain_that_takes_it() {
        let (here, there) = ("takes-test#here", "takes-test#there");
        takes(here, "takes-test-b", vec!["chat/room".into()], 70);
        takes(
            here,
            "takes-test-c",
            vec!["chat/room".into(), "task/task".into()],
            71,
        );
        takes(there, "takes-test-b", vec!["task/task".into()], 71);
        let listed = |program: &str| program.starts_with("takes-test-");
        assert_eq!(taker(here, "chat/room", listed), Some(("takes-test-b", 70)));
        assert_eq!(taker(here, "task/task", listed), Some(("takes-test-c", 71)));
        assert_eq!(taker(here, "pages/page", listed), None);
        assert_eq!(
            (
                taker(there, "chat/room", listed),
                taker(there, "task/task", listed)
            ),
            (None, Some(("takes-test-b", 71))),
            "another chain's manifest of the same program routes only that chain"
        );
        let only_c = |program: &str| program == "takes-test-c";
        assert_eq!(taker(here, "chat/room", only_c), Some(("takes-test-c", 71)));
        assert_eq!(view_for("/shared/chat/room", listed), None);
        takes(here, "takes-test-b", Vec::new(), 70);
        assert_eq!(taker(here, "chat/room", listed), Some(("takes-test-c", 71)));
        assert_eq!(
            taker(there, "task/task", listed),
            Some(("takes-test-b", 71))
        );
        takes(here, "takes-test-c", Vec::new(), 71);
        takes(there, "takes-test-b", Vec::new(), 71);
        assert_eq!(taker(here, "chat/room", listed), None);
        assert!(!takers().lock().unwrap().contains_key(there));
    }

    #[test]
    fn a_view_draws_stills_only_while_its_manifest_says_so() {
        assert!(!draws_stills("stills-test"));
        seen("stills-test", Vec::new(), true);
        assert!(draws_stills("stills-test"));
        seen("stills-test", Vec::new(), false);
        assert!(!draws_stills("stills-test"));
    }
}
