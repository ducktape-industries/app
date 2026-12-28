//! What each program of a network last said of its view: the name, icon, tint and places the rail, Home and the sidebar
//! draw it with. A face outlives its seats and the code it was read from, until newer code says another; it is kept on
//! this device beside the network's list, and read back with it. What it shares holds for the code it was read from alone.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Faces {
    held: Mutex<BTreeMap<&'static str, Held>>,
    read: tokio::sync::watch::Sender<()>,
}

struct Held {
    face: Face,
    /// The code that said it; none for one this device kept.
    said_by: Option<(abi::BlobId, bool)>,
}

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
        lock(&self.held).get(program).map(|held| held.face.clone())
    }

    /// The packs the names of these views are in.
    pub(super) fn packs(&self) -> BTreeSet<String> {
        let held = lock(&self.held);
        let faces = held.values().map(|held| &held.face);
        let packs = faces.filter_map(|face| match face {
            Face::View { listing, .. } => listing.pack.clone(),
            Face::NoView => None,
        });
        packs.collect()
    }

    /// Told each time a program's code was read, or a program left the list.
    pub(super) fn read(&self) -> tokio::sync::watch::Receiver<()> {
        self.read.subscribe()
    }

    /// Whether `code` of `program` lets other programs' views follow its lane `name`; none until it was read.
    pub(super) fn shares_lane(
        &self,
        program: &str,
        code: (abi::BlobId, bool),
        name: &str,
    ) -> Option<bool> {
        let held = lock(&self.held);
        let held = held
            .get(program)
            .filter(|held| held.said_by == Some(code))?;
        Some(match &held.face {
            Face::View { listing, .. } => listing.shared_lanes.iter().any(|lane| lane == name),
            Face::NoView => false,
        })
    }

    pub(super) fn say(
        &self,
        program: &'static str,
        chain: &str,
        said_by: Option<(abi::BlobId, bool)>,
        manifest: Option<&str>,
    ) -> bool {
        let moved = {
            let mut held = lock(&self.held);
            let face = Face::read(program, chain, manifest);
            let said = Held {
                face: face.clone(),
                said_by,
            };
            let before = held.insert(program, said);
            before.is_none_or(|before| before.face != face)
        };
        self.read.send_replace(());
        if moved {
            rail_moved();
        }
        moved
    }

    pub(super) fn recall(&self, chain: &str, kept: Vec<(String, Option<String>)>) {
        let mut held = lock(&self.held);
        for (program, manifest) in kept {
            let program = intern(&program);
            held.entry(program).or_insert_with(|| Held {
                face: Face::read(program, chain, manifest.as_deref()),
                said_by: None,
            });
        }
    }

    pub(super) fn follow(&self, chain: &str, now: impl Fn(&str) -> String) {
        let mut held = lock(&self.held);
        let renamed: Vec<_> = held
            .extract_if(.., |program, _| now(program) != *program)
            .collect();
        for (program, renamed) in renamed {
            let program = intern(&now(program));
            held.entry(program).or_insert_with(|| {
                list_face(program, chain, renamed.face.manifest().unwrap_or_default());
                renamed
            });
        }
    }

    pub(super) fn drop_unlisted(&self, listed: &[&'static str]) {
        lock(&self.held).retain(|program, _| listed.contains(program));
        self.read.send_replace(());
    }

    pub(super) fn keep(&self, asked_of: &Connection) {
        let Some(components) = &asked_of.components else {
            return;
        };
        let held = lock(&self.held);
        let faces = (held.iter())
            .map(|(program, held)| {
                let manifest = held.face.manifest();
                ((*program).to_owned(), manifest.map(str::to_owned))
            })
            .collect();
        components.keep_faces(faces);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn wear_for_test(&self, program: &'static str, listing: Option<Listing>) {
        let face = listing.map_or(Face::NoView, |listing| Face::View {
            manifest: String::new(),
            listing: Arc::new(listing),
        });
        let said_by = None;
        lock(&self.held).insert(program, Held { face, said_by });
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
            Face::View { listing, .. } => Some(listing.name.english().to_string()),
            Face::NoView => None,
        }
    }

    #[test]
    fn what_a_program_said_since_the_start_stands_over_what_was_kept() {
        let faces = Faces::default();
        faces.say("faces-said", CHAIN, None, Some(&manifest("Now")));
        let kept = |program: &str| (program.to_owned(), Some(manifest("Kept")));
        faces.recall(CHAIN, vec![kept("faces-said"), kept("faces-silent")]);
        assert_eq!(name_of(&faces, "faces-said").as_deref(), Some("Now"));
        assert_eq!(name_of(&faces, "faces-silent").as_deref(), Some("Kept"));
    }

    #[test]
    fn a_program_that_stops_shipping_a_view_has_no_face_to_draw() {
        let faces = Faces::default();
        assert!(faces.say("faces-gone", CHAIN, None, Some(&manifest("Gone"))));
        assert!(faces.say("faces-gone", CHAIN, None, None));
        assert_eq!(faces.of("faces-gone"), Some(Face::NoView));
    }

    #[test]
    fn a_renamed_program_keeps_its_face_and_one_left_off_the_list_loses_it() {
        let faces = Faces::default();
        faces.say("faces-old", CHAIN, None, Some(&manifest("Moved")));
        faces.say("faces-left", CHAIN, None, Some(&manifest("Left")));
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
