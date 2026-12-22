//! Which view opens what a link names, each chain by its own manifests: a file by the first name
//! along its path with an extension a listed view opens (`opens`), a conversation by the resource
//! type one takes (`takes`), the first view by program name when more do; and stills.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

type Views = BTreeMap<&'static str, Vec<String>>;
type Takers = BTreeMap<&'static str, (Vec<String>, u32)>;

fn openers() -> &'static Mutex<BTreeMap<String, Views>> {
    static CHAINS: Mutex<BTreeMap<String, Views>> = Mutex::new(BTreeMap::new());
    &CHAINS
}

fn takers() -> &'static Mutex<BTreeMap<String, Takers>> {
    static CHAINS: Mutex<BTreeMap<String, Takers>> = Mutex::new(BTreeMap::new());
    &CHAINS
}

fn still_drawers() -> &'static Mutex<BTreeSet<(String, &'static str)>> {
    static VIEWS: Mutex<BTreeSet<(String, &'static str)>> = Mutex::new(BTreeSet::new());
    &VIEWS
}

pub fn seen(chain: &str, program: &'static str, opens: Vec<String>, stills: bool) {
    let mut chains = openers().lock().expect("openers");
    let views = chains.entry(chain.to_owned()).or_default();
    match opens.is_empty() {
        true => views.remove(program),
        false => views.insert(program, opens),
    };
    if views.is_empty() {
        chains.remove(chain);
    }
    let mut drawers = still_drawers().lock().expect("still drawers");
    let drawer = (chain.to_owned(), program);
    match stills {
        true => drawers.insert(drawer),
        false => drawers.remove(&drawer),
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

pub fn draws_stills(chain: &str, program: &'static str) -> bool {
    still_drawers()
        .lock()
        .expect("still drawers")
        .contains(&(chain.to_owned(), program))
}

pub fn view_for(chain: &str, path: &str, lists: impl Fn(&str) -> bool) -> Option<&'static str> {
    let chains = openers().lock().expect("openers");
    let views = chains.get(chain)?;
    (path.split('/'))
        .filter_map(|name| name.rsplit_once('.').map(|(_, extension)| extension))
        .find_map(|extension| first_listing(views, extension, &lists))
}

pub fn taker(
    chain: &str,
    taken: &str,
    lists: impl Fn(&str) -> bool,
    now: impl Fn(&str) -> String,
) -> Option<(&'static str, u32)> {
    let chains = takers().lock().expect("takers");
    let taken_now = |types: &[String]| types.iter().any(|listed| now(listed) == taken);
    (chains.get(chain)?.iter())
        .find(|(program, (types, _))| taken_now(types) && lists(program))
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
        let here = "opens-test#here";
        let view_for = |path: &str, lists: &dyn Fn(&str) -> bool| view_for(here, path, lists);
        seen(here, "opens-test-b", vec!["grida".into()], false);
        seen(
            here,
            "opens-test-c",
            vec!["grida".into(), "md".into()],
            false,
        );
        let listed = |program: &str| program.starts_with("opens-test-");
        assert_eq!(view_for("/shared/a.grida", &listed), Some("opens-test-b"));
        assert_eq!(view_for("/shared/a.md", &listed), Some("opens-test-c"));
        let only_c = |program: &str| program == "opens-test-c";
        assert_eq!(view_for("/shared/a.grida", &only_c), Some("opens-test-c"));
        assert_eq!(view_for("/shared/a.json", &listed), None);
        assert_eq!(
            view_for("/shared/a.grida/frame-1", &listed),
            Some("opens-test-b")
        );
        assert_eq!(view_for("/shared/a.json/frame-1", &listed), None);
        assert_eq!(
            view_for("/shared/notes.d/a.md", &listed),
            Some("opens-test-c")
        );
        seen(here, "opens-test-b", Vec::new(), false);
        assert_eq!(view_for("/shared/a.grida", &listed), Some("opens-test-c"));
        seen(here, "opens-test-c", Vec::new(), false);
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
        let same = str::to_owned;
        assert_eq!(
            taker(here, "chat/room", listed, same),
            Some(("takes-test-b", 70))
        );
        assert_eq!(
            taker(here, "task/task", listed, same),
            Some(("takes-test-c", 71))
        );
        assert_eq!(taker(here, "pages/page", listed, same), None);
        assert_eq!(
            (
                taker(there, "chat/room", listed, same),
                taker(there, "task/task", listed, same)
            ),
            (None, Some(("takes-test-b", 71))),
            "another chain's manifest of the same program routes only that chain"
        );
        let only_c = |program: &str| program == "takes-test-c";
        assert_eq!(
            taker(here, "chat/room", only_c, same),
            Some(("takes-test-c", 71))
        );
        assert_eq!(view_for(here, "/shared/chat/room", listed), None);
        takes(here, "takes-test-b", Vec::new(), 70);
        assert_eq!(
            taker(here, "chat/room", listed, same),
            Some(("takes-test-c", 71))
        );
        assert_eq!(
            taker(there, "task/task", listed, same),
            Some(("takes-test-b", 71))
        );
        takes(here, "takes-test-c", Vec::new(), 71);
        takes(there, "takes-test-b", Vec::new(), 71);
        assert_eq!(taker(here, "chat/room", listed, same), None);
        assert!(!takers().lock().unwrap().contains_key(there));
    }

    #[test]
    fn a_type_a_manifest_names_by_a_programs_old_name_is_taken_under_its_new_one() {
        let here = "takes-renamed-test#here";
        takes(
            here,
            "takes-renamed-test-chat",
            vec!["chat/room".into()],
            70,
        );
        let listed = |program: &str| program.starts_with("takes-renamed-test-");
        let now = |taken: &str| taken.replace("chat/", "renamed/chat/");
        assert_eq!(
            taker(here, "renamed/chat/room", listed, now),
            Some(("takes-renamed-test-chat", 70))
        );
        assert_eq!(
            taker(here, "renamed/chat/room", listed, str::to_owned),
            None
        );
        takes(here, "takes-renamed-test-chat", Vec::new(), 70);
    }

    #[test]
    fn a_view_draws_stills_only_while_its_manifest_on_that_chain_says_so() {
        let (here, there) = ("stills-test#here", "stills-test#there");
        assert!(!draws_stills(here, "stills-test"));
        seen(here, "stills-test", Vec::new(), true);
        seen(there, "stills-test", Vec::new(), false);
        assert!(draws_stills(here, "stills-test"));
        assert!(!draws_stills(there, "stills-test"));
        seen(here, "stills-test", Vec::new(), false);
        assert!(!draws_stills(here, "stills-test"));
    }

    #[test]
    fn a_view_opens_files_only_on_the_network_that_lists_it_so() {
        let (here, there) = ("home#00000001", "home#00000002");
        seen(here, "opens-chain-test", vec!["grida".into()], false);
        seen(there, "opens-chain-test", vec!["md".into()], false);
        let listed = |program: &str| program == "opens-chain-test";
        let opener = |chain| view_for(chain, "/shared/a.grida", listed);
        assert_eq!(opener(here), Some("opens-chain-test"));
        assert_eq!(opener(there), None);
        seen(here, "opens-chain-test", Vec::new(), false);
        seen(there, "opens-chain-test", Vec::new(), false);
    }
}
