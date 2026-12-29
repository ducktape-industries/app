//! What a node last listed for a network, and what each program's view last said of itself, kept in the section cache
//! beside the view code read from it: the network's programs show and open from them before the node answers, and
//! while it cannot be reached.
use super::components::Components;
use super::{BlobId, Program, Roles};
use crate::backend::blobs;
use abi::open::Later;
use borsh::{BorshDeserialize, BorshSerialize};
use noded_client::fs::{Answer, Change};
use programs::SectionLayout;
use std::path::Path;
use std::sync::Arc;

/// The programs a node listed, and what the app read beside them.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub programs: Vec<Program>,
    pub roles: Option<Roles>,
    pub renames: Vec<(String, String)>,
}

/// What the app read out of the code of each program listed, so that it reads each once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OfCodes {
    /// The id each says it was written as, `None` for one that says none.
    pub written_as: Vec<(BlobId, Option<String>)>,
    /// Whether each gives what stands at its program's links.
    pub gives_contents: Vec<(BlobId, bool)>,
}

/// What is `Later` is empty in a record an app from before it kept.
#[derive(BorshSerialize, BorshDeserialize)]
struct Record {
    programs: Vec<Program>,
    offices: Option<abi::Roles>,
    renames: Vec<(String, String)>,
    /// What an app before `gives_contents` kept in its place.
    retired: Vec<(BlobId, bool)>,
    layouts: Vec<(BlobId, SectionLayout)>,
    written_as: Later<Vec<(BlobId, Option<String>)>>,
    gives_contents: Later<Vec<(BlobId, bool)>>,
    /// `None` from an app that kept `offices` alone and found programs by their roles there.
    every_role: Later<Option<abi::Roles>>,
}

impl Record {
    fn listed(&self) -> Kept {
        let Later(every) = &self.every_role;
        let roles = self.offices.clone().map(|offices| Roles {
            every: every.clone().unwrap_or_else(|| offices.clone()),
            offices,
        });
        Kept {
            programs: self.programs.clone(),
            roles,
            renames: self.renames.clone(),
        }
    }
}

/// Each program's name and its view's manifest, none for one that ships no view.
type Faces = Vec<(String, Option<String>)>;

const LISTED: &str = "listed";
const FACES: &str = "faces";

fn read<T: BorshDeserialize>(path: &Path) -> Option<T> {
    let kept = crate::contract::os().disk().read(path);
    abi::decode(&kept.ok().flatten()?).ok()
}

fn write(path: &Path, record: &impl BorshSerialize) -> Answer<bool> {
    let record = abi::encode(record);
    let change: Change = Arc::new(move |_| Ok(Some(record.clone())));
    crate::contract::os().disk().change(path, false, change)
}

fn record_in(root: &Path) -> Option<Record> {
    read(&root.join(LISTED))
}

pub(super) fn listed_in(root: &Path) -> Option<Kept> {
    Some(record_in(root)?.listed())
}

impl Components {
    pub async fn keep(&self, listed: Kept, of_codes: OfCodes) {
        let roles = listed.roles.map(|roles| (roles.offices, roles.every));
        let (offices, every_role) = roles.unzip();
        let record = Record {
            layouts: self.only_layouts_of(&listed.programs),
            programs: listed.programs,
            offices,
            renames: listed.renames,
            retired: Vec::new(),
            written_as: Later(of_codes.written_as),
            gives_contents: Later(of_codes.gives_contents),
            every_role: Later(every_role),
        };
        let path = self.root().join(LISTED);
        let written = rt::task::blocking_on(move || write(&path, &record));
        if let Ok(Err(error)) = written.await {
            tracing::warn!(target: "ducktape::app", %error, "what the node listed was not kept");
        }
    }

    pub fn keep_faces(&self, faces: Faces) {
        let written = write(&self.root().join(FACES), &faces);
        drop(rt::task::spawn(async move {
            if let Err(error) = written.await {
                tracing::warn!(target: "ducktape::app", %error, "what the programs say of their views was not kept");
            }
        }));
    }

    pub async fn recall(&self) -> Option<(Kept, OfCodes)> {
        let root = self.root().to_owned();
        let record = blobs::blocking(move || Ok(record_in(&root)));
        let record = record.await.ok().flatten()?;
        let listed = record.listed();
        self.take_layouts(record.layouts);
        let of_codes = OfCodes {
            written_as: record.written_as.0,
            gives_contents: record.gives_contents.0,
        };
        Some((listed, of_codes))
    }

    pub async fn recall_faces(&self) -> Faces {
        let path = self.root().join(FACES);
        let faces = blobs::blocking(move || Ok(read::<Faces>(&path)));
        faces.await.ok().flatten().unwrap_or_default()
    }
}
