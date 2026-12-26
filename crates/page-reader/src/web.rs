//! One web page read as a link preview reader does: each redirect a request of its own, so every
//! address it names is checked, and no more of an answer read than a page or a picture needs.
use std::future::Future;

use futures::StreamExt;
use futures::stream::BoxStream;
use url::Url;

use crate::{Page, Picture, page, picture};

const PAGE_BYTES: usize = 1 << 20;
const PICTURE_BYTES: usize = 8 << 20;
const REDIRECTS: usize = 20;

/// Where pages are opened: the internet, or a test's own answers.
pub(crate) trait Web: Sync {
    fn open(&self, at: &Url, accept: &'static str) -> impl Future<Output = Option<Answer>> + Send;
}

pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) location: Option<String>,
    pub(crate) content_type: String,
    pub(crate) pieces: BoxStream<'static, Result<Vec<u8>, ()>>,
}

pub(crate) struct Fetched {
    pub(crate) at: Url,
    pub(crate) content_type: String,
    pub(crate) body: Vec<u8>,
}

#[derive(Clone, Copy)]
enum Longer {
    Cut,
    Refused,
}

pub(crate) async fn read(web: &impl Web, address: &str) -> Option<Page> {
    let at = Url::parse(address).ok()?;
    let fetched = fetched(web, at, page::ACCEPT, PAGE_BYTES, Longer::Cut).await?;
    let tags = page::tags(&fetched)?;
    let picture = match tags.picture.and_then(|named| fetched.at.join(&named).ok()) {
        Some(at) => fetched_picture(web, at).await,
        None => None,
    };
    Some(Page {
        title: tags.title,
        description: tags.description,
        picture,
    })
}

async fn fetched_picture(web: &impl Web, at: Url) -> Option<Picture> {
    let limit = PICTURE_BYTES;
    let fetched = fetched(web, at, picture::ACCEPT, limit, Longer::Refused).await?;
    let drawn = tokio::task::spawn_blocking(move || picture::drawn_anew(&fetched.body));
    drawn.await.ok()?
}

async fn fetched(
    web: &impl Web,
    mut at: Url,
    accept: &'static str,
    limit: usize,
    longer: Longer,
) -> Option<Fetched> {
    for _ in 0..=REDIRECTS {
        let opens = open_to_anyone(at)?;
        let answer = web.open(&opens, accept).await?;
        if let 301 | 302 | 303 | 307 | 308 = answer.status {
            at = opens.join(&answer.location?).ok()?;
            continue;
        }
        if !(200..300).contains(&answer.status) {
            return None;
        }
        let body = body(answer.pieces, limit, longer).await?;
        return Some(Fetched {
            at: opens,
            content_type: answer.content_type,
            body,
        });
    }
    None
}

/// The address as it is asked: over `https://`, as a browser asks for what a page names over `http://`,
/// and with no name or password in it.
fn open_to_anyone(mut at: Url) -> Option<Url> {
    if at.scheme() == "http" {
        at.set_scheme("https").ok()?;
    }
    if at.scheme() != "https" {
        return None;
    }
    at.set_username("").ok()?;
    at.set_password(None).ok()?;
    let is_private = ducktape_artifact_fence::private(at.as_str());
    (!is_private).then_some(at)
}

async fn body(
    mut pieces: BoxStream<'static, Result<Vec<u8>, ()>>,
    limit: usize,
    longer: Longer,
) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(piece) = pieces.next().await {
        body.extend(piece.ok()?);
        if body.len() > limit {
            return match longer {
                Longer::Cut => {
                    body.truncate(limit);
                    Some(body)
                }
                Longer::Refused => None,
            };
        }
    }
    Some(body)
}
