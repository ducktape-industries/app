//! What a node last listed for a network, kept in the section cache beside the view code read from it:
//! the network's programs open from it before the node answers, and while it cannot be reached.
use super::components::Components;
use super::{BlobId, Program};
use crate::backend::blobs;
use borsh::{BorshDeserialize, BorshSerialize};
use noded_client::fs::Change;
use programs::SectionLayout;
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
        let path = self.root().join(FILE);
        let record = blobs::blocking(move || {
            let kept = crate::contract::os().disk().read(&path).ok().flatten();
            Ok(kept.and_then(|kept| abi::decode::<Record>(&kept).ok()))
        });
        let Record { listed, layouts } = record.await.ok().flatten()?;
        self.take_layouts(layouts);
        Some(listed)
    }
}
