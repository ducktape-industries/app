//! What a program says of an op: `program.describe`, as a person reads it, and [`takes`], what it takes away, each by the
//! module its code carries for it, run by the view runner. An op that one carries for another program is asked of the
//! program that runs it now, each time. A module, what it answers of an op, or that it reads none, is kept while a network
//! lists the code; what a node or a runner failed at just now never is, and is asked again.
use std::collections::HashMap;
use std::sync::Arc;

use sha2::Digest as _;
use tokio::sync::OnceCell;

use super::super::consent::{Signing, Takes};
use super::node::{Answered, Node};
use super::*;
use crate::backend::blobs::Fetch;
use crate::backend::views::{Component, Components};
use crate::contract::{Describer, Unanswered, ViewRunner};

type Description = Option<methods::Description>;

type Module = Option<Shipped>;
type Compiled = Arc<OnceCell<Module>>;

/// The module a program ships for one of the two, with none to run where its bytes are no module a runner takes.
#[derive(Clone)]
struct Shipped(Option<Arc<dyn Describer>>);

impl Shipped {
    async fn read(
        runner: &dyn ViewRunner,
        hash: [u8; 32],
        code: crate::contract::Code<'_>,
    ) -> Result<Shipped, Missed> {
        match runner.describer(hash, code).await {
            Ok(module) => Ok(Shipped(Some(module))),
            Err(Unanswered::Module) => Ok(Shipped(None)),
            Err(Unanswered::Runner(why)) => Err(Missed::Runner(why)),
        }
    }

    /// What the module says of the op, none where it can say nothing; or the runner's words, as it failed just now.
    async fn run(&self, op: Vec<u8>) -> Result<Option<::describe::Said>, String> {
        let Some(module) = &self.0 else {
            return Ok(None);
        };
        match module.describe(op).await {
            Ok(said) => Ok(Some(said)),
            Err(Unanswered::Module) => Ok(None),
            Err(Unanswered::Runner(why)) => Err(why),
        }
    }
}

type Modules = Mutex<HashMap<(abi::BlobId, Component), Compiled>>;

fn modules() -> &'static Modules {
    static MODULES: OnceLock<Modules> = OnceLock::new();
    MODULES.get_or_init(Mutex::default)
}

type Answers = HashMap<(abi::BlobId, [u8; 32]), Description>;

fn answers() -> &'static Mutex<Answers> {
    static ANSWERS: OnceLock<Mutex<Answers>> = OnceLock::new();
    ANSWERS.get_or_init(Mutex::default)
}

/// Lets go of every module and answer whose code no network lists any more; the roster asks as a listing moves.
pub(in crate::runtime) fn keep_listed() {
    let mut modules = modules().lock().expect("describe modules");
    let mut answers = answers().lock().expect("describe answers");
    let networks = crate::runtime::roster::networks();
    let listed: std::collections::HashSet<abi::BlobId> = networks
        .iter()
        .flat_map(|network| network.roster.codes())
        .collect();
    modules.retain(|(code, _), _| listed.contains(code));
    answers.retain(|(code, _), _| listed.contains(code));
    drop((modules, answers));
}

pub(super) fn answer(view: &mut View, id: u64, payload: &[u8]) {
    let (program, op): (String, Vec<u8>) = match wire::decode_asked(payload) {
        Ok(asked) => asked,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let ask = wire::encode(&(view.program_named(&program), op));
    super::node::spawn_asked(view, id, &ask, describe, "host_call.program.describe");
}

fn describe(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let (program, op): (String, Vec<u8>) = wire::decode_asked(&ask).map_err(malformed)?;
        Ok(wire::encode(&described(&node, &program, op).await?))
    })
}

pub(super) async fn described(
    node: &Node,
    program: &str,
    op: Vec<u8>,
) -> Result<Description, wire::Error> {
    let Some(read) = said(node, program, op).await? else {
        return Ok(None);
    };
    let carried = read.carried().and_then(|(to, op)| {
        let program = match to {
            methods::To::Program(program) => program.clone(),
            methods::To::Role(role) => node.roster().roles()?.get(role)?.clone(),
        };
        Some((program, op.to_vec()))
    });
    let carried = match carried {
        Some((program, op)) => said(node, &program, op).await?,
        None => None,
    };
    Ok(Some(read.unfolded(carried)))
}

async fn said(node: &Node, program: &str, op: Vec<u8>) -> Result<Description, wire::Error> {
    let Some((code, false)) = node.roster().code(program) else {
        return Ok(None);
    };
    let key = (code, sha2::Sha256::digest(&op).into());
    if let Some(kept) = answers().lock().expect("describe answers").get(&key) {
        return Ok(kept.clone());
    }
    let runner = &**crate::contract::runner();
    let module = match module(runner, node, code, Component::Describe).await {
        Ok(module) => module,
        Err(Missed::Unfetched(Fetch::Unreachable(why))) => {
            return Err(crate::backend::unreached(why.english()));
        }
        Err(Missed::Unfetched(_)) => None,
        Err(Missed::Runner(why)) => return Err(failed_just_now(why)),
    };
    let Some(module) = module else {
        return Ok(None);
    };
    let said = module.run(op).await.map_err(failed_just_now)?;
    let described = said.map(|said| said.description);
    answers()
        .lock()
        .expect("describe answers")
        .insert(key, described.clone());
    Ok(described)
}

fn failed_just_now(why: impl std::fmt::Display) -> wire::Error {
    wire::Error::new(refusal::RPC_CLIENT, why.to_string())
}

/// Why a module was not had, which is never kept.
#[derive(Clone, Debug)]
enum Missed {
    Unfetched(Fetch),
    /// The runner failed just now, in its own words.
    Runner(String),
}

impl From<Fetch> for Missed {
    fn from(fetch: Fetch) -> Self {
        Self::Unfetched(fetch)
    }
}

const ANOTHERS_DEVICES: &str = "a view changes the device entry, device group, secrets and recovery seals of its own program alone";

/// What the program an op goes to says of it before it is signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Weighed {
    pub takes: Takes,
    /// Where the account has guards, its program takes it from one of them alone.
    pub counts: bool,
}

impl From<Takes> for Weighed {
    fn from(takes: Takes) -> Self {
        Self {
            takes,
            counts: false,
        }
    }
}

pub(super) async fn weighed(node: &Node, signing: &Signing) -> Result<Weighed, wire::Error> {
    match signing.changes_anothers_devices() {
        true => Err(wire::Error::new(
            abi::reason::UNAUTHORIZED,
            ANOTHERS_DEVICES,
        )),
        false => by_its_program(node, signing).await,
    }
}

/// What an op takes away and whether it counts, asked of the program it goes to, whose module is believed wherever it
/// ships one. A program that ships none marks nothing, save the one that fills the identity role: accounts and keys are
/// lost there, so its silence is not an answer, but for the view's own device entry. Refused only where the node cannot
/// be reached for a module the program is known to ship.
async fn by_its_program(node: &Node, signing: &Signing) -> Result<Weighed, wire::Error> {
    use crate::runtime::roster::ProgramListing;
    let roster = node.roster();
    let code = match roster.code(&signing.target) {
        Some((code, false)) => code,
        Some((_, true)) => return Ok(Takes::Nothing.into()),
        None => {
            let takes = match roster.program_listing(&signing.target) {
                ProgramListing::NotRead => Takes::Unread,
                _ => Takes::Nothing,
            };
            return Ok(takes.into());
        }
    };
    let runner = &**crate::contract::runner();
    let module = match module(runner, node, code, Component::Warning).await {
        Ok(Some(module)) => module,
        Ok(None) => {
            let identity = signing.identity() == signing.target;
            let takes = match identity && !signing.keeps_its_own_device() {
                true => Takes::Unread,
                false => Takes::Nothing,
            };
            return Ok(takes.into());
        }
        Err(Missed::Unfetched(Fetch::Unreachable(why))) => {
            return Err(crate::backend::unreached(why.english()));
        }
        Err(_) => return Ok(Takes::Unread.into()),
    };
    Ok(match module.run(signing.body.clone()).await {
        Ok(None) | Err(_) => Takes::Unread.into(),
        Ok(Some(said)) => Weighed {
            counts: said.counts,
            takes: match said.description == methods::Description::default() {
                true => Takes::Nothing,
                false => Takes::Away(said.description),
            },
        },
    })
}

/// Keeps on this device what says of a program's ops what they take away, as a pane shows its view: [`weighed`] judges one
/// sent while no node is reached by it.
pub(in crate::runtime) async fn read_ahead(components: Arc<Components>, code: abi::BlobId) {
    let read = components
        .one(code, false, Component::Warning, |_, _| {})
        .await;
    if let Err(error) = read {
        tracing::info!(
            target: "ducktape::app",
            reason = "warning_unread",
            error = %error,
            "a program's own warnings were not read ahead"
        );
    }
}

async fn module(
    runner: &dyn ViewRunner,
    node: &Node,
    code: abi::BlobId,
    kind: Component,
) -> Result<Module, Missed> {
    let compiled = modules()
        .lock()
        .expect("describe modules")
        .entry((code, kind))
        .or_default()
        .clone();
    let read = || async {
        let components = (node.on.get())
            .and_then(|network| network.components())
            .ok_or_else(|| Fetch::Unreadable("no computer is connected".into()))?;
        components
            .indexed(&code, &node.network, &*node.signer())
            .await?;
        let Some((section, _)) = components.one(code, false, kind, |_, _| {}).await? else {
            return Ok(None);
        };
        let read = rt::task::blocking(move || {
            let hash = section.sha256();
            components.prepares(&code, &hash);
            (hash, section)
        });
        let (hash, section) = read
            .await
            .map_err(|lost| Missed::Runner(lost.to_string()))?;
        Shipped::read(runner, hash, section.code()).await.map(Some)
    };
    compiled.get_or_try_init(read).await.cloned()
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{FakeNode, Mode, fake_node};
    use super::*;
    use crate::runtime::roster::{Network, On};

    fn node(network: &Arc<Network>) -> Node {
        Node {
            client: RpcClient::new("http://127.0.0.1:9"),
            network: "test#1".into(),
            seat: Some(crate::backend::test_seat("test#1")),
            on: On::of(network),
            unsealing: Default::default(),
        }
    }

    pub(in crate::runtime) fn list_program(
        network: &Network,
        program: &str,
        seed: u8,
        bare: bool,
        wat: Option<&str>,
    ) {
        list_marking(network, program, seed, bare, wat, None);
    }

    pub(in crate::runtime) fn list_marking(
        network: &Network,
        program: &str,
        seed: u8,
        bare: bool,
        describe: Option<&str>,
        warning: Option<&str>,
    ) {
        let code = abi::BlobId::Sha256([seed; 32]);
        network
            .roster
            .list_for_test(crate::backend::views::Program {
                name: program.into(),
                code,
                bare,
            });
        for (kind, wat) in [
            (Component::Describe, describe),
            (Component::Warning, warning),
        ] {
            let module = wat.map(|wat| shipped(&wat::parse_str(wat).unwrap()));
            modules().lock().unwrap().insert((code, kind), kept(module));
        }
    }

    /// Listed with nothing it takes away, which is known only once the sender sends.
    pub(in crate::runtime) fn list_known_later(
        network: &Network,
        program: &str,
        seed: u8,
    ) -> std::sync::mpsc::Sender<()> {
        list_program(network, program, seed, false, None);
        let later = Compiled::default();
        let code = abi::BlobId::Sha256([seed; 32]);
        let known = (code, Component::Warning);
        modules().lock().unwrap().insert(known, later.clone());
        let (tell, told) = std::sync::mpsc::channel();
        let (begun, beginning) = std::sync::mpsc::channel();
        let read = move || async move {
            begun.send(()).unwrap();
            rt::task::blocking(move || told.recv().unwrap())
                .await
                .unwrap();
            None
        };
        handle().spawn(async move {
            later.get_or_init(read).await;
        });
        beginning.recv().unwrap();
        tell
    }

    fn shipped(bytes: &[u8]) -> Shipped {
        let hash: [u8; 32] = sha2::Sha256::digest(bytes).into();
        let runner = &**crate::contract::runner();
        let code = crate::contract::Code::of(bytes);
        let Ok(read) = futures::executor::block_on(Shipped::read(runner, hash, code)) else {
            panic!("the runner failed");
        };
        read
    }

    fn kept(module: Module) -> Compiled {
        Arc::new(OnceCell::new_with(Some(module)))
    }

    pub(in crate::runtime) const HI: &str = r#"(module
        (memory (export "memory") 1)
        (data (i32.const 1024) "\02\00\00\00hi\00\00\00\00")
        (func (export "alloc") (param i32) (result i32) i32.const 0)
        (func (export "describe") (param i32 i32) (result i64) i64.const 0x4000000000a))"#;

    const LOOPS: &str = r#"(module
        (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 0)
        (func (export "describe") (param i32 i32) (result i64) (loop (br 0)) i64.const 0))"#;

    #[tokio::test]
    async fn an_op_reads_as_its_program_describes_it() {
        let network = Network::new();
        list_program(&network, "describe-good", 0xd1, false, Some(HI));
        let first = described(&node(&network), "describe-good", vec![1, 2]).await;
        assert_eq!(first.unwrap().unwrap().title, "hi");
        modules().lock().unwrap().insert(
            (abi::BlobId::Sha256([0xd1; 32]), Component::Describe),
            kept(None),
        );
        let kept = described(&node(&network), "describe-good", vec![1, 2]).await;
        assert_eq!(kept.unwrap().unwrap().title, "hi");
        assert_eq!(
            described(&node(&network), "describe-good", vec![3]).await,
            Ok(None)
        );
    }

    struct FailsOnce(std::sync::atomic::AtomicBool, Arc<dyn Describer>);

    impl Describer for FailsOnce {
        fn describe(&self, op: Vec<u8>) -> rt::Fut<'static, Result<::describe::Said, Unanswered>> {
            if self.0.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let died = Unanswered::Runner("the page died".into());
                return Box::pin(std::future::ready(Err(died)));
            }
            self.1.describe(op)
        }
    }

    #[tokio::test]
    async fn an_op_a_runner_failed_to_read_is_read_again() {
        let network = Network::new();
        list_program(&network, "describe-again", 0xd8, false, Some(HI));
        let module = shipped(&wat::parse_str(HI).unwrap()).0;
        let fails_once = FailsOnce(true.into(), module.expect("a describe module"));
        let module = Shipped(Some(Arc::new(fails_once)));
        let code = (abi::BlobId::Sha256([0xd8; 32]), Component::Describe);
        modules().lock().unwrap().insert(code, kept(Some(module)));
        let node = node(&network);
        let read = || described(&node, "describe-again", vec![7]);
        let failed = read().await.expect_err("a dead page describes no op");
        assert_eq!(failed.code, refusal::RPC_CLIENT);
        assert_eq!(failed.message, "the page died");
        let described = read().await.unwrap().map(|read| read.title);
        assert_eq!(described.as_deref(), Some("hi"), "the failure was kept");
    }

    fn says(title: &str, label: &str, value: methods::Value) -> String {
        let description = methods::Description {
            title: title.into(),
            fields: vec![::describe::field(label, value)],
        };
        telling(&::describe::Said::from(description).tell())
    }

    /// A module whose `tell` answers `bytes`.
    fn telling(bytes: &[u8]) -> String {
        let escaped: String = bytes.iter().map(|byte| format!("\\{byte:02x}")).collect();
        let answer = (1024u64 << 32) | bytes.len() as u64;
        format!(
            r#"(module
            (memory (export "memory") 1)
            (data (i32.const 1024) "{escaped}")
            (func (export "alloc") (param i32) (result i32) i32.const 0)
            (func (export "tell") (param i32 i32) (result i64) i64.const {answer}))"#
        )
    }

    #[tokio::test]
    async fn a_carried_op_reads_in_the_words_of_the_program_that_runs_it_now() {
        let network = Network::new();
        let carried = methods::Value::Op {
            to: methods::To::Role("halo".into()),
            op: vec![7],
        };
        let vote = says("Vote", "op", carried);
        let lanes = says("Close lane · chat", "lane", methods::Value::text("chat"));
        let later = says("Shut chat", "lane", methods::Value::text("chat"));
        list_program(&network, "describe-vote", 0xda, false, Some(&vote));
        list_program(&network, "describe-lanes", 0xdb, false, Some(&lanes));
        list_program(&network, "describe-later", 0xdc, false, Some(&later));
        for (bound, title, label, value) in [
            (
                Some("describe-lanes"),
                "Vote · Close lane · chat",
                "lane",
                methods::Value::text("chat"),
            ),
            (
                Some("describe-later"),
                "Vote · Shut chat",
                "lane",
                methods::Value::text("chat"),
            ),
            (None, "Vote · halo", "op", methods::Value::bytes(&[7])),
        ] {
            let roles = bound.map(|program| abi::Roles::from_iter([("halo", program)]));
            network.roster.bind(roles);
            let read = described(&node(&network), "describe-vote", vec![1]).await;
            let read = read.unwrap().unwrap();
            assert_eq!(read.title, title);
            assert_eq!(read.fields, [::describe::field(label, value)]);
        }
        network.roster.bind(None);
        network.roster.seat("halo", "describe-lanes");
        let read = described(&node(&network), "describe-vote", vec![1]).await;
        let title = read.unwrap().unwrap().title;
        assert_eq!(
            title, "Vote · Close lane · chat",
            "a role that is no office"
        );
    }

    #[tokio::test]
    async fn no_section_a_hostile_one_or_no_program_describes_nothing() {
        let network = Network::new();
        list_program(&network, "describe-loops", 0xd2, false, Some(LOOPS));
        list_program(&network, "describe-none", 0xd3, false, None);
        list_program(&network, "describe-view", 0xd4, true, Some(HI));
        for program in [
            "describe-loops",
            "describe-none",
            "describe-view",
            "unlisted",
        ] {
            assert_eq!(
                described(&node(&network), program, vec![1]).await,
                Ok(None),
                "{program}"
            );
        }
    }

    /// A node holding a program whose describe section is `wat`.
    fn serving(wat: &str) -> Served {
        let module = wat::parse_str(wat).unwrap();
        serving_sections(&[(::describe::SECTION, &module[..])], vec![])
    }

    /// A node holding a program, the program's code, and the file its fetch is cached in.
    type Served = (FakeNode, abi::BlobId, std::path::PathBuf);

    /// A node holding a program that carries `sections`, each with its name, answering `beside` as well.
    pub(in crate::runtime::kernel) fn serving_sections(
        sections: &[(&str, &[u8])],
        beside: Vec<(&'static str, Mode)>,
    ) -> Served {
        let sections: String = (sections.iter())
            .map(|(name, section)| {
                let escaped: String = section.iter().map(|byte| format!("\\{byte:02x}")).collect();
                format!(r#"(@custom "{name}" "{escaped}")"#)
            })
            .collect();
        let program = wat::parse_str(format!("(module {sections})")).unwrap();
        let mut framed = format!("blob {}\0", program.len()).into_bytes();
        framed.extend_from_slice(&program);
        let code = abi::BlobId::Sha256(sha2::Sha256::digest(&framed).into());
        let cached = crate::backend::blobs::kept_path(&code);
        let _ = std::fs::remove_file(&cached);
        let mut routes = beside;
        routes.extend([
            (
                noded_client::wire::route::BLOBS,
                Mode::Answer(abi::encode(&vec![Some(framed.clone())])),
            ),
            (
                noded_client::wire::route::BLOB_GET,
                Mode::Answer(abi::encode(&Some(framed))),
            ),
        ]);
        (fake_node(routes), code, cached)
    }

    /// The node as a view of `network` asks it, whose modules come from it.
    pub(in crate::runtime::kernel) fn asking(served: &FakeNode, network: &Arc<Network>) -> Node {
        network.connection.lock().unwrap().components =
            Some(Arc::new(crate::backend::views::Components::new(
                served.node.client.clone(),
                "test-network#1",
                true,
            )));
        Node {
            on: On::of(network),
            ..served.node.clone()
        }
    }

    #[tokio::test]
    async fn a_module_a_runner_failed_to_prepare_is_prepared_again() {
        let (served, code, cached) = serving(LOOPS);
        let network = Network::new();
        let asking = asking(&served, &network);
        let runner = crate::runner::deferred::DeferredRunner::default();
        runner.pump.dying(true);
        let failed = module(&runner, &asking, code, Component::Describe).await;
        let died = matches!(&failed, Err(Missed::Runner(why)) if why == "the page died");
        assert!(died, "a dead page prepares no module");
        runner.pump.dying(false);
        let again = module(&runner, &asking, code, Component::Describe).await;
        let _ = std::fs::remove_file(&cached);
        assert!(matches!(again, Ok(Some(_))), "the failure was kept");
    }

    #[tokio::test]
    async fn asks_for_one_code_at_once_fetch_and_compile_it_once() {
        let (node, code, cached) = serving(HI);
        let runner = &**crate::contract::runner();
        let network = Network::new();
        network
            .roster
            .list_for_test(crate::backend::views::Program {
                name: "describe-at-once".into(),
                code,
                bare: false,
            });
        let asking = asking(&node, &network);
        let asked = (0..8).map(|_| module(runner, &asking, code, Component::Describe));
        let asks = futures::future::join_all(asked).await;
        let _ = std::fs::remove_file(&cached);
        let first = asks[0].clone().unwrap().expect("the section is read");
        let first = first.0.expect("the section is a module");
        let same = |module: &Module| {
            let kept = module.as_ref().and_then(|shipped| shipped.0.as_ref());
            kept.is_some_and(|kept| Arc::ptr_eq(kept, &first))
        };
        assert!(
            asks.iter().all(|ask| ask.as_ref().is_ok_and(same)),
            "each ask read a section of its own"
        );
        assert_eq!(
            node.accepted.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "each ask fetched the code"
        );
    }

    /// Answers the empty description: an op that takes nothing away.
    fn warning() -> methods::Description {
        let lines = vec![
            ::describe::say!["The note is deleted"],
            ::describe::say!["It cannot be undone."],
        ];
        methods::Description::warning([("en", lines)])
    }

    /// A warning module that says the note is deleted, whatever op it is asked of.
    pub(in crate::runtime) fn warns() -> String {
        let said = abi::encode(&warning());
        let data: String = said.iter().map(|byte| format!("\\{byte:02x}")).collect();
        let answer = (1024u64 << 32) | said.len() as u64;
        format!(
            r#"(module
        (memory (export "memory") 1)
        (data (i32.const 1024) "{data}")
        (func (export "alloc") (param i32) (result i32) i32.const 0)
        (func (export "describe") (param i32 i32) (result i64) i64.const {answer}))"#
        )
    }

    pub(in crate::runtime) const NOTHING: &str = r#"(module
        (memory (export "memory") 1)
        (func (export "alloc") (param i32) (result i32) i32.const 0)
        (func (export "describe") (param i32 i32) (result i64) i64.const 0x40000000008))"#;

    async fn takes(node: &Node, signing: &Signing) -> Result<Takes, wire::Error> {
        weighed(node, signing).await.map(|weighed| weighed.takes)
    }

    /// A warning module that says `said`, whatever op it is asked of.
    pub(in crate::runtime) fn saying(said: ::describe::Said) -> String {
        telling(&said.tell())
    }

    #[tokio::test]
    async fn whether_an_op_counts_is_its_programs_to_say() {
        let network = Network::new();
        let nothing_taken = ::describe::Said {
            counts: true,
            ..Default::default()
        };
        let taken = ::describe::Said {
            description: warning(),
            counts: true,
        };
        for (program, seed, said, expected) in [
            (
                "counts",
                0xf1,
                saying(nothing_taken),
                (Takes::Nothing, true),
            ),
            (
                "counts-taking",
                0xf2,
                saying(taken),
                (Takes::Away(warning()), true),
            ),
            (
                "counts-not",
                0xf3,
                saying(warning().into()),
                (Takes::Away(warning()), false),
            ),
            (
                "counts-older",
                0xf4,
                NOTHING.into(),
                (Takes::Nothing, false),
            ),
            ("counts-unread", 0xf5, LOOPS.into(), (Takes::Unread, false)),
        ] {
            list_marking(&network, program, seed, false, None, Some(&said));
            let read = weighed(&node(&network), &signing(program, vec![1])).await;
            let (takes, counts) = expected;
            assert_eq!(read, Ok(Weighed { takes, counts }), "{program}");
        }
    }

    fn signing(target: &str, body: Vec<u8>) -> Signing {
        Signing {
            program: "asks".into(),
            formerly: Vec::new(),
            offices: None,
            target: target.into(),
            body,
            own: None,
        }
    }

    #[tokio::test]
    async fn what_an_op_takes_away_is_its_programs_to_say() {
        let network = Network::new();
        let unread = takes(&node(&network), &signing("takes-unlisted", vec![1])).await;
        assert_eq!(unread, Ok(Takes::Unread), "no roster read says what runs");
        let warns = warns();
        for (program, seed, bare, warning) in [
            ("takes-away", 0xe1, false, Some(warns.as_str())),
            ("takes-nothing", 0xe2, false, Some(NOTHING)),
            ("takes-loops", 0xe3, false, Some(LOOPS)),
            ("takes-unmarked", 0xe4, false, None),
            (identity_contract::PROGRAM, 0xe6, false, None),
            ("takes-view", 0xe5, true, Some(HI)),
        ] {
            list_marking(&network, program, seed, bare, None, warning);
        }
        for (program, expected) in [
            ("takes-away", Takes::Away(warning())),
            ("takes-nothing", Takes::Nothing),
            ("takes-loops", Takes::Unread),
            ("takes-unmarked", Takes::Nothing),
            (identity_contract::PROGRAM, Takes::Unread),
            ("takes-view", Takes::Nothing),
            ("takes-unlisted", Takes::Nothing),
        ] {
            let read = takes(&node(&network), &signing(program, vec![1])).await;
            assert_eq!(read, Ok(expected), "{program}");
        }
    }

    #[tokio::test]
    async fn what_an_op_takes_away_is_said_while_no_node_is_reached_once_a_pane_showed_its_program()
    {
        let warns = wat::parse_str(warns()).unwrap();
        let section = (::describe::WARNING_SECTION, &warns[..]);
        let (served, code, cached) = serving_sections(&[section], Vec::new());
        let network = Network::new();
        let program = "takes-ahead";
        (network.roster).list_for_test(crate::backend::views::Program {
            name: program.into(),
            code,
            bare: false,
        });
        let components = |client: RpcClient| Arc::new(Components::new(client, "ahead#1", true));
        let nowhere = || RpcClient::new("http://127.0.0.1:9");
        network.connection.lock().unwrap().components = Some(components(nowhere()));
        let asks = || async { takes(&node(&network), &signing(program, vec![1])).await };
        assert!(asks().await.is_err(), "nothing says what it takes away");
        read_ahead(components(served.node.client.clone()), code).await;
        drop(served);
        let said = asks().await;
        let _ = std::fs::remove_file(&cached);
        assert_eq!(said, Ok(Takes::Away(warning())));
    }

    #[tokio::test]
    async fn a_views_own_device_entry_asks_what_identity_says_of_it() {
        let own = identity_contract::Op::RetireDeviceEntry {
            program: "asks".into(),
        };
        let own = signing(identity_contract::PROGRAM, abi::encode(&own));
        let warns = warns();
        for (seed, warning, expected) in [
            (0xe7, None, Takes::Nothing),
            (0xe8, Some(NOTHING), Takes::Nothing),
            (0xe9, Some(warns.as_str()), Takes::Away(warning())),
            (0xea, Some(LOOPS), Takes::Unread),
        ] {
            let network = Network::new();
            list_marking(
                &network,
                identity_contract::PROGRAM,
                seed,
                false,
                None,
                warning,
            );
            let read = takes(&node(&network), &own).await;
            assert_eq!(read, Ok(expected), "{seed:x}");
        }
    }

    #[tokio::test]
    async fn describe_reads_the_requests_own_roster() {
        let program = "describe-apart";
        let (listing, other) = (Network::new(), Network::new());
        list_program(&listing, program, 0xd5, false, Some(HI));
        let read = described(&node(&listing), program, vec![5]).await.unwrap();
        assert_eq!(read.map(|read| read.title).as_deref(), Some("hi"));
        assert_eq!(
            described(&node(&other), program, vec![5]).await,
            Ok(None),
            "another network's roster lists no such program"
        );
    }

    #[test]
    fn a_module_and_its_answers_are_kept_while_a_network_lists_the_code() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let network = Network::new();
        let program = "describe-relisted";
        list_program(&network, program, 0xd6, false, Some(HI));
        let code = abi::BlobId::Sha256([0xd6; 32]);
        let read = runtime.block_on(described(&node(&network), program, vec![7]));
        assert!(read.unwrap().is_some());
        let holds = || {
            let module = modules().lock().unwrap().keys().any(|(of, _)| *of == code);
            let answer = answers().lock().unwrap().keys().any(|(of, _)| *of == code);
            (module, answer)
        };
        keep_listed();
        assert_eq!(holds(), (true, true), "let go while it is listed");
        crate::runtime::roster::relist(&network.roster, Vec::new());
        assert_eq!(holds(), (false, false), "kept though no network lists it");
    }

    #[test]
    fn a_code_listed_while_others_are_let_go_keeps_its_module() {
        let network = Network::new();
        let code = abi::BlobId::Sha256([0xd9; 32]);
        let mut held = modules().lock().unwrap();
        let letting_go = std::thread::spawn(keep_listed);
        network
            .roster
            .list_for_test(crate::backend::views::Program {
                name: "describe-listed-late".into(),
                code,
                bare: false,
            });
        held.insert((code, Component::Describe), kept(None));
        drop(held);
        letting_go.join().unwrap();
        let modules = modules().lock().unwrap();
        assert!(modules.contains_key(&(code, Component::Describe)));
    }

    #[test]
    fn the_method_decodes_its_request_or_refuses_it() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let network = Network::new();
        let refused = runtime
            .block_on(describe(node(&network), vec![9]))
            .unwrap_err();
        assert_eq!(refused.code, refusal::MALFORMED_REQUEST);
        let ask = wire::encode(&("unlisted".to_owned(), vec![1u8]));
        let answer = runtime.block_on(describe(node(&network), ask)).unwrap();
        assert_eq!(wire::decode::<Description>(&answer), Ok(None));
    }
}
