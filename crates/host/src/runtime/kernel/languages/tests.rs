use super::super::describe::tests::{asking, serving_sections};
use super::super::tests::{FakeNode, Mode, fake_node};
use super::*;
use crate::runner::deferred::{DeferredRunner, Pump};
use crate::runtime::roster::Network;

const TEXT: &str = "fn main() {}";
const PROGRAM: &str = "acme/languages";
const TRAPS: &str = "nine long";

/// A grammar that captures the first two bytes of a text as `tea`, and traps on [`TRAPS`].
fn tea() -> Vec<u8> {
    let number = |number: u32| number.to_le_bytes();
    let answer = [
        &number(1)[..],
        &number(3),
        b"tea",
        &number(1),
        &number(0),
        &number(2),
        &number(0),
    ]
    .concat();
    let data: String = answer.iter().map(|byte| format!("\\{byte:02x}")).collect();
    let packed = (64u64 << 32) | answer.len() as u64;
    let traps = TRAPS.len();
    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 1)
            (data (i32.const 64) "{data}")
            (func (export "alloc") (param i32) (result i32) i32.const 1024)
            (func (export "init"))
            (func (export "highlight") (param i32 i32) (result i64)
                (if (i32.eq (local.get 1) (i32.const {traps})) (then unreachable))
                (i64.const {packed})))"#
    ))
    .expect("parses")
}

fn read_as_tea() -> Read {
    let span = code::Span {
        range: 0..2,
        capture: "tea".into(),
    };
    Read::Spans([span].into())
}

fn runner() -> (Pump, Arc<dyn ViewRunner>) {
    let runner = DeferredRunner::default();
    (runner.pump.clone(), Arc::new(runner))
}

struct Asked {
    node: Node,
    network: Arc<Network>,
    _served: FakeNode,
    cached: Option<std::path::PathBuf>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        if let Some(cached) = &self.cached {
            let _ = std::fs::remove_file(cached);
        }
    }
}

fn filled_by(code: abi::BlobId, served: FakeNode, cached: Option<std::path::PathBuf>) -> Asked {
    let network = Network::new();
    (network.roster).list_for_test(crate::backend::views::Program {
        name: PROGRAM.into(),
        code,
        bare: false,
    });
    let roles = abi::Roles::from_iter([(ROLE, PROGRAM)]);
    network.roster.bind(Some(roles));
    Asked {
        node: asking(&served, &network),
        network,
        _served: served,
        cached,
    }
}

/// A network whose program adds the languages of `index`, with a module for `tea`.
fn adding(index: &str) -> Asked {
    let module = tea();
    let sections: [(&str, &[u8]); 2] = [
        ("ducktape.languages", index.as_bytes()),
        ("ducktape.language.tea", &module[..]),
    ];
    let (served, code, cached) = serving_sections(&sections, vec![]);
    filled_by(code, served, Some(cached))
}

fn is_rust(read: &Read) -> bool {
    let Read::Spans(spans) = read else {
        return false;
    };
    let is_keyword =
        |span: &code::Span| span.range == (0..2) && span.capture.starts_with("keyword");
    spans.iter().any(is_keyword)
}

#[tokio::test]
async fn a_networks_word_on_a_name_stands_before_the_apps() {
    let asked = adding(
        r#"{"languages": [
            {"language": "tea", "names": ["Teafile", "toml"]},
            {"language": "rust", "names": ["leaves"]},
            {"language": "gone", "names": ["lost"]}
        ]}"#,
    );
    let (_, runner) = runner();
    let read = async |language: &str| read(&runner, &asked.node, language, TEXT).await;
    for language in ["tea", "a/teafile", "Cargo.toml"] {
        assert_eq!(read(language).await, read_as_tea(), "{language}");
    }
    for language in ["main.leaves", "main.rs"] {
        assert!(is_rust(&read(language).await), "{language}");
    }
    for language in ["lost", "notes.txt"] {
        assert_eq!(read(language).await, Read::Plain, "{language}");
    }
}

#[tokio::test]
async fn what_only_the_network_could_read_is_not_read_until_its_word_is_known() {
    let refusing = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Refuse("503 Service Unavailable"),
    )]);
    let asked = filled_by(abi::BlobId::Sha256([0x7e; 32]), refusing, None);
    let (_, runner) = runner();
    let read = async |language: &str| read(&runner, &asked.node, language, TEXT).await;
    let unread = async |why: &str| {
        assert!(is_rust(&read("main.rs").await), "{why}");
        assert_eq!(read("Teafile").await, Read::Unread, "{why}");
    };
    unread("its code did not come").await;
    asked.network.roster.bind(None);
    unread("its roles are not read").await;
    asked.network.roster.bind(Some(abi::Roles::default()));
    assert_eq!(read("Teafile").await, Read::Plain, "no program adds any");
}

#[tokio::test]
async fn one_fetch_brings_the_networks_word_and_what_the_app_can_read_waits_for_none() {
    let (tell, told) = std::sync::mpsc::channel();
    let gate = Arc::new(tokio::sync::Mutex::new(()));
    let shut = gate.lock().await;
    let gated = Mode::Gated(tell, gate.clone(), "503 Service Unavailable");
    let holding = fake_node(vec![(noded_client::wire::route::BLOB_GET, gated)]);
    let asked = filled_by(abi::BlobId::Sha256([0x7d; 32]), holding, None);
    let (_, runner) = runner();
    let read = async |language: &str| read(&runner, &asked.node, language, TEXT).await;
    let mut waiting = Box::pin(futures::future::join(read("Teafile"), read("main.leaves")));
    assert!(futures::poll!(&mut waiting).is_pending());
    assert!(is_rust(&read("main.rs").await), "read by the app at once");
    assert!(futures::poll!(&mut waiting).is_pending());
    drop(shut);
    assert_eq!(waiting.await, (Read::Unread, Read::Unread));
    assert_eq!(told.try_iter().count(), 1, "one fetch for the three");
    assert_eq!(read("Teafile").await, Read::Unread);
    assert_eq!(told.try_iter().count(), 1, "fetched anew after a failure");
}

#[tokio::test]
async fn a_module_that_fails_or_never_answers_reads_the_next_text() {
    let asked = adding(r#"{"languages": [{"language": "tea", "names": []}]}"#);
    let (pump, runner) = runner();
    let read = |text: &'static str| read(&runner, &asked.node, "tea", text);
    assert_eq!(read(TRAPS).await, Read::Plain);
    assert_eq!(read(TEXT).await, read_as_tea(), "after a trap");
    pump.dying(true);
    assert_eq!(read(TEXT).await, Read::Unread, "the runner's own failure");
    pump.dying(false);
    assert_eq!(
        read(TEXT).await,
        read_as_tea(),
        "after the runner's failure"
    );
    pump.hold();
    pump.looping(true);
    let mut endless = Box::pin(read("an endless text"));
    let mut next = Box::pin(read(TEXT));
    assert!(futures::poll!(&mut endless).is_pending());
    assert!(futures::poll!(&mut next).is_pending());
    assert_eq!(pump.held_kinds(), ["Frame"], "one text at a time");
    pump.at_once();
    drop(endless);
    assert_eq!(pump.held(), 0, "the call ends with its text");
    assert_eq!(next.await, read_as_tea());
}
