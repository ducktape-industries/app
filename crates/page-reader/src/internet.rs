//! The internet as a page is read from it: one GET at a time, with no cookie, no account and no page it
//! came from, and never by a proxy, which would look a name up where this device cannot check it. A
//! name leads only to the public addresses it has, so one that names a machine of the person's own
//! network leads nowhere.
use std::net::SocketAddr;
use std::sync::Arc;

use futures::StreamExt;
use reqwest::Client;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderName, LOCATION};
use reqwest::redirect::Policy;
use url::Url;

use crate::web::{Answer, Web};

const READER: &str = "Mozilla/5.0 (compatible; ducktape-bot; link preview)";

pub(crate) struct Internet(Client);

impl Internet {
    pub(crate) fn new() -> Option<Self> {
        let client = Client::builder()
            .user_agent(READER)
            .https_only(true)
            .redirect(Policy::none())
            .no_proxy()
            .dns_resolver(Arc::new(PublicNames));
        client.build().ok().map(Self)
    }
}

impl Web for Internet {
    async fn open(&self, at: &Url, accept: &'static str) -> Option<Answer> {
        let asked = self.0.get(at.clone()).header(ACCEPT, accept);
        let answer = asked.send().await.ok()?;
        let header = |name: HeaderName| {
            let value = answer.headers().get(name)?;
            value.to_str().ok().map(str::to_owned)
        };
        let (location, content_type) = (header(LOCATION), header(CONTENT_TYPE));
        let status = answer.status().as_u16();
        let pieces = futures::stream::unfold(answer, |mut answer| async move {
            let piece = answer.chunk().await.map_err(drop).transpose()?;
            Some((piece.map(|piece| piece.to_vec()), answer))
        });
        Some(Answer {
            status,
            location,
            content_type: content_type.unwrap_or_default(),
            pieces: pieces.boxed(),
        })
    }
}

struct PublicNames;

impl Resolve for PublicNames {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let named = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public: Addrs = Box::new(public(named.collect()).into_iter());
            Ok(public)
        })
    }
}

pub(crate) fn public(mut named: Vec<SocketAddr>) -> Vec<SocketAddr> {
    named.retain(|at| ducktape_artifact_fence::reachable(at.ip()));
    named
}
