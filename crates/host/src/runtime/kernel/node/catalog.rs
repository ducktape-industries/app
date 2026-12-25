//! What the connected node offers its network through the typed Chain methods: its catalog of
//! first-party apps, every blob its pack holds, and the core its release channel has. What a view
//! puts of them (`op.put` of `BlobBody::Offered`) the seated key signs and the node fills itself.
use super::*;

pub(in crate::runtime::kernel) fn catalog(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::ChainCatalog::decode_request(&ask).map_err(malformed)?;
        let asked = noded::CatalogAsk {
            after: ask.after,
            limit: ask.limit,
        };
        let page = node
            .client
            .catalog(&asked)
            .await
            .map_err(|error| unknown_to("This node offers no catalog of apps.", error))?;
        let page = methods::catalog::CatalogPage {
            offered: page.offered.into_iter().map(offered).collect(),
            next: page.next,
        };
        Ok(methods::ChainCatalog::encode_reply(&page))
    })
}

pub(in crate::runtime::kernel) fn pack(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::ChainPacked::decode_request(&ask).map_err(malformed)?;
        let asked = noded::CatalogAsk {
            after: ask.after,
            limit: ask.limit,
        };
        let page =
            node.client.pack(&asked).await.map_err(|error| {
                unknown_to("This node does not say what its pack holds.", error)
            })?;
        let page = methods::catalog::PackPage {
            packed: page.packed.iter().filter_map(packed).collect(),
            next: page.next,
        };
        Ok(methods::ChainPacked::encode_reply(&page))
    })
}

fn packed(held: &abi::open::Open<noded::Packed>) -> Option<methods::catalog::Packed> {
    let read = held.read();
    if read.is_none() {
        tracing::warn!(target: "ducktape::app", "a blob this node's pack lists does not read here");
    }
    let held = read?;
    Some(methods::catalog::Packed {
        name: held.name,
        kind: held.kind,
        blob: blob_name(&held.blob),
        len: held.len,
    })
}

pub(in crate::runtime::kernel) fn core(node: Node, _: Vec<u8>) -> Answered {
    Box::pin(async move {
        let offer = offered_core(&node, Vec::new()).await?;
        let binary = |binary: &noded::CoreBinary| methods::catalog::CoreBinary {
            blob: blob_name(&binary.blob),
            len: binary.len,
        };
        let platforms = offer.platforms.iter().map(|platform| {
            let name = platform.name.clone();
            methods::catalog::CorePlatform {
                name,
                node: binary(&platform.node),
                halo: binary(&platform.halo),
            }
        });
        Ok(methods::ChainCore::encode_reply(
            &methods::catalog::CoreOffer {
                node: offer.node,
                executes: offer.executes,
                commit: offer.commit.as_ref().map(blob_name),
                platforms: platforms.collect(),
            },
        ))
    })
}

pub(in crate::runtime::kernel) fn core_source(node: Node, _: Vec<u8>) -> Answered {
    Box::pin(async move {
        let source = node.client.core_source().await;
        let source = source
            .map_err(|error| unknown_to("This node does not say where its core is from.", error))?
            .source;
        let source = source.map(|source| source.bytes().to_vec());
        Ok(methods::ChainCoreSource::encode_reply(&source))
    })
}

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
        .partition(|entry| entry.kind == methods::catalog::CORE);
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
    offer.map_err(|error| unknown_to("This node offers no core.", error))
}

fn unknown_to(words: &str, error: noded_client::Error) -> wire::Error {
    match error {
        noded_client::Error::Failed { status: 404, .. } => {
            wire::Error::new(refusal::UNKNOWN_REQUEST, words)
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

fn offered(app: noded::Offered) -> methods::catalog::Offered {
    methods::catalog::Offered {
        id: app.id,
        title: app.title,
        summary: app.summary,
        roles: app.roles,
        view: app.view,
        founded: app.founded,
        required: app.required,
        needs: app.needs,
        needed_by: app.needed_by,
        code: blob_name(&app.code),
        code_len: app.code_len,
        params: app.params,
    }
}

fn blob_name(id: &abi::BlobId) -> String {
    let hash = match id {
        abi::BlobId::Sha256(_) => "sha256",
        abi::BlobId::Sha1(_) => "sha1",
    };
    format!("{hash}:{}", abi::hex(id.digest()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_is_put_under_the_kind_the_view_was_shown() {
        let id = abi::BlobId::Sha256([7; 32]);
        for kind in ["web", "program"] {
            let body = methods::BlobBody::Offered {
                blob: blob_name(&id),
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
    fn a_code_name_reads_back_as_the_blob_it_names() {
        let id = abi::BlobId::Sha256([7; 32]);
        assert_eq!(super::blob_named(&super::blob_name(&id)).ok(), Some(id));
        assert!(super::blob_named("sha256:07").is_err());
    }
}
