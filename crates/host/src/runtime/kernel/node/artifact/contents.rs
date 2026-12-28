//! What a program keeps at one of its own links: the program says which blobs hold it (`store::contents`), and the
//! bytes come from the blobs, each checked by its own id.
use super::super::Node;
use super::*;
use borsh_json::Interface;
use serde_json::Value;
use store::contents::{LinkedContents, Span, query, read};

#[derive(Debug, PartialEq)]
pub(super) struct Held {
    /// The program's own name for what stands there: another once it changes.
    pub(super) version: Vec<u8>,
    pub(super) size: u64,
    pub(super) bytes: Vec<u8>,
}

/// Whether a program so asked gives what stands at its links.
pub(super) fn is_given_by(interface: &Interface) -> bool {
    names_its_blobs(interface) || older::is_given_by(interface)
}

fn names_its_blobs(interface: &Interface) -> bool {
    interface.encode_query(&query(&[], 0, 0)).is_ok()
}

/// `len` bytes from `offset` of what `program` keeps at `path`; `None` where nothing stands there.
pub(super) async fn held(
    node: &Node,
    program: &str,
    path: &[String],
    offset: u64,
    len: u64,
) -> Result<Option<Held>, Read> {
    let interface = node.interface(program).await;
    let interface = interface.map_err(|fetch| unasked(program, &fetch))?;
    let interface = interface.ok_or_else(|| misanswered(program))?;
    let interface = &interface;
    let ask = move |asked: Value| async move {
        let answered = node.asked(program, interface, &asked).await;
        answered
            .map_err(failed)?
            .ok_or_else(|| misanswered(program))
    };
    if !names_its_blobs(interface) {
        return older::held(&ask, program, path, offset, len).await;
    }
    let answered = read(&ask(query(path, offset, len)).await?);
    let Some(there) = answered.ok_or_else(|| misanswered(program))? else {
        return Ok(None);
    };
    let blobs = |ids: Vec<abi::BlobId>| kept(node, ids);
    held_in(&blobs, program, there, offset, len).await.map(Some)
}

pub(super) async fn held_in<Kepting>(
    blobs: &impl Fn(Vec<abi::BlobId>) -> Kepting,
    program: &str,
    there: LinkedContents,
    offset: u64,
    len: u64,
) -> Result<Held, Read>
where
    Kepting: std::future::Future<Output = Vec<(abi::BlobId, Kept)>>,
{
    let bytes = bytes_of(blobs, &there.spans).await?;
    let asked = len.min(there.size.saturating_sub(offset));
    let is_whole = bytes.len() as u64 == asked;
    match is_whole {
        true => Ok(Held {
            version: there.version,
            size: there.size,
            bytes,
        }),
        false => Err(misanswered(program)),
    }
}

async fn bytes_of<Kepting>(
    blobs: &impl Fn(Vec<abi::BlobId>) -> Kepting,
    spans: &[Span],
) -> Result<Vec<u8>, Read>
where
    Kepting: std::future::Future<Output = Vec<(abi::BlobId, Kept)>>,
{
    let spanned: std::collections::BTreeSet<_> = spans.iter().map(|span| span.blob).collect();
    let read: std::collections::BTreeMap<_, _> =
        (blobs(spanned.into_iter().collect()).await.into_iter()).collect();
    let mut bytes = Vec::new();
    for span in spans {
        let blob = match read.get(&span.blob) {
            Some(Ok(blob)) => blob,
            Some(Err(fetch)) => return Err(unread(&span.blob, fetch)),
            None => return Err(not_read(&span.blob)),
        };
        let from = usize::try_from(span.from).ok();
        let to = usize::try_from(span.from.saturating_add(span.len)).ok();
        let within = from.zip(to).and_then(|(from, to)| blob.get(from..to));
        bytes.extend_from_slice(within.ok_or_else(|| too_short(&span.blob))?);
    }
    Ok(bytes)
}

fn unasked(program: &str, fetch: &crate::backend::blobs::Fetch) -> Read {
    match fetch {
        crate::backend::blobs::Fetch::Unreachable(why) => unreached(format!(
            "how {program} is asked did not read: {}",
            why.of(Tongue::English)
        )),
        fetch => said(502, fetch.said()),
    }
}

fn too_short(id: &abi::BlobId) -> Read {
    let id = abi::hex(id.digest());
    said(
        502,
        phrase(
            format!("Blob {id} is shorter than its file says."),
            format!("블롭 {id}이(가) 파일에 적힌 길이보다 짧습니다."),
        ),
    )
}

pub(super) fn misanswered(program: &str) -> Read {
    said(
        502,
        phrase(
            format!("{program} answered this address in a shape this app does not read."),
            format!("{program}이(가) 이 주소에 대해 이 앱이 읽지 못하는 형태로 답했습니다."),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(at: u8) -> abi::BlobId {
        abi::BlobId::Sha256([at; 32])
    }

    fn span(at: u8, from: u64, len: u64) -> Span {
        Span {
            blob: blob(at),
            from,
            len,
        }
    }

    fn there(size: u64, spans: Vec<Span>) -> LinkedContents {
        LinkedContents {
            version: vec![9],
            size,
            spans,
        }
    }

    async fn read_of(
        there: LinkedContents,
        offset: u64,
        len: u64,
    ) -> (Result<Held, u16>, Vec<abi::BlobId>) {
        let asked = std::sync::Mutex::new(Vec::new());
        let blobs = |ids: Vec<abi::BlobId>| {
            asked.lock().unwrap().extend(ids.clone());
            let read = ids.into_iter().map(|id| match id {
                gone if gone == blob(3) => (id, Err(crate::backend::blobs::Fetch::NotHeld)),
                _ => (id, Ok(vec![id.digest()[0]; 4].into())),
            });
            std::future::ready(read.collect::<Vec<_>>())
        };
        let read = held_in(&blobs, "files", there, offset, len).await;
        (
            read.map_err(|read| read.status),
            asked.into_inner().unwrap(),
        )
    }

    #[tokio::test]
    async fn a_range_is_put_together_from_its_spans_and_a_blob_of_several_is_asked_for_once() {
        let spans = vec![span(1, 3, 1), span(2, 0, 2), span(1, 0, 1)];
        let (held, asked) = read_of(there(9, spans), 3, 4).await;
        let whole = Held {
            version: vec![9],
            size: 9,
            bytes: vec![1, 2, 2, 1],
        };
        assert_eq!((held, asked), (Ok(whole), vec![blob(1), blob(2)]));
        let (past, _) = read_of(there(9, Vec::new()), 12, 4).await;
        assert_eq!(past.map(|held| held.bytes), Ok(Vec::new()));
    }

    #[tokio::test]
    async fn what_is_shorter_than_its_program_says_or_not_held_is_no_answer() {
        for (spans, status) in [
            (vec![span(1, 0, 3)], 502),
            (vec![span(1, 2, 4)], 502),
            (vec![span(3, 0, 4)], 404),
        ] {
            let (refused, _) = read_of(there(4, spans), 0, u64::MAX).await;
            assert_eq!(refused, Err(status));
        }
    }
}
