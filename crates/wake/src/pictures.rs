//! The pictures a shell shows of what a network said: files in a folder of its own, each named by the
//! blobs it was read as, so one that stands there is not read again. A folder of the system's caches
//! suits, for one that is gone is only read again.
use std::fs::File;
use std::io::Write as _;
use std::path::Path;

use abi::{BlobId, HashKind};
use noded_client::Client;
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::wire::unframe;

pub(crate) fn spelled(chunks: &[BlobId]) -> String {
    hex_encode(&abi::encode(&chunks.to_vec()))
}

pub(crate) async fn kept(client: &Client, folder: &Path, spelled: &str) -> Option<String> {
    let listed = hex_decode(spelled).ok()?;
    let name = hex_encode(blob::id_of(HashKind::Sha256, &listed).ok()?.digest());
    let file = folder.join(&name);
    if file.exists() {
        return Some(name);
    }
    let chunks: Vec<BlobId> = abi::decode(&listed).ok()?;
    let part = folder.join(noded_client::ids::fresh_id(&name));
    let written = written(client, &chunks, &part).await;
    let stands = written.is_some_and(|()| std::fs::rename(&part, &file).is_ok());
    if !stands {
        std::fs::remove_file(&part).ok();
    }
    stands.then_some(name)
}

async fn written(client: &Client, chunks: &[BlobId], part: &Path) -> Option<()> {
    let mut file = File::create(part).ok()?;
    for chunk in chunks {
        let framed = client.blob(*chunk).await.ok()??;
        let named = blob::id_of(chunk.kind(), &framed).ok()?;
        if named != *chunk {
            return None;
        }
        file.write_all(unframe(&framed)?).ok()?;
    }
    Some(())
}
