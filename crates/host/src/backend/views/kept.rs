//! What a node last listed for a network, kept in the section cache beside the view code read from it:
//! the network's programs open from it before the node answers, and while it cannot be reached.
use super::components::Components;
use super::{BlobId, Program};
use crate::backend::blobs;
use borsh::{BorshDeserialize, BorshSerialize};
use noded_client::fs::Change;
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

#[derive(BorshSerialize, BorshDeserialize)]
struct Record {
    listed: Kept,
    layouts: Vec<(BlobId, SectionLayout)>,
}

const FILE: &str = "listed";

fn record_in(root: &Path) -> Option<Record> {
    let kept = crate::contract::os().disk().read(&root.join(FILE));
    abi::decode(&kept.ok().flatten()?).ok()
}

pub(super) fn listed_in(root: &Path) -> Option<Kept> {
    Some(record_in(root)?.listed)
}

impl Components {
    pub async fn keep(&self, listed: Kept) {
        let layouts = self.layouts_now();
        let path = self.root().join(FILE);
        let written = rt::task::blocking_on(move || {
            let record = abi::encode(&Record { listed, layouts });
            let change: Change = Arc::new(move |_| Ok(Some(record.clone())));
            crate::contract::os().disk().change(&path, false, change)
        });
        if let Ok(Err(error)) = written.await {
            tracing::warn!(target: "ducktape::app", %error, "what the node listed was not kept");
        }
    }

    pub async fn recall(&self) -> Option<Kept> {
        let root = self.root().to_owned();
        let record = blobs::blocking(move || Ok(record_in(&root)));
        let Record { listed, layouts } = record.await.ok().flatten()?;
        self.take_layouts(layouts);
        Some(listed)
    }
}
