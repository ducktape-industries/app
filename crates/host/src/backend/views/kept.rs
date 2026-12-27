//! What a node last listed for a network, and what each program's view last said of itself, kept in the section cache
//! beside the view code read from it: the network's programs show and open from them before the node answers, and
//! while it cannot be reached.
use super::components::Components;
use super::{BlobId, Program};
use crate::backend::blobs;
use abi::open::Later;
use borsh::{BorshDeserialize, BorshSerialize};
use noded_client::fs::{Answer, Change};
use programs::SectionLayout;
use std::path::Path;
use std::sync::Arc;

/// The programs a node listed, and what the app read beside them.
#[derive(Clone, Debug, PartialEq, BorshSerialize, BorshDeserialize)]
pub struct Kept {
    pub programs: Vec<Program>,
    pub roles: Option<abi::Roles>,
    pub renames: Vec<(String, String)>,
    pub serves_files: Vec<(BlobId, bool)>,
}

/// The id each code says it was written as, `None` for one that says none.
pub type WrittenAs = Vec<(BlobId, Option<String>)>;

#[derive(BorshSerialize, BorshDeserialize)]
struct Record {
    listed: Kept,
    layouts: Vec<(BlobId, SectionLayout)>,
    /// None in a record an app before it kept.
    written_as: Later<WrittenAs>,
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
    Some(record_in(root)?.listed)
}

impl Components {
    pub async fn keep(&self, listed: Kept, written_as: WrittenAs) {
        let record = Record {
            layouts: self.only_layouts_of(&listed.programs),
            listed,
            written_as: Later(written_as),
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

    pub async fn recall(&self) -> Option<(Kept, WrittenAs)> {
        let root = self.root().to_owned();
        let record = blobs::blocking(move || Ok(record_in(&root)));
        let Record {
            listed,
            layouts,
            written_as: Later(written_as),
        } = record.await.ok().flatten()?;
        self.take_layouts(layouts);
        Some((listed, written_as))
    }

    pub async fn recall_faces(&self) -> Faces {
        let path = self.root().join(FACES);
        let faces = blobs::blocking(move || Ok(read::<Faces>(&path)));
        faces.await.ok().flatten().unwrap_or_default()
    }
}
