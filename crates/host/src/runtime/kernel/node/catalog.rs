//! What `op.put` puts of what the connected node offers its network (`BlobBody::Offered`): the blobs of
//! its pack, and the core its release channel has, which the seated key signs for and the node fills
//! itself. What it offers a view asks the node (`chain.ask`).
use super::*;

/// The blobs of an `op.put` of what the node offers, `None` for a put of the view's own.
pub(super) fn offered_in(
    put: &methods::PutBlobs,
) -> Result<Option<Vec<blob::contract::Entry>>, wire::Error> {
    if !put.offered() {
        return Ok(None);
    }
    let entry = |new: &methods::NewBlob| {
        let methods::BlobBody::Offered { blob, len } = &new.body else {
            let mixed = "`op.put` puts what the node offers apart from what the view holds";
            return Err(malformed(mixed));
        };
        Ok(blob::contract::Entry {
            id: blob_named(blob)?,
            kind: new.kind.clone(),
            len: *len,
        })
    };
    put.blobs
        .iter()
        .map(entry)
        .collect::<Result<_, _>>()
        .map(Some)
}

/// The node takes a core binary to its disk before the put is signed, since a signed frame lands
/// within a window of blocks a download may outlast. One the network holds is not put again.
pub(super) async fn put_offered(node: Node, offered: Vec<blob::contract::Entry>) -> Answer {
    let digest = |entry: &blob::contract::Entry| match entry.id {
        abi::BlobId::Sha256(digest) => Ok(digest),
        abi::BlobId::Sha1(_) => Err(malformed("the network names what it is put by sha256")),
    };
    let ids = offered.iter().map(digest).collect::<Result<Vec<_>, _>>()?;
    let (cores, mut entries): (Vec<_>, Vec<_>) = offered
        .into_iter()
        .partition(|entry| entry.kind == noded::CORE_KIND);
    let mut wanted = Vec::new();
    for core in cores {
        let is_held = held_since(&node, core.id).await?.is_some();
        if !is_held {
            wanted.push(core.id);
        }
    }
    if !wanted.is_empty() {
        let offer = offered_core(&node, wanted.clone()).await?;
        for blob in wanted {
            entries.push(core_entry(&offer, blob)?);
        }
    }
    if !entries.is_empty() {
        hold_codes(&node, entries).await?;
    }
    Ok(wire::encode(&methods::Putting::Held(ids)))
}

fn core_entry(
    offer: &noded::CoreOffer,
    blob: abi::BlobId,
) -> Result<blob::contract::Entry, wire::Error> {
    let mut binaries = offer
        .platforms
        .iter()
        .flat_map(|platform| [platform.node, platform.halo]);
    let binary = binaries.find(|binary| binary.blob == blob).ok_or_else(|| {
        let moved = "The release channel offers another version by now. Check again.";
        wire::Error::new(abi::reason::NOT_FOUND, moved)
    })?;
    let header = blob::header(noded::CORE_KIND, binary.len).len() as u64;
    Ok(blob::contract::Entry {
        id: blob,
        kind: noded::CORE_KIND.to_owned(),
        len: header + binary.len,
    })
}

async fn offered_core(
    node: &Node,
    take: Vec<abi::BlobId>,
) -> Result<noded::CoreOffer, wire::Error> {
    let asked = noded::CoreAsk { take };
    let offer = node.client.core(&asked).await;
    offer.map_err(|error| untold("This computer offers no core.", error))
}

pub(super) fn untold(by_an_older_node: &str, error: noded_client::Error) -> wire::Error {
    match error {
        noded_client::Error::Failed { status: 404, .. } => {
            wire::Error::new(refusal::UNKNOWN_REQUEST, by_an_older_node)
        }
        kept_back @ noded_client::Error::Failed { status: 403, .. } => {
            backend::not_shown_here(kept_back)
        }
        error => refused(error),
    }
}

async fn held_since(
    node: &Node,
    blob: abi::BlobId,
) -> Result<Option<blob::contract::Holding>, wire::Error> {
    let roles = node.client.status().await.map_err(refused)?.roles;
    let target = roles
        .bound(abi::role::BLOBS)
        .map_err(|refusal| wire::Error::new(refusal.reason, refusal.sentence))?;
    let ask = abi::encode(&blob::contract::Query::Held { blob });
    let answer = backend::signed_query(
        &node.client,
        backend::Layer::Confirmed,
        &*node.signer(),
        &node.network,
        target,
        ask,
    )
    .await?;
    match abi::decode(&answer).map_err(host_fault)? {
        blob::contract::Reply::Held(holding) => Ok(holding),
        other => Err(host_fault(format!("the blobs program answered {other:?}"))),
    }
}

pub(in crate::runtime::kernel) async fn hold_codes(
    node: &Node,
    blobs: Vec<blob::contract::Entry>,
) -> Result<(), wire::Error> {
    {
        let roles = node.client.status().await.map_err(refused)?.roles;
        let target = roles
            .bound(abi::role::BLOBS)
            .map_err(|refusal| wire::Error::new(refusal.reason, refusal.sentence))?
            .clone();
        let op = blob::contract::Op::Put { blobs };
        let frame = (node.seat()?)
            .seated_frame(&node.client, &target, abi::encode(&op))
            .await?;
        let mut blocks = node.client.heads_kept().await.map_err(refused)?;
        let mut bundles = node.client.changes(&target).await.map_err(refused)?;
        node.client
            .catalog_put(frame.encode())
            .await
            .map_err(refused)?;
        let bundle = landed(node, &mut blocks, frame.body.id(), frame.body.until(), None).await?;
        drop(blocks);
        bundle_held(&mut bundles, bundle).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_is_put_under_the_kind_the_view_was_shown() {
        let id = abi::BlobId::Sha256([7; 32]);
        for kind in ["web", "program"] {
            let body = methods::BlobBody::Offered {
                blob: format!("sha256:{}", "07".repeat(32)),
                len: 9,
            };
            let kind = kind.to_owned();
            let blobs = vec![methods::NewBlob {
                kind: kind.clone(),
                body,
            }];
            let entry = blob::contract::Entry { id, kind, len: 9 };
            let put = offered_in(&methods::PutBlobs { blobs }).unwrap();
            assert_eq!(put, Some(vec![entry]));
        }
    }

    #[test]
    fn a_code_s_name_reads_as_the_blob_it_names() {
        let name = format!("sha256:{}", "07".repeat(32));
        let id = abi::BlobId::Sha256([7; 32]);
        assert_eq!(blob_named(&name).ok(), Some(id));
        assert!(blob_named("sha256:07").is_err());
    }
}
