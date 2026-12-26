//! What Spotlight finds in what people wrote: the messages conversations' TextSearch and the pages
//! pages' Search find for the typed text, a page of each, read as rows that begin at the first word
//! found, with the links that open them.

use super::{NetworkSeat, RpcClient, signed_query};
use noded_client::wire::Layer;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// One message or page a search found: what it reads as, what it sits in and who wrote it, and its
/// link.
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

/// Where a message was said and who said it: what conversations titles its preview by, the same for
/// every message that shares both.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Origin {
    root_key: String,
    author: conversations::Principal,
}

impl Origin {
    fn of(row: &conversations::MsgRow) -> Self {
        Self {
            root_key: row.root_key.clone(),
            author: row.author.clone(),
        }
    }
}

/// The preview of one message of each origin among `rows`, for its title alone.
pub fn origins(rows: &[conversations::MsgRow]) -> BTreeMap<Origin, conversations::Query> {
    let preview = |row: &conversations::MsgRow| {
        let at = chat::address_of_root_key(&row.root_key);
        conversations::Query::LinkPreview {
            path: conversations::link::path(&at, Some(row.seq)),
            lines: 0,
        }
    };
    (rows.iter())
        .map(|row| (Origin::of(row), preview(row)))
        .collect()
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

/// Each mention `text` writes, as `<@21>`: where it stands and the account it calls.
fn mentions(text: &str) -> Vec<(Range<usize>, u64)> {
    const OPENS: &str = "<@";
    const ENDS: char = '>';
    let written = |(at, _): (usize, &str)| {
        let (account, _) = text[at + OPENS.len()..].split_once(ENDS)?;
        let end = at + OPENS.len() + account.len() + ENDS.len_utf8();
        Some((at..end, account.parse().ok()?))
    };
    text.match_indices(OPENS).filter_map(written).collect()
}

/// The accounts that what `rows` say mentions.
pub fn mentioned(rows: &[conversations::MsgRow]) -> BTreeSet<u64> {
    (rows.iter())
        .flat_map(|row| mentions(&row.text))
        .map(|(_, account)| account)
        .collect()
}

/// `text` with the accounts it mentions by their `names`.
fn with_names(text: &str, names: &BTreeMap<u64, String>) -> String {
    let mut read = String::with_capacity(text.len());
    let mut from = 0;
    for (at, account) in mentions(text) {
        let numbered = || format!("account {account}");
        let name = names.get(&account).cloned().unwrap_or_else(numbered);
        read.push_str(&text[from..at.start]);
        read.push('@');
        read.push_str(&name);
        from = at.end;
    }
    read.push_str(&text[from..]);
    read
}

/// The messages found for `text` as rows, each beside what `origins` calls its own, with the
/// accounts they mention by their `names`.
pub fn messages_found(
    chain: &str,
    text: &str,
    rows: &[conversations::MsgRow],
    origins: &BTreeMap<Origin, String>,
    names: &BTreeMap<u64, String>,
) -> Vec<Found> {
    let found = |row: &conversations::MsgRow| {
        Some(Found {
            title: from_the_word_found(&with_names(&row.text, names), text),
            meta: origins.get(&Origin::of(row)).cloned().unwrap_or_default(),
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

/// A page found for `text` as a row: the block that holds the words beside its page's title, or the
/// page itself when its title holds them.
pub fn page_found(chain: &str, text: &str, hit: &pages::Hit) -> Option<Found> {
    let page = hit.page.id.to_string();
    let (title, meta, link) = match (&hit.block, hit.in_title) {
        (Some(block), false) => {
            let link = ducklink::mint(chain, pages::PROGRAM, &[&page, &block.id.to_string()]);
            let title = from_the_word_found(&block.text, text);
            (title, hit.title.clone(), link)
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

/// `body` from the first word of it that `text` found, as long as a line of a preview is.
fn from_the_word_found(body: &str, text: &str) -> String {
    let (line, _) = ::words::excerpt(body, &::words::search_terms(text));
    program::preview::first_lines(&line, 1).concat()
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
    let asks = origins(&rows)
        .into_iter()
        .map(|(origin, asked)| async move {
            match asked_of(client, seat, conversations::PROGRAM, &asked).await? {
                conversations::Reply::LinkPreview(preview) => Ok((origin, preview)),
                _ => Err(UNREAD.to_owned()),
            }
        });
    let signer = seat.query_signer();
    let signer = &*signer;
    let ask = |ask| async move {
        let answer = noded_client::identity::ask(client, seat.network(), ask, signer).await;
        answer.ok()
    };
    let mentioned = mentioned(&rows);
    let (origins, names) = futures::join!(
        futures::future::try_join_all(asks),
        super::identity::names(&mentioned, ask),
    );
    let origins = (origins?.into_iter())
        .filter_map(|(origin, preview)| Some((origin, preview?.title)))
        .collect();
    Ok(messages_found(chain, text, &rows, &origins, &names))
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
        found.extend(hits?.iter().filter_map(|hit| page_found(chain, text, hit)));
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
    fn where_messages_stand_is_asked_once_for_all_of_an_author_in_a_conversation() {
        let design = chat::room("design").key();
        let task = "ducktape-industries/task task 1408";
        let by_another = conversations::MsgRow {
            author: conversations::Principal::Account(18),
            ..row(&design, 9, "c")
        };
        let rows = [
            row(&design, 7, "a"),
            row(&design, 8, "b"),
            by_another,
            row(task, 3, "d"),
        ];
        let asked = origins(&rows);
        assert_eq!(asked.len(), 3);
        let conversations::Query::LinkPreview { path, lines } = &asked[&Origin::of(&rows[3])]
        else {
            panic!("a link preview");
        };
        assert_eq!(path, &["@ducktape-industries", "task", "task", "1408", "3"]);
        assert_eq!(*lines, 0);
        assert!(origins(&[]).is_empty());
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
    fn a_message_reads_from_the_word_found_beside_where_it_was_said_and_by_whom() {
        let room = chat::room("design").key();
        let long = "Good morning all, before the call today:\nthe Launch list is ready";
        let rows = [
            row(&room, 7, long),
            row(&chat::room("quiet").key(), 8, "launch"),
        ];
        let origins = BTreeMap::from([(Origin::of(&rows[0]), "#design · orthory".to_owned())]);
        let found = messages_found(CHAIN, "launch", &rows, &origins, &BTreeMap::new());
        assert_eq!(found[0].title, "…Launch list is ready");
        assert_eq!(found[0].meta, "#design · orthory");
        assert_eq!(found[0].link, message_link(CHAIN, &room, 7).unwrap());
        assert_eq!((&*found[1].title, &*found[1].meta), ("launch", ""));
    }

    #[test]
    fn whom_a_message_mentions_is_read_by_name() {
        let room = chat::room("design").key();
        let quoted = "Quoted message from ada (duck://a/chat/design/3): <@21> ships the launch";
        let rows = [
            row(&room, 7, "Ask <@21> about a < b, <@all> and the launch"),
            row(&room, 8, "Hold it: the launch waits for <@99>"),
            row(&room, 9, quoted),
        ];
        assert_eq!(mentioned(&rows), BTreeSet::from([21, 99]));
        let names = BTreeMap::from([(21, "tech".to_owned())]);
        let titles = |text: &str| -> Vec<String> {
            (messages_found(CHAIN, text, &rows, &BTreeMap::new(), &names).into_iter())
                .map(|found| found.title)
                .collect()
        };
        let asked = titles("ask");
        assert_eq!(asked[0], "Ask @tech about a < b, <@all> and the launch");
        assert_eq!(titles("launch")[1], "…launch waits for @account 99");
        let ships = titles("ada");
        let source = "…ada (duck://a/chat/design/3): @tech ships the launch";
        assert_eq!(ships[2], source);
    }

    #[test]
    fn a_voice_found_by_what_it_says_reads_as_that_and_not_as_its_file() {
        let room = chat::room("design").key();
        let voice = conversations::MsgRow {
            blocks: vec![conversations::Block::paragraph("Voice message.ogg")],
            ..row(&room, 7, "Can you hear the launch, <@21>?")
        };
        let names = BTreeMap::from([(21, "tech".to_owned())]);
        let found = messages_found(CHAIN, "hear", &[voice], &BTreeMap::new(), &names);
        assert_eq!(found[0].title, "…hear the launch, @tech?");
    }

    #[test]
    fn a_long_message_is_read_as_far_as_a_line_goes() {
        let room = chat::room("design").key();
        let rows = [row(&room, 7, &"launch day ".repeat(2000))];
        let found = messages_found(CHAIN, "launch", &rows, &BTreeMap::new(), &BTreeMap::new());
        assert!(found[0].title.chars().count() < 1000);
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
        let in_block = hit(42, "Plans", false, Some(block(7, "we ship\nthe search")));
        assert_eq!(
            page_found(CHAIN, "search", &in_block),
            Some(Found {
                title: "…search".into(),
                meta: "Plans".into(),
                link: ducklink::mint(CHAIN, pages::PROGRAM, &["42", "7"]).unwrap(),
            })
        );
        let in_title = hit(42, "Search plans", true, None);
        assert_eq!(
            page_found(CHAIN, "search", &in_title),
            Some(Found {
                title: "Search plans".into(),
                meta: String::new(),
                link: ducklink::mint(CHAIN, pages::PROGRAM, &["42"]).unwrap(),
            })
        );
    }
}
