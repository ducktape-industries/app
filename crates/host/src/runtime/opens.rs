//! Which view opens a file a files link names: the first name along the path with an extension a
//! listed view's manifest opens (`opens`, the first view by program name when more do), the names
//! after it a part of that file for the view to read. Each manifest read says what it lists ([`seen`]).
use std::collections::BTreeMap;
use std::sync::Mutex;

fn openers() -> &'static Mutex<BTreeMap<&'static str, Vec<String>>> {
    static VIEWS: Mutex<BTreeMap<&'static str, Vec<String>>> = Mutex::new(BTreeMap::new());
    &VIEWS
}

pub fn seen(program: &'static str, opens: Vec<String>) {
    let mut views = openers().lock().expect("openers");
    match opens.is_empty() {
        true => views.remove(program),
        false => views.insert(program, opens),
    };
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
        seen("opens-test-b", vec!["grida".into()]);
        seen("opens-test-c", vec!["grida".into(), "md".into()]);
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
        seen("opens-test-b", Vec::new());
        assert_eq!(view_for("/shared/a.grida", listed), Some("opens-test-c"));
        seen("opens-test-c", Vec::new());
    }
}
