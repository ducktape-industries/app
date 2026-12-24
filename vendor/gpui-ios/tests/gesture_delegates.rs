//! UIKit asks the view under a finger whether a recognizer that would take the finger from it may begin, by the same
//! `gestureRecognizerShouldBegin:` a recognizer asks its delegate. A view that answers it for a recognizer of its own
//! answers for the app's recognizers on the window too, so here only an object that is no view answers one. Read from
//! the source, since the classes are built only for iOS.
use std::{fs, path::Path};

const ANSWER: &str = "method(gestureRecognizer";

fn classes(folder: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            classes(&path, found);
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        let mut lines = source.lines();
        while let Some(line) = lines.next() {
            let Some(indent) = line.strip_suffix("define_class!(") else {
                continue;
            };
            let end = format!("{indent});");
            let class: Vec<_> = lines.by_ref().take_while(|line| *line != end).collect();
            found.push(class.join("\n"));
        }
    }
}

#[test]
fn no_view_answers_whether_a_recognizer_begins() {
    let mut found = Vec::new();
    classes(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    let (objects, views): (Vec<_>, Vec<_>) =
        (found.iter()).partition(|class| class.contains("#[unsafe(super = NSObject)]"));
    for view in &views {
        assert!(
            !view.contains(ANSWER),
            "answers for the window's recognizers too:\n{view}"
        );
    }
    assert!(views.iter().any(|view| view.contains("super = UIView")));
    assert!(objects.iter().any(|object| object.contains(ANSWER)));
}
