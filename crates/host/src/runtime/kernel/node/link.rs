//! `link.read`: what a `duck://` link to a file or a blob holds, a range at a time, off the node its
//! chain names (`artifact::range`). No web address is fetched for a view: one that reads the chain
//! could send what it read out in the address it asks for.
use super::*;

pub(in crate::runtime::kernel) fn link_read(_node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask: methods::LinkAsk =
            wire::decode_asked(&ask).map_err(|_| malformed("link.read takes a LinkAsk"))?;
        if !artifact::serves(&ask.link) {
            return Err(malformed("only a duck:// file or blob is read"));
        }
        let limit = ask.limit.min(crate::backend::view_bytes());
        let ranged = artifact::range(ask.link, ask.offset, limit).await;
        Ok(wire::encode(&methods::LinkContent {
            status: ranged.status,
            content_type: Some(ranged.mime),
            total: ranged.total,
            body: ranged.body,
            next: ranged.next,
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_view_cannot_fetch_a_web_address() {
        let node = super::super::super::tests::fake_node(Vec::new());
        for link in [
            "https://example.com/?read=secret",
            "http://1.1.1.1/",
            "mailto:someone@example.com",
        ] {
            let ask = wire::encode(&methods::LinkAsk {
                link: link.into(),
                offset: 0,
                limit: 1,
            });
            let refused = link_read(node.node.clone(), ask).await.unwrap_err();
            assert_eq!(refused.code, refusal::MALFORMED_REQUEST, "{link}");
        }
    }
}
