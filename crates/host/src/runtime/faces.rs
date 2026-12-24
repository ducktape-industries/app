//! What each program of a network last said of its view: the name, icon, tint and places the rail, Home and the sidebar
//! draw it with. A face outlives its seats and the code it was read from, until newer code says another; it is kept on
//! this device beside the network's list, and read back with it.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Faces(Mutex<BTreeMap<&'static str, Face>>);

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Face {
    View {
        manifest: String,
        listing: Arc<Listing>,
    },
    NoView,
}

impl Face {
    fn read(program: &'static str, chain: &str, manifest: Option<&str>) -> Self {
        let listing = list_face(program, chain, manifest.unwrap_or_default());
        manifest.map_or(Face::NoView, |manifest| Face::View {
            manifest: manifest.to_owned(),
            listing: Arc::new(listing),
        })
    }

    fn manifest(&self) -> Option<&str> {
        match self {
            Face::View { manifest, .. } => Some(manifest),
            Face::NoView => None,
        }
    }
}

impl Faces {
    pub(super) fn of(&self, program: &str) -> Option<Face> {
        lock(&self.0).get(program).cloned()
    }

    pub(super) fn say(&self, program: &'static str, chain: &str, manifest: Option<&str>) -> bool {
        let moved = {
            let mut held = lock(&self.0);
            let face = Face::read(program, chain, manifest);
            let before = held.insert(program, face.clone());
            before != Some(face)
        };
        if moved {
            rail_moved();
        }
        moved
    }

    pub(super) fn recall(&self, chain: &str, kept: Vec<(String, Option<String>)>) {
        let mut held = lock(&self.0);
        for (program, manifest) in kept {
            let program = intern(&program);
            held.entry(program)
                .or_insert_with(|| Face::read(program, chain, manifest.as_deref()));
        }
    }

    pub(super) fn follow(&self, chain: &str, now: impl Fn(&str) -> String) {
        let mut held = lock(&self.0);
        let renamed: Vec<_> = held
            .extract_if(.., |program, _| now(program) != *program)
            .collect();
        for (program, face) in renamed {
            let program = intern(&now(program));
            held.entry(program).or_insert_with(|| {
                list_face(program, chain, face.manifest().unwrap_or_default());
                face
            });
        }
    }

    pub(super) fn drop_unlisted(&self, listed: &[&'static str]) {
        lock(&self.0).retain(|program, _| listed.contains(program));
    }

    pub(super) fn keep(&self, asked_of: &Connection) {
        let Some(components) = &asked_of.components else {
            return;
        };
        let held = lock(&self.0);
        let faces = (held.iter())
            .map(|(program, face)| ((*program).to_owned(), face.manifest().map(str::to_owned)))
            .collect();
        components.keep_faces(faces);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn wear_for_test(&self, program: &'static str, listing: Option<Listing>) {
        let face = listing.map_or(Face::NoView, |listing| Face::View {
            manifest: String::new(),
            listing: Arc::new(listing),
        });
        lock(&self.0).insert(program, face);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: &str = "faces-tests#0";

    fn manifest(name: &str) -> String {
        let wire = view_wire::WIRE_LEVEL;
        format!("ducktape.view.manifest\n{name}\n\n\n320\n{wire}\n\n\n")
    }

    fn name_of(faces: &Faces, program: &str) -> Option<String> {
        match faces.of(program)? {
            Face::View { listing, .. } => Some(listing.name.clone()),
            Face::NoView => None,
        }
    }

    #[test]
    fn what_a_program_said_since_the_start_stands_over_what_was_kept() {
        let faces = Faces::default();
        faces.say("faces-said", CHAIN, Some(&manifest("Now")));
        let kept = |program: &str| (program.to_owned(), Some(manifest("Kept")));
        faces.recall(CHAIN, vec![kept("faces-said"), kept("faces-silent")]);
        assert_eq!(name_of(&faces, "faces-said").as_deref(), Some("Now"));
        assert_eq!(name_of(&faces, "faces-silent").as_deref(), Some("Kept"));
    }

    #[test]
    fn a_program_that_stops_shipping_a_view_has_no_face_to_draw() {
        let faces = Faces::default();
        assert!(faces.say("faces-gone", CHAIN, Some(&manifest("Gone"))));
        assert!(faces.say("faces-gone", CHAIN, None));
        assert_eq!(faces.of("faces-gone"), Some(Face::NoView));
    }

    #[test]
    fn a_renamed_program_keeps_its_face_and_one_left_off_the_list_loses_it() {
        let faces = Faces::default();
        faces.say("faces-old", CHAIN, Some(&manifest("Moved")));
        faces.say("faces-left", CHAIN, Some(&manifest("Left")));
        faces.follow(CHAIN, |program| {
            program.replace("faces-old", "owner/faces-new")
        });
        assert_eq!(name_of(&faces, "owner/faces-new").as_deref(), Some("Moved"));
        assert_eq!(faces.of("faces-old"), None);
        faces.drop_unlisted(&["owner/faces-new"]);
        assert_eq!(faces.of("faces-left"), None);
        assert!(faces.of("owner/faces-new").is_some());
    }
}
