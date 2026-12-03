//! Which view opens a file a files link names: the first name along the path with an extension a
//! listed view's manifest opens (`opens`, the first view by program name when more do), the names
//! after it a part of that file for the view to read; and which views draw a still of what they
//! open. Each manifest read says what it lists and whether it draws stills ([`seen`]).
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

fn openers() -> &'static Mutex<BTreeMap<&'static str, Vec<String>>> {
    static VIEWS: Mutex<BTreeMap<&'static str, Vec<String>>> = Mutex::new(BTreeMap::new());
    &VIEWS
}

fn still_drawers() -> &'static Mutex<BTreeSet<&'static str>> {
    static VIEWS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    &VIEWS
}

pub fn seen(program: &'static str, opens: Vec<String>, stills: bool) {
    let mut views = openers().lock().expect("openers");
    match opens.is_empty() {
        true => views.remove(program),
        false => views.insert(program, opens),
    };
    let mut drawers = still_drawers().lock().expect("still drawers");
    match stills {
        true => drawers.insert(program),
        false => drawers.remove(program),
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
    let opener = |extension: &str| {
        let opens = |listed: &Vec<String>| listed.iter().any(|opens| opens == extension);
        (views.iter())
            .find(|(program, listed)| opens(listed) && lists(program))
            .map(|(program, _)| *program)
    };
    (path.split('/'))
        .filter_map(|name| name.rsplit_once('.').map(|(_, extension)| extension))
        .find_map(opener)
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
    fn a_view_draws_stills_only_while_its_manifest_says_so() {
        assert!(!draws_stills("stills-test"));
        seen("stills-test", Vec::new(), true);
        assert!(draws_stills("stills-test"));
        seen("stills-test", Vec::new(), false);
        assert!(!draws_stills("stills-test"));
    }
}
