//! What the connected node offers its network through the typed Chain methods: its catalog of
//! first-party apps, every blob its pack holds, and the core its release channel has. What a view
//! adds of them the seated key puts: a blobs Put the node fills itself, answered once held.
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

pub(in crate::runtime::kernel) fn catalog_put(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::OpCatalogPut::decode_request(&ask).map_err(malformed)?;
        let blobs = ask.codes.iter().map(entry);
        hold_codes(&node, blobs.collect::<Result<_, _>>()?).await?;
        Ok(methods::OpCatalogPut::encode_reply(&()))
    })
}

fn entry(code: &methods::catalog::CatalogCode) -> Result<blob::contract::Entry, wire::Error> {
    let kind = match code.kind.as_str() {
        "" => ::programs::CODE_KIND,
        listed => listed,
    };
    Ok(blob::contract::Entry {
        id: blob_named(&code.code)?,
        kind: kind.to_owned(),
        len: code.len,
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

/// One binary of the offered core onto the network. The node takes it to its disk before the put is
/// signed, since a signed frame lands within a window of blocks a download may outlast.
pub(in crate::runtime::kernel) fn core_put(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let named = methods::OpCorePut::decode_request(&ask).map_err(malformed)?;
        let blob = blob_named(&named)?;
        let is_held = held_since(&node, blob).await?.is_some();
        if !is_held {
            let offer = offered_core(&node, vec![blob]).await?;
            let mut binaries = offer
                .platforms
                .iter()
                .flat_map(|platform| [platform.node, platform.halo]);
            let binary = binaries.find(|binary| binary.blob == blob).ok_or_else(|| {
                let moved = "The release channel offers another version by now. Check again.";
                wire::Error::new(abi::reason::NOT_FOUND, moved)
            })?;
            let header = blob::header(noded::CORE_KIND, binary.len).len() as u64;
            let entry = blob::contract::Entry {
                id: blob,
                kind: noded::CORE_KIND.to_owned(),
                len: header + binary.len,
            };
            hold_codes(&node, vec![entry]).await?;
        }
        Ok(methods::OpCorePut::encode_reply(&()))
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
    fn a_blob_is_put_under_the_kind_the_view_was_shown_and_as_a_programs_code_where_it_says_none() {
        let id = abi::BlobId::Sha256([7; 32]);
        for (said, put) in [("web", "web"), ("program", "program"), ("", "program")] {
            let code = methods::catalog::CatalogCode {
                code: blob_name(&id),
                len: 9,
                kind: said.into(),
            };
            let expected = blob::contract::Entry {
                id,
                kind: put.into(),
                len: 9,
            };
            assert_eq!(entry(&code).unwrap(), expected, "{said:?}");
        }
    }

    #[test]
    fn a_code_name_reads_back_as_the_blob_it_names() {
        let id = abi::BlobId::Sha256([7; 32]);
        assert_eq!(super::blob_named(&super::blob_name(&id)).ok(), Some(id));
        assert!(super::blob_named("sha256:07").is_err());
    }
}
