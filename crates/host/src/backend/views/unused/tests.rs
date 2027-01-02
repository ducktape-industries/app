use super::*;
use crate::backend::networks::RecentEndpoint;
use crate::backend::views::{Kept, Program};
use crate::contract::{Code, CodeSource, RunnerConfig};
use crate::runner::WasmtimeRunner;
use futures::executor::block_on;

struct Device {
    code: tempfile::TempDir,
    runner: WasmtimeRunner,
}

impl Device {
    fn new() -> Self {
        let code = tempfile::tempdir().expect("tempdir");
        let runner = started(code.path());
        Self { code, runner }
    }

    fn prepares(&self, on: &Components, seed: u8) {
        let code = program(seed);
        std::fs::create_dir_all(folder_in(on.root(), &code)).expect("dirs");
        on.prepares(&code, &hash(seed));
        assert!(prepared(&self.runner, seed) != CodeSource::Disk);
    }

    fn reads(&self, listed: &[u8], open: &[(&Arc<Components>, &[u8])]) {
        let network = open[0].0;
        let in_use = || InUse {
            open: (open.iter())
                .map(|(open, codes)| {
                    (
                        (*open).clone(),
                        codes.iter().copied().map(program).collect(),
                    )
                })
                .collect(),
            app: Vec::new(),
        };
        let listed = listed.iter().copied().map(program).collect();
        network.let_go_of_unused(block_on(Stored::now()), listed, in_use, &self.runner);
    }

    fn compiled_again(&self, seed: u8) -> bool {
        prepared(&started(self.code.path()), seed) == CodeSource::Cold
    }
}

fn started(code: &Path) -> WasmtimeRunner {
    WasmtimeRunner::new(RunnerConfig {
        cache_dir: Some(code.into()),
        compile_apart: None,
    })
}

fn hash(seed: u8) -> [u8; 32] {
    [seed; 32]
}

fn prepared(runner: &WasmtimeRunner, seed: u8) -> CodeSource {
    let view =
        format!("(module (memory (export \"memory\") 1) (func (result i32) i32.const {seed}))");
    let view = wat::parse_str(view).expect("parses");
    let prepared = block_on(runner.prepare(
        hash(seed),
        Code::of(&view),
        1 << 16,
        crate::contract::Preparation::Needed,
    ));
    prepared.expect("prepares").source
}

fn program(seed: u8) -> BlobId {
    BlobId::Sha256([seed; 32])
}

fn keeps(code: &BlobId, kind: &str) -> PathBuf {
    let path = blobs::kept_path(code);
    std::fs::create_dir_all(path.parent().expect("the store")).expect("dirs");
    std::fs::write(&path, format!("{kind} 4\0code")).expect("write");
    path
}

fn network(name: &str) -> Arc<Components> {
    let client = crate::backend::RpcClient::new(format!("http://{name}.test"));
    let chain = crate::runtime::chain_named(name, &[7; 32]);
    Arc::new(Components::new(client, &chain, false))
}

fn known(name: &str) -> Arc<Components> {
    let mut genesis = [7; 32];
    genesis[31] = name.len() as u8;
    networks::note_endpoint(
        RecentEndpoint {
            url: format!("http://{name}.test/"),
            network: name.into(),
            genesis: Some(genesis),
            ..Default::default()
        },
        None,
    );
    network(name)
}

fn listed(on: &Components, codes: &[u8]) {
    block_on(
        on.keep(
            Kept {
                programs: (codes.iter())
                    .map(|seed| Program {
                        name: format!("program-{seed}"),
                        code: program(*seed),
                        bare: false,
                    })
                    .collect(),
                roles: None,
                renames: Vec::new(),
            },
            Default::default(),
        ),
    );
}

#[test]
fn code_a_known_network_lists_stays_and_the_rest_goes() {
    let device = Device::new();
    let (here, unreached, left) = (known("here"), known("elsewhere"), network("left"));
    listed(&here, &[1]);
    listed(&unreached, &[2]);
    listed(&left, &[3]);
    let prepares = [
        (&here, 1),
        (&unreached, 2),
        (&left, 3),
        (&here, 4),
        (&unreached, 5),
    ];
    for (on, seed) in prepares {
        device.prepares(on, seed);
    }
    let kept: Vec<_> = (1..=5)
        .map(|seed| keeps(&program(seed), "program"))
        .collect();
    let picture = keeps(&program(6), "artifact");
    device.reads(&[1], &[(&here, &[1])]);
    assert!(folder_in(here.root(), &program(1)).exists());
    assert!(folder_in(unreached.root(), &program(2)).exists());
    assert!(
        !left.root().exists(),
        "a network that was left kept its code"
    );
    for (on, seed) in [(&here, 4), (&unreached, 5)] {
        assert!(
            !folder_in(on.root(), &program(seed)).exists(),
            "replaced code was kept"
        );
    }
    let stand: Vec<_> = kept.iter().map(|path| path.exists()).collect();
    assert_eq!(stand, [true, true, false, false, false]);
    assert!(picture.exists(), "a blob that is no program's code went");
    let compiled_again: Vec<_> = (1..=5).map(|seed| device.compiled_again(seed)).collect();
    assert_eq!(compiled_again, [false, false, true, true, true]);
}

#[test]
fn code_two_networks_list_stays_until_neither_does() {
    let device = Device::new();
    let (here, other) = (known("here"), known("other"));
    listed(&here, &[2]);
    device.prepares(&here, 1);
    other.prepares(&program(1), &hash(1));
    device.reads(&[2], &[(&here, &[2]), (&other, &[1])]);
    assert!(!device.compiled_again(1), "an open network lists it");
    listed(&other, &[2]);
    device.reads(&[2], &[(&other, &[2]), (&here, &[2])]);
    assert!(device.compiled_again(1));
}

#[test]
fn replaced_code_stays_while_its_views_change_over() {
    let device = Device::new();
    let here = known("here");
    listed(&here, &[2]);
    device.prepares(&here, 1);
    device.reads(&[1, 2], &[(&here, &[2])]);
    assert!(
        !device.compiled_again(1),
        "a drawn view's code went under it"
    );
    device.reads(&[2], &[(&here, &[2])]);
    assert!(device.compiled_again(1));
}

#[test]
fn a_network_whose_last_list_is_not_here_keeps_what_it_has_a_folder_for() {
    let device = Device::new();
    let (here, unlisted) = (known("here"), known("unlisted"));
    listed(&here, &[1]);
    device.prepares(&unlisted, 2);
    let (its, nobodys) = (keeps(&program(2), "program"), keeps(&program(3), "program"));
    device.reads(&[1], &[(&here, &[1])]);
    assert!(its.exists());
    assert!(!device.compiled_again(2));
    assert!(!nobodys.exists(), "it held every other network's code here");
}

#[test]
fn a_network_this_device_does_not_know_lets_go_of_its_own_code_alone() {
    let device = Device::new();
    let (unknown, left) = (network("unknown"), network("left"));
    device.prepares(&left, 3);
    let blob = keeps(&program(3), "program");
    device.prepares(&unknown, 1);
    device.reads(&[2], &[(&unknown, &[2])]);
    assert!(!folder_in(unknown.root(), &program(1)).exists());
    assert!(left.root().exists() && blob.exists());
    assert!(!device.compiled_again(3));
}

#[test]
fn a_module_the_app_carries_stays_prepared_and_one_it_carried_before_goes() {
    let device = Device::new();
    let here = known("here");
    listed(&here, &[]);
    for seed in [1, 2] {
        prepared(&device.runner, seed);
    }
    let in_use = || InUse {
        open: Vec::new(),
        app: vec![hash(1)],
    };
    let stored = block_on(Stored::now());
    here.let_go_of_unused(stored, BTreeSet::new(), in_use, &device.runner);
    assert!(!device.compiled_again(1));
    assert!(device.compiled_again(2));
}

#[test]
fn a_grammar_an_older_app_took_from_a_network_goes_with_the_folder_that_names_it() {
    let device = Device::new();
    let here = known("here");
    listed(&here, &[]);
    let (grammar, picture) = (keeps(&program(1), "grammar"), keeps(&program(2), "picture"));
    let modules = kept(MODULES);
    name(&folder_in(&modules, &program(1)), &hash(1));
    device.reads(&[], &[(&here, &[])]);
    assert!(!modules.exists() && !grammar.exists());
    assert!(picture.exists());
}
