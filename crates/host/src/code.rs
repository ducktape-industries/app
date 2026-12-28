//! Code colouring: each language's tree-sitter grammar is an import-free module the app carries packed (`grammars/`,
//! `assets/grammars`), so no network and no cleanup of one can take a language's colours away. The index
//! (`code/grammars.json`) says which grammar reads a language, by its names, and its module's sha256; the shell hands a
//! packed file over (`OsServices::grammar`), it is unpacked against `shared`, the runner keeps its module
//! (`ViewRunner::module`), and the module's `highlight` export answers a text's spans by capture name. The languages a
//! network adds to these are `runtime/kernel/languages.rs`'s.
#[cfg(feature = "ui")]
pub mod palette;

mod packed;
pub(crate) use packed::packed;

use crate::backend::blobs;
use crate::contract::{Code, KeptModule, Unanswered};
use futures::FutureExt as _;
use futures::channel::oneshot;
use futures::future::Shared;
use sha2::Digest as _;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read as _, Write as _};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

const SHARED: &str = "shared";

/// What reading a text's spans came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// Its spans.
    Spans(Arc<[Span]>),
    /// No grammar reads its language, or its module fails: it is drawn plain.
    Plain,
    /// The grammar's file did not come, or the runner failed: nothing is known yet, and the next draw asks again.
    Unread,
}

/// A run of a text its grammar captured, by the capture's name (`keyword`, `string.special`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub capture: Arc<str>,
}

#[derive(serde::Deserialize)]
struct Index {
    languages: Vec<Indexed>,
}

/// One language of an index, by its name and by every other name and extension that means it.
#[derive(serde::Deserialize)]
pub(crate) struct Indexed {
    pub(crate) language: String,
    names: Vec<String>,
    #[serde(default)]
    module: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Grammar {
    language: Arc<str>,
    module: [u8; 32],
}

fn index() -> &'static HashMap<String, Grammar> {
    static INDEX: OnceLock<HashMap<String, Grammar>> = OnceLock::new();
    INDEX.get_or_init(|| {
        read_index(include_bytes!("code/grammars.json"), Grammar::indexed)
            .expect("the grammar index the app carries")
    })
}

impl Grammar {
    fn indexed(indexed: &Indexed) -> Self {
        let module = noded_client::hex::hex_decode(&indexed.module)
            .ok()
            .and_then(|digest| digest.try_into().ok())
            .expect("a grammar's module is named by its sha256");
        Self {
            language: indexed.language.as_str().into(),
            module,
        }
    }
}

/// The sha256 of each module the app carries, which is what the runner keeps its code by.
pub(crate) fn modules() -> impl Iterator<Item = [u8; 32]> {
    index().values().map(|grammar| grammar.module)
}

/// What each name in an index means, as `of` makes it of the name's language: the first to give a name keeps it.
pub(crate) fn read_index<T: Clone>(
    json: &[u8],
    of: impl Fn(&Indexed) -> T,
) -> serde_json::Result<HashMap<String, T>> {
    let index: Index = serde_json::from_slice(json)?;
    let mut by_name = HashMap::new();
    for indexed in index.languages {
        let meant = of(&indexed);
        for name in std::iter::once(indexed.language).chain(indexed.names) {
            by_name
                .entry(name.to_lowercase())
                .or_insert_with(|| meant.clone());
        }
    }
    Ok(by_name)
}

/// The names an index may know `language` by, the nearest first: a fence's name, a file's name, its extension.
pub(crate) fn names(language: &str) -> impl Iterator<Item = String> + use<> {
    let language = language.trim().to_lowercase();
    let file = language.rsplit('/').next().unwrap_or_default().to_owned();
    let extension = (file.rsplit_once('.')).map(|(_, extension)| extension.to_owned());
    [Some(language), Some(file), extension]
        .into_iter()
        .flatten()
}

/// The grammar the app carries under `name`.
pub(crate) fn carried(name: &str) -> Option<&'static Grammar> {
    index().get(name)
}

/// The grammar the app carries for `language`.
pub(crate) fn grammar(language: &str) -> Option<&'static Grammar> {
    names(language).find_map(|name| carried(&name))
}

/// What is made once, on its own, for everyone who asks while it is on its way and after; all are told what it came to.
pub(crate) type Making<T> = Shared<oneshot::Receiver<T>>;

pub(crate) fn making<T: Clone + rt::MaybeSend + 'static>(make: rt::Fut<'static, T>) -> Making<T> {
    let (tell, made) = oneshot::channel();
    rt::task::spawn(async move {
        let _ = tell.send(make.await);
    });
    made.shared()
}

type Made = Result<Arc<dyn KeptModule>, Read>;

rt::process_wide!(
    fn kept() -> BTreeMap<[u8; 32], Making<Made>> = BTreeMap::new();
);

async fn made(module: [u8; 32], prepare: impl FnOnce() -> rt::Fut<'static, Made>) -> Made {
    let preparing = || {
        let prepare = prepare();
        making(Box::pin(async move {
            let made = prepare.await;
            if matches!(made, Err(Read::Unread)) {
                kept(|kept| kept.remove(&module));
            }
            made
        }))
    };
    let making = kept(|kept| kept.entry(module).or_insert_with(preparing).clone());
    making.await.unwrap_or(Err(Read::Unread))
}

async fn prepared(grammar: Grammar) -> Made {
    let Grammar { language, module } = grammar;
    let os = crate::contract::os();
    let files = futures::future::try_join(os.grammar(SHARED), os.grammar(&language));
    let (shared, packed) =
        (files.await).map_err(|error| uncoloured(&language, Read::Unread, error))?;
    let unpacked = rt::task::blocking(move || Unpacked::of(&module, &shared, &packed)).await;
    let unpacked = unpacked
        .map_err(|lost| uncoloured(&language, Read::Unread, lost))?
        .map_err(|error| uncoloured(&language, Read::Plain, error))?;
    let kept = crate::contract::runner().module(module, unpacked.code());
    (kept.await).map_err(|unanswered| undrawn(&language, unanswered))
}

struct Unpacked {
    module: Vec<u8>,
    file: Option<tempfile::NamedTempFile>,
}

impl Unpacked {
    fn of(module: &[u8; 32], shared: &[u8], packed: &[u8]) -> std::io::Result<Self> {
        let shared = zstd::decode_all(shared)?;
        let mut unpacked = Vec::new();
        zstd::Decoder::with_dictionary(packed, &shared)?.read_to_end(&mut unpacked)?;
        let hash: [u8; 32] = sha2::Sha256::digest(&unpacked).into();
        if hash != *module {
            let why = "the file unpacks to another module than the index names";
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, why));
        }
        let file = blobs::landing(&blobs::kept_path(&abi::BlobId::Sha256(hash)))
            .and_then(|mut file| file.write_all(&unpacked).map(|()| file));
        Ok(Self {
            module: unpacked,
            file: file.ok(),
        })
    }

    fn code(&self) -> Code<'_> {
        Code {
            bytes: &self.module,
            file: self.file.as_ref().map(|file| (file.path(), 0)),
        }
    }
}

/// `text`'s spans in `language`, read by the grammar the app carries for it.
pub async fn spans(language: &str, text: &str) -> Read {
    match grammar(language) {
        Some(grammar) => spans_by(grammar, text).await,
        None => Read::Plain,
    }
}

pub(crate) async fn spans_by(grammar: &Grammar, text: &str) -> Read {
    match made(grammar.module, || Box::pin(prepared(grammar.clone()))).await {
        Ok(module) => read(&grammar.language, &*module, text).await,
        Err(read) => read,
    }
}

fn uncoloured(language: &str, read: Read, why: impl std::fmt::Display) -> Read {
    tracing::warn!(target: "ducktape::app", reason = "code_uncoloured", language, %why, ?read);
    read
}

fn undrawn(language: &str, unanswered: Unanswered) -> Read {
    match unanswered {
        Unanswered::Module => uncoloured(language, Read::Plain, "its grammar's module failed"),
        Unanswered::Runner(words) => uncoloured(language, Read::Unread, words),
    }
}

async fn read(language: &str, module: &dyn KeptModule, text: &str) -> Read {
    let answer = module.call("highlight", text.as_bytes().to_vec()).await;
    answered(language, answer, text)
}

/// `text`'s spans as the module that reads `language` answered them.
pub(crate) fn answered(language: &str, answer: Result<Vec<u8>, Unanswered>, text: &str) -> Read {
    match answer {
        Ok(answer) => decoded(&answer, text).map_or(Read::Plain, Read::Spans),
        Err(unanswered) => undrawn(language, unanswered),
    }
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
            futures::executor::block_on(read("rust", &*module, text))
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

    fn asked(module: [u8; 32], prepare: impl FnOnce() -> rt::Fut<'static, Made>) -> Made {
        futures::executor::block_on(made(module, prepare))
    }

    #[test]
    fn a_module_not_read_yet_is_asked_for_again_and_one_that_failed_is_not() {
        let answering =
            |read: Read| || Box::pin(async move { Err(read) }) as rt::Fut<'static, Made>;
        let module = [0x5e; 32];
        assert_eq!(
            asked(module, answering(Read::Unread)).err(),
            Some(Read::Unread)
        );
        assert_eq!(
            asked(module, answering(Read::Plain)).err(),
            Some(Read::Plain)
        );
        let kept = asked(module, || unreachable!("what a module came to is kept"));
        assert_eq!(kept.err(), Some(Read::Plain));
    }

    #[test]
    fn a_module_on_its_way_comes_for_the_next_ask_when_the_first_is_dropped() {
        let (come, coming) = oneshot::channel();
        let module = [0x5f; 32];
        let mut first = Box::pin(made(module, || {
            Box::pin(async move { Err(coming.await.expect("told")) })
        }));
        assert!(futures::FutureExt::now_or_never(&mut first).is_none());
        drop(first);
        come.send(Read::Plain)
            .expect("the module is still being made");
        let next = asked(module, || unreachable!("one making is joined"));
        assert_eq!(next.err(), Some(Read::Plain));
    }

    #[test]
    fn every_grammar_the_index_names_is_carried_and_a_runner_takes_it() {
        let shared = packed(SHARED).expect("the shared file is carried");
        let grammars: BTreeMap<_, _> = (index().values())
            .map(|grammar| (grammar.language.clone(), grammar.module))
            .collect();
        for (language, module) in grammars {
            let packed = packed(&language).unwrap_or_else(|| panic!("{language} is carried"));
            let unpacked = Unpacked::of(&module, shared, packed)
                .unwrap_or_else(|error| panic!("{language}: {error}"));
            view_meter::accepts(&unpacked.module)
                .unwrap_or_else(|refused| panic!("{language}: {refused}"));
        }
        assert!(
            Unpacked::of(&[0; 32], shared, packed("rust").expect("carried")).is_err(),
            "another module than the index names"
        );
    }

    #[test]
    fn rust_is_coloured_with_no_network_and_nothing_kept() {
        let Read::Spans(spans) = futures::executor::block_on(spans("src/main.rs", "fn main() {}"))
        else {
            panic!("rust was not read");
        };
        let keyword = spans
            .iter()
            .find(|span| span.range == (0..2))
            .expect("`fn` is captured");
        assert!(keyword.capture.starts_with("keyword"), "{keyword:?}");
    }

    #[test]
    fn a_language_is_named_by_its_name_its_file_or_its_extension() {
        let index = format!(
            r#"{{"languages":[{{"language":"rust","names":["rs"],"module":"{}"}}]}}"#,
            "ab".repeat(32)
        );
        let index = read_index(index.as_bytes(), Grammar::indexed).expect("an index");
        let rust = Grammar {
            language: "rust".into(),
            module: [0xab; 32],
        };
        let named = |language: &str| names(language).find_map(|name| index.get(&name));
        for language in ["rust", "Rust", " rs ", "src/main.rs", "main.RS"] {
            assert_eq!(named(language), Some(&rust), "{language}");
        }
        assert_eq!(named("notes.txt"), None);
    }
}
