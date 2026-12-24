//! What Spotlight finds in what people wrote: the messages conversations' TextSearch and the pages
//! pages' Search find for the typed text, a page of each, read as rows with the links that open them.

use super::{NetworkSeat, RpcClient, signed_query};
use noded_client::wire::Layer;
use std::collections::BTreeMap;

/// One message or page a search found: what it reads as, what it sits in, and its link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub title: String,
    pub meta: String,
    pub link: String,
}

/// What one network's search of a text found: its messages and its pages, each in its program's
/// order, or why that program did not answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bodies {
    pub messages: Result<Vec<Found>, String>,
    pub pages: Result<Vec<Found>, String>,
}

const UNREAD: &str = "The node's answer did not read.";

pub async fn bodies(
    client: &RpcClient,
    seat: &NetworkSeat,
    chain: &str,
    reader: Option<u64>,
    text: &str,
) -> Bodies {
    let (messages, pages) = futures::join!(
        messages(client, seat, chain, reader, text),
        pages(client, seat, chain, reader, text),
    );
    Bodies { messages, pages }
}

/// The messages `reader` reads that hold every word of `text`, newest first, a page of them.
pub fn text_search(
    text: &str,
    reader: Option<u64>,
    after: Option<Vec<u8>>,
) -> conversations::Query {
    conversations::Query::TextSearch {
        text: text.to_owned(),
        viewer: reader
            .map(conversations::Principal::Account)
            .into_iter()
            .collect(),
        resource: None,
        page: conversations::PageRequest { after, limit: None },
    }
}

/// The labels conversations gives the messages found, every one in one page.
pub fn previews(rows: &[conversations::MsgRow]) -> conversations::Query {
    let paths: Vec<Vec<String>> = rows.iter().map(preview_path).collect();
    let limit = Some(paths.len() as u64);
    conversations::Query::LinkPreviews(store::labels::LinkPreviews {
        paths,
        page: conversations::PageRequest { after: None, limit },
    })
}

fn preview_path(row: &conversations::MsgRow) -> Vec<String> {
    let at = chat::address_of_root_key(&row.root_key);
    conversations::link::path(&at, Some(row.seq))
}

/// The link chat's Copy link gives a message: a room's own tail, else its conversation's path.
pub fn message_link(chain: &str, root_key: &str, seq: u64) -> Option<String> {
    let path = match chat::room_of(root_key) {
        Some(room) => vec![room, seq.to_string()],
        None => chat::conversation_path(&chat::address_of_root_key(root_key), seq),
    };
    let tail: Vec<&str> = path.iter().map(String::as_str).collect();
    ducklink::mint(chain, chat::PROGRAM, &tail)
}

/// The messages found as rows: each titled by conversations' label, else its first line.
pub fn messages_found(
    chain: &str,
    rows: &[conversations::MsgRow],
    labels: Vec<store::labels::Labelled>,
) -> Vec<Found> {
    let labels: BTreeMap<Vec<String>, String> = (labels.into_iter())
        .filter_map(|(path, label)| Some((path, label?)))
        .collect();
    let found = |row: &conversations::MsgRow| {
        let title = labels
            .get(&preview_path(row))
            .cloned()
            .unwrap_or_else(|| first_line(&row.text));
        Some(Found {
            title,
            meta: String::new(),
            link: message_link(chain, &row.root_key, row.seq)?,
        })
    };
    rows.iter().filter_map(found).collect()
}

/// The pages of `place` whose title or a block holds every word of `text`, a page of them.
pub fn page_search(place: pages::Place, text: &str, after: Option<Vec<u8>>) -> pages::Query {
    pages::Query::Search {
        place,
        text: text.to_owned(),
        list: pages::PageRequest { after, limit: None },
    }
}

/// A page found as a row: the block that holds the words under its page's title, or the page
/// itself when its title holds them.
pub fn page_found(chain: &str, hit: &pages::Hit) -> Option<Found> {
    let page = hit.page.id.to_string();
    let (title, meta, link) = match (&hit.block, hit.in_title) {
        (Some(block), false) => {
            let link = ducklink::mint(chain, pages::PROGRAM, &[&page, &block.id.to_string()]);
            (first_line(&block.text), hit.title.clone(), link)
        }
        _ => {
            let link = ducklink::mint(chain, pages::PROGRAM, &[&page]);
            (hit.title.clone(), String::new(), link)
        }
    };
    Some(Found {
        title,
        meta,
        link: link?,
    })
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

async fn messages(
    client: &RpcClient,
    seat: &NetworkSeat,
    chain: &str,
    reader: Option<u64>,
    text: &str,
) -> Result<Vec<Found>, String> {
    let mut after = None;
    let rows = loop {
        let asked = text_search(text, reader, after);
        let (rows, next) = match asked_of(client, seat, conversations::PROGRAM, &asked).await? {
            conversations::Reply::TextHits(hits) => (hits.items, hits.next),
            _ => return Err(UNREAD.into()),
        };
        after = past_no_hits(&rows, next);
        if after.is_none() {
            break rows;
        }
    };
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let labels = match asked_of(client, seat, conversations::PROGRAM, &previews(&rows)).await? {
        conversations::Reply::LinkPreviews(labels) => labels.items,
        _ => return Err(UNREAD.into()),
    };
    Ok(messages_found(chain, &rows, labels))
}

async fn pages(
    client: &RpcClient,
    seat: &NetworkSeat,
    chain: &str,
    reader: Option<u64>,
    text: &str,
) -> Result<Vec<Found>, String> {
    let places = reader.map(pages::Place::Home).into_iter();
    let places: Vec<pages::Place> = places.chain([pages::Place::Shared]).collect();
    let asks = places.into_iter().map(|place| async move {
        let mut after = None;
        loop {
            let asked = page_search(place.clone(), text, after);
            let (found, next) = match asked_of(client, seat, pages::PROGRAM, &asked).await? {
                pages::Reply::Hits(hits) => (hits.items, hits.next),
                _ => return Err(UNREAD.to_owned()),
            };
            after = past_no_hits(&found, next);
            if after.is_none() {
                return Ok(found);
            }
        }
    });
    let mut found = Vec::new();
    for hits in futures::future::join_all(asks).await {
        found.extend(hits?.iter().filter_map(|hit| page_found(chain, hit)));
    }
    Ok(found)
}

fn past_no_hits<H>(found: &[H], next: Option<Vec<u8>>) -> Option<Vec<u8>> {
    next.filter(|_| found.is_empty())
}

async fn asked_of<R: borsh::BorshDeserialize>(
    client: &RpcClient,
    seat: &NetworkSeat,
    program: &str,
    query: &impl borsh::BorshSerialize,
) -> Result<R, String> {
    let signer = seat.query_signer();
    let bytes = signed_query(
        client,
        Layer::Preconfirmed,
        &*signer,
        seat.network(),
        program,
        abi::encode(query),
    )
    .await
    .map_err(|error| error.message)?;
    abi::decode::<R>(&bytes).map_err(|_| UNREAD.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: &str = "duckpond-725bcad1";

    fn row(root_key: &str, seq: u64, text: &str) -> conversations::MsgRow {
        conversations::MsgRow {
            root_key: root_key.to_owned(),
            seq,
            text: text.to_owned(),
            ..conversations::MsgRow::by(conversations::Principal::Account(15))
        }
    }

    fn block(id: u64, text: &str) -> pages::PageBlock {
        pages::PageBlock {
            id,
            parent: None,
            pos: Vec::new(),
            kind: pages::Kind::Paragraph,
            text: text.to_owned(),
            marks: Vec::new(),
            checked: false,
            rev: 1,
            by: 15,
        }
    }

    fn hit(page: u64, title: &str, in_title: bool, found: Option<pages::PageBlock>) -> pages::Hit {
        pages::Hit {
            page: pages::Page {
                id: page,
                place: pages::Place::Shared,
                parent: None,
                by: 15,
                made: 1,
                seq: 1,
            },
            title: title.to_owned(),
            in_title,
            block: found,
        }
    }

    #[test]
    fn a_text_is_searched_as_the_reader_and_with_no_account_as_no_one() {
        let conversations::Query::TextSearch {
            text,
            viewer,
            resource,
            page,
        } = text_search("ship it", Some(21), None)
        else {
            panic!("a text search");
        };
        assert_eq!(text, "ship it");
        assert_eq!(viewer, vec![conversations::Principal::Account(21)]);
        assert_eq!(resource, None);
        assert_eq!(page, conversations::PageRequest::default());
        let conversations::Query::TextSearch { viewer, .. } = text_search("ship", None, None)
        else {
            panic!("a text search");
        };
        assert!(viewer.is_empty());
    }

    #[test]
    fn a_page_of_no_hits_is_read_past_from_where_it_ended() {
        let on = Some(b"on".to_vec());
        let after = past_no_hits::<conversations::MsgRow>(&[], on.clone());
        let conversations::Query::TextSearch { page, .. } = text_search("ship", None, after) else {
            panic!("a text search");
        };
        assert_eq!(page.after, on);
        let general = chat::room("general").key();
        assert_eq!(past_no_hits(&[row(&general, 1, "ship")], on), None);
        assert_eq!(past_no_hits::<pages::Hit>(&[], None), None);
    }

    #[test]
    fn every_message_found_asks_its_label_in_one_page() {
        let rows = [
            row(&chat::room("design").key(), 7, "a"),
            row("ducktape-industries/task task 1408", 3, "b"),
        ];
        let conversations::Query::LinkPreviews(asked) = previews(&rows) else {
            panic!("link previews");
        };
        assert_eq!(asked.page.limit, Some(2));
        assert_eq!(
            asked.paths[0],
            ["@ducktape-industries", "chat", "room", "design", "7"]
        );
        assert_eq!(
            asked.paths[1],
            ["@ducktape-industries", "task", "task", "1408", "3"]
        );
    }

    #[test]
    fn a_message_links_as_chat_copies_it() {
        let room = chat::room("design").key();
        assert_eq!(
            message_link(CHAIN, &room, 7),
            ducklink::mint(CHAIN, chat::PROGRAM, &["design", "7"])
        );
        let task = "ducktape-industries/task task 1408";
        let at = chat::conversation_path(&chat::address_of_root_key(task), 3);
        let tail: Vec<&str> = at.iter().map(String::as_str).collect();
        assert_eq!(
            message_link(CHAIN, task, 3),
            ducklink::mint(CHAIN, chat::PROGRAM, &tail)
        );
        assert_eq!(message_link("", &room, 7), None);
    }

    #[test]
    fn a_message_reads_as_its_label_else_its_first_line() {
        let room = chat::room("design").key();
        let rows = [row(&room, 7, "\n ship it\nnow"), row(&room, 8, "later")];
        let labels = vec![
            (preview_path(&rows[0]), None),
            (
                preview_path(&rows[1]),
                Some("#design · orthory: later".to_owned()),
            ),
        ];
        let found = messages_found(CHAIN, &rows, labels);
        assert_eq!(found[0].title, "ship it");
        assert_eq!(found[1].title, "#design · orthory: later");
        assert_eq!(found[1].link, message_link(CHAIN, &room, 8).unwrap());
    }

    #[test]
    fn a_page_is_searched_in_its_place_with_the_programs_own_page() {
        let pages::Query::Search { place, text, list } =
            page_search(pages::Place::Home(21), "plan", None)
        else {
            panic!("a page search");
        };
        assert_eq!(place, pages::Place::Home(21));
        assert_eq!(text, "plan");
        assert_eq!(list, pages::PageRequest::default());
    }

    #[test]
    fn a_page_found_by_a_block_opens_the_block_and_one_found_by_its_title_opens_the_page() {
        let in_block = hit(42, "Plans", false, Some(block(7, "ship the\nsearch")));
        assert_eq!(
            page_found(CHAIN, &in_block),
            Some(Found {
                title: "ship the".into(),
                meta: "Plans".into(),
                link: ducklink::mint(CHAIN, pages::PROGRAM, &["42", "7"]).unwrap(),
            })
        );
        let in_title = hit(42, "Search plans", true, None);
        assert_eq!(
            page_found(CHAIN, &in_title),
            Some(Found {
                title: "Search plans".into(),
                meta: String::new(),
                link: ducklink::mint(CHAIN, pages::PROGRAM, &["42"]).unwrap(),
            })
        );
    }
}
