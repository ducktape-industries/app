//! Code colouring: each language's tree-sitter grammar is an import-free module (`grammars/`) the index the app carries
//! names by blob id (`code/grammars.json`); the connected node serves it once, the cache keeps it by id, the runner keeps it
//! (`ViewRunner::module`), and its `highlight` export answers a text's spans by capture name.
#[cfg(feature = "ui")]
pub mod palette;

use crate::backend::RpcClient;
use crate::backend::views::{self, Fetch};
use crate::contract::KeptModule;
use sha2::Digest as _;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use tokio::sync::OnceCell;

/// What reading a text's spans came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// Its spans.
    Spans(Arc<[Span]>),
    /// No grammar reads its language, the network holds no module for it, or the module fails: it is drawn plain.
    Plain,
    /// No node answered: nothing is known yet, and the next draw asks again.
    Unreached,
}

/// A run of a text its grammar captured, by the capture's name (`keyword`, `string.special`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub capture: Arc<str>,
}

#[derive(serde::Deserialize)]
struct Index {
    languages: Vec<Grammar>,
}

#[derive(serde::Deserialize)]
struct Grammar {
    language: String,
    names: Vec<String>,
    module: String,
}

fn index() -> &'static HashMap<String, abi::BlobId> {
    static INDEX: OnceLock<HashMap<String, abi::BlobId>> = OnceLock::new();
    INDEX.get_or_init(|| read_index(include_str!("code/grammars.json")))
}

fn read_index(json: &str) -> HashMap<String, abi::BlobId> {
    let index: Index = serde_json::from_str(json).expect("the grammar index the app carries");
    let mut named = HashMap::new();
    for grammar in index.languages {
        let digest = noded_client::hex::hex_decode(&grammar.module)
            .ok()
            .and_then(|digest| <[u8; 32]>::try_from(digest).ok())
            .expect("a grammar's module is named by its sha256 blob id");
        for name in std::iter::once(grammar.language).chain(grammar.names) {
            named
                .entry(name.to_lowercase())
                .or_insert(abi::BlobId::Sha256(digest));
        }
    }
    named
}

fn named(index: &HashMap<String, abi::BlobId>, language: &str) -> Option<abi::BlobId> {
    let language = language.trim().to_lowercase();
    let file = language.rsplit('/').next().unwrap_or_default();
    let extension = file.rsplit_once('.').map(|(_, extension)| extension);
    [Some(language.as_str()), Some(file), extension]
        .into_iter()
        .flatten()
        .find_map(|name| index.get(name).copied())
}

/// The module of the grammar that reads `language`: a fence's name, a file's name or its extension.
pub fn grammar(language: &str) -> Option<abi::BlobId> {
    named(index(), language)
}

type Kept = Arc<OnceCell<Arc<dyn KeptModule>>>;

fn kept() -> &'static Mutex<HashMap<abi::BlobId, Kept>> {
    static KEPT: OnceLock<Mutex<HashMap<abi::BlobId, Kept>>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
}

async fn module(client: &RpcClient, id: abi::BlobId) -> Result<Arc<dyn KeptModule>, Read> {
    made(id, || async {
        views::program_bytes(client, &id)
            .await
            .map(|(blob, _)| blob)
    })
    .await
}

async fn made<F: Future<Output = Result<views::Blob, Fetch>>>(
    id: abi::BlobId,
    fetch: impl FnOnce() -> F,
) -> Result<Arc<dyn KeptModule>, Read> {
    let held = kept()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(id)
        .or_default()
        .clone();
    held.get_or_try_init(|| async {
        let blob = match fetch().await {
            Ok(blob) => blob,
            Err(Fetch::Unreachable(_)) => return Err(Read::Unreached),
            Err(_) => return Err(Read::Plain),
        };
        let hash: [u8; 32] = sha2::Sha256::digest(&*blob).into();
        let module = crate::contract::runner().module(hash, blob.code()).await;
        module.ok_or(Read::Plain)
    })
    .await
    .cloned()
}

/// `text`'s spans in `language`, read by its grammar's module from the network `client` reaches.
pub async fn spans(client: &RpcClient, language: &str, text: &str) -> Read {
    let Some(id) = grammar(language) else {
        return Read::Plain;
    };
    match module(client, id).await {
        Ok(module) => read(&*module, text).await,
        Err(read) => read,
    }
}

async fn read(module: &dyn KeptModule, text: &str) -> Read {
    let answer = module.call("highlight", text.as_bytes().to_vec()).await;
    (answer.and_then(|answer| decoded(&answer, text))).map_or(Read::Plain, Read::Spans)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<usize> {
        let bytes: [u8; 4] = self.take(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes) as usize)
    }
}

fn decoded(answer: &[u8], text: &str) -> Option<Arc<[Span]>> {
    let mut reader = Reader(answer);
    let mut captures: Vec<Arc<str>> = Vec::new();
    for _ in 0..reader.number()? {
        let len = reader.number()?;
        captures.push(std::str::from_utf8(reader.take(len)?).ok()?.into());
    }
    let mut spans = Vec::new();
    for _ in 0..reader.number()? {
        let (start, end, capture) = (reader.number()?, reader.number()?, reader.number()?);
        let whole = (start <= end) & text.is_char_boundary(start) & text.is_char_boundary(end);
        if !whole {
            return None;
        }
        spans.push(Span {
            range: start..end,
            capture: captures.get(capture)?.clone(),
        });
    }
    reader.0.is_empty().then(|| spans.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grammar_ending_at(end: u8) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module
            (memory (export "memory") 1)
            (data (i32.const 64) "\01\00\00\00\07\00\00\00keyword\01\00\00\00\00\00\00\00\{end:02x}\00\00\00\00\00\00\00")
            (func (export "alloc") (param i32) (result i32) i32.const 1024)
            (func (export "highlight") (param i32 i32) (result i64) i64.const 274877906975))"#
        ))
        .expect("parses")
    }

    #[test]
    fn a_text_reads_as_the_spans_its_grammar_answers_and_nothing_past_it() {
        let spans_of = |end: u8, text: &str| {
            let code = grammar_ending_at(end);
            let module = futures::executor::block_on(
                crate::contract::runner().module([end; 32], crate::contract::Code::of(&code)),
            )
            .expect("an import-free module is kept");
            futures::executor::block_on(read(&*module, text))
        };
        let keyword = Span {
            range: 0..2,
            capture: "keyword".into(),
        };
        assert_eq!(
            spans_of(2, "fn main() {}"),
            Read::Spans(vec![keyword].into())
        );
        assert_eq!(
            spans_of(99, "fn main() {}"),
            Read::Plain,
            "a span past the text"
        );
        assert_eq!(spans_of(1, "é"), Read::Plain, "a span inside a character");
    }

    #[test]
    fn only_a_module_made_is_kept_and_a_network_without_it_asks_again() {
        let id = abi::BlobId::Sha256([0x5e; 32]);
        let ask = |fetched: Result<Vec<u8>, Fetch>| {
            futures::executor::block_on(made(id, || async move { fetched.map(views::Blob::from) }))
        };
        assert!(matches!(ask(Err(Fetch::NotHeld)), Err(Read::Plain)));
        assert!(matches!(
            ask(Err(Fetch::Unreachable("down".into()))),
            Err(Read::Unreached)
        ));
        assert!(matches!(ask(Ok(b"not wasm".to_vec())), Err(Read::Plain)));
        let first = ask(Ok(grammar_ending_at(2))).expect("made once the bytes are there");
        let again = ask(Err(Fetch::NotHeld)).expect("a module made is kept");
        assert!(Arc::ptr_eq(&first, &again));
    }

    #[test]
    fn a_language_is_named_by_its_name_its_file_or_its_extension() {
        let index = read_index(&format!(
            r#"{{"kind":"grammar","languages":[{{"language":"rust","names":["rs"],"module":"{}"}}]}}"#,
            "ab".repeat(32)
        ));
        let rust = Some(abi::BlobId::Sha256([0xab; 32]));
        for language in ["rust", "Rust", " rs ", "src/main.rs", "main.RS"] {
            assert_eq!(named(&index, language), rust, "{language}");
        }
        assert_eq!(named(&index, "notes.txt"), None);
        assert!(
            grammar("rust").is_some(),
            "the index the app carries names rust"
        );
    }
}
