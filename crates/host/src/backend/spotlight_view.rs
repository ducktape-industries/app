//! The views that lay Spotlight out on this device: the one the app carries, built from programs'
//! `crates/app/spotlight/view` (`assets/spotlight/README.md`), and the last version that ran of the one the
//! person picked, kept in the cache folder. A device that left the network it came from goes on
//! with that copy.
use super::blobs::Blob;
use super::choices::SpotlightFrom;
use crate::contract::os;
use abi::BlobId;
use borsh::{BorshDeserialize, BorshSerialize};
use std::path::PathBuf;
use std::sync::Arc;

/// The program name every view that lays Spotlight out is seated under.
pub const NAME: &str = "spotlight";

#[derive(BorshSerialize, BorshDeserialize)]
struct Record {
    chain: String,
    program: String,
    code: BlobId,
    bytes: Vec<u8>,
}

/// A version of a picked view, and which code of its program it is.
#[derive(Clone)]
pub struct Version {
    pub code: BlobId,
    pub bytes: Blob,
}

pub fn carried() -> Blob {
    include_bytes!("../../../../assets/spotlight/spotlight_view.wasm")
        .to_vec()
        .into()
}

fn path() -> PathBuf {
    super::dirs().cache.join("spotlight_view")
}

pub async fn kept(from: &SpotlightFrom) -> Option<Version> {
    let held = os().disk().latest(&path()).await.ok().flatten()?;
    let record: Record = abi::decode(&held).ok()?;
    let theirs = (&record.chain, &record.program) == (&from.chain, &from.program);
    theirs.then(|| Version {
        code: record.code,
        bytes: record.bytes.into(),
    })
}

pub fn keep(from: &SpotlightFrom, version: &Version) {
    let record = abi::encode(&Record {
        chain: from.chain.clone(),
        program: from.program.clone(),
        code: version.code,
        bytes: version.bytes.to_vec(),
    });
    let change = os()
        .disk()
        .change(&path(), false, Arc::new(move |_| Ok(Some(record.clone()))));
    drop(rt::task::spawn(async move {
        if let Err(error) = change.await {
            tracing::warn!(target: "ducktape::app", %error, "the picked Spotlight was not kept on this device");
        }
    }));
}
