//! The connected node's catalog of first-party apps through the typed Chain method, and the put of
//! the code of the apps a view adds from the node's archive: a blobs Put the seated key signs and
//! the node fills from its catalog, answered once the network holds the bundle.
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
            .map_err(|error| match error {
                noded_client::Error::Failed { status: 404, .. } => wire::Error::new(
                    refusal::UNKNOWN_REQUEST,
                    "This node offers no catalog of apps.",
                ),
                error => refused(error),
            })?;
        let page = methods::catalog::CatalogPage {
            offered: page.offered.into_iter().map(offered).collect(),
            next: page.next,
        };
        Ok(methods::ChainCatalog::encode_reply(&page))
    })
}

pub(in crate::runtime::kernel) fn catalog_put(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::OpCatalogPut::decode_request(&ask).map_err(malformed)?;
        let blobs = ask
            .codes
            .iter()
            .map(|code| {
                Ok(blob::contract::Entry {
                    id: blob_named(&code.code)?,
                    kind: ::programs::CODE_KIND.to_owned(),
                    len: code.len,
                })
            })
            .collect::<Result<Vec<_>, wire::Error>>()?;
        hold_codes(&node, blobs).await?;
        Ok(methods::OpCatalogPut::encode_reply(&()))
    })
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
        let mut blocks = node.client.changes(noded::RECENT).await.map_err(refused)?;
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
    #[test]
    fn a_code_name_reads_back_as_the_blob_it_names() {
        let id = abi::BlobId::Sha256([7; 32]);
        assert_eq!(super::blob_named(&super::blob_name(&id)).ok(), Some(id));
        assert!(super::blob_named("sha256:07").is_err());
    }
}
