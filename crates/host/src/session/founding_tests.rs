use super::{
    Attached, Course, Founded, Founder, Founding, FoundingState, Heard as Drawn, Link, Progress,
    Record, Screen, SessionState, Stage, courses, install_steps, reach, removed_here, unreached,
};
use abi::founding::{Choice, Input, InputKind};
use ducktape_founding::{Consent, FOUNDED_ALREADY, Heard};
use ducktape_teardown::{Chain, Ended, Place, What};
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use noded_client::wire::{Setup, Waiting};

#[test]
fn opening_says_when_the_node_cannot_be_reached() {
    let answering = SessionState {
        connected: true,
        ..SessionState::default()
    };
    assert_eq!(unreached(&answering), None);
    let reaching = SessionState {
        connecting: true,
        ..SessionState::default()
    };
    assert_eq!(unreached(&reaching), None);
    let refused = SessionState {
        error: "127.0.0.1:8545 refused the connection".into(),
        ..SessionState::default()
    };
    assert_eq!(
        unreached(&refused).as_deref(),
        Some("127.0.0.1:8545 refused the connection")
    );
    let gone = SessionState {
        connected: true,
        link: Link::Disconnected("it stopped answering".into()),
        ..SessionState::default()
    };
    assert_eq!(
        unreached(&gone).as_deref(),
        Some("Your node can't be reached: it stopped answering.")
    );
}

#[test]
fn installing_runs_each_step_in_turn() {
    use Progress::{Done, Running, Waiting};
    let progress = |reached: usize| -> Vec<Progress> {
        let steps = install_steps(reached);
        steps.into_iter().map(|step| step.progress).collect()
    };
    assert_eq!(progress(0), [Running, Waiting, Waiting]);
    assert_eq!(progress(1), [Done, Running, Waiting]);
    assert_eq!(progress(3), [Done, Done, Done]);
    let mut steps = install_steps(0);
    reach(&mut steps, 2);
    assert_eq!(steps[2].progress, Running);
}

#[gpui_kit::test]
fn the_node_owns_the_entire_progress_answer(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let setup = Setup {
        founding: 7,
        seen: 3,
        progress: vec![abi::founding::Step {
            title: "The network".to_owned(),
            caption: "Waiting for program code".to_owned(),
            progress: Progress::Running,
            about: "Your node creates the network".to_owned(),
            parts: vec![abi::founding::Part {
                title: "Waiting for program code".to_owned(),
                progress: Progress::Running,
            }],
        }],
        waiting: Waiting::Working,
    };
    at.founding
        .update(cx, |this, cx| this.heard(Heard::State(setup.clone()), cx));
    assert_eq!(at.drawn(cx), Some(setup));
}

#[gpui_kit::test]
fn only_an_ack_ends_a_call_and_a_stale_ack_never_rewinds_setup(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.founding.update(cx, |this, cx| this.begin(cx));
    at.hear(2, Waiting::Working, cx);
    let latest = at.drawn(cx).unwrap();
    let mut old = latest.clone();
    old.seen = 1;
    old.waiting = Waiting::Failed("old refusal".into());
    at.founding.update(cx, |this, cx| {
        assert!(this.state.busy);
        this.told(Ok(Heard::State(old)), cx);
        assert!(!this.state.busy);
        assert!(this.state.error.is_empty());
    });
    assert_eq!(at.drawn(cx), Some(latest));
}

#[gpui_kit::test]
fn a_refusal_offers_retry_without_a_further_node_event(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.hear(1, Waiting::Working, cx);
    at.founding.update(cx, |this, cx| {
        this.begin(cx);
        this.told(Err("node refused the answer".into()), cx);
        assert!(!this.state.busy);
        assert_eq!(this.state.error, "node refused the answer");
        let offered = [Course::TryAgain, Course::Back, Course::Forget];
        assert_eq!(courses(&this.state), offered);
    });
}

struct Attaching {
    founding: Entity<Founding>,
    account: Entity<super::Account>,
    screen: Entity<super::Slice<Screen>>,
    network: String,
    node: String,
    key: String,
}

fn device(cx: &mut TestAppContext) -> Entity<Founding> {
    let session = cx.update(super::super::tests::session);
    let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
    cx.new(|cx| {
        let mut founding =
            Founding::new(screen, session, account, super::super::tests::still(), cx);
        founding.write_record = |_| Box::pin(std::future::pending());
        founding
    })
}

impl Attaching {
    fn new(cx: &mut TestAppContext) -> Self {
        let founding = device(cx);
        let (account, screen) =
            founding.read_with(cx, |this, _| (this.account.clone(), this.screen.clone()));
        let node = "http://127.0.0.1:1".to_owned();
        let network = "pond".to_owned();
        let key = "05".repeat(32);
        let attached = Attached {
            endpoint: node.clone(),
            network: None,
            heard: None,
            chosen: Vec::new(),
            stopped: None,
            refused: None,
        };
        founding.update(cx, |founding, cx| {
            founding.stage(Stage::Attached(attached), cx);
            founding.show(Screen::Founding, cx);
        });
        Self {
            founding,
            account,
            screen,
            network,
            node,
            key,
        }
    }

    fn hear(&self, seen: u64, waiting: Waiting, cx: &mut TestAppContext) {
        let setup = Setup {
            founding: 9,
            seen,
            progress: Vec::new(),
            waiting,
        };
        self.founding.update(cx, |founding, cx| {
            founding.heard(Heard::State(setup), cx);
        });
    }

    fn consent(&self, cx: &mut TestAppContext) {
        let network = self.network.clone();
        self.founding.update(cx, |founding, _| {
            let signer = crate::contract::testing::FakeKey([5; 32]);
            let consent = Consent {
                network,
                founded: 7,
                key: vec![5; 32],
            };
            founding.founder = Some(Founder {
                consent,
                signer: std::sync::Arc::new(signer),
            });
        });
    }

    fn stage(&self, cx: &mut TestAppContext) -> Stage {
        self.founding
            .read_with(cx, |founding, _| founding.get().stage.clone())
    }

    fn drawn(&self, cx: &mut TestAppContext) -> Option<Drawn> {
        match self.stage(cx) {
            Stage::Attached(attached) => attached.heard,
            _ => None,
        }
    }

    fn attached(&self, cx: &mut TestAppContext) -> Attached {
        match self.stage(cx) {
            Stage::Attached(attached) => attached,
            other => panic!("not attached: {other:?}"),
        }
    }
}

fn text(title: &str) -> Waiting {
    Waiting::Input(Input {
        title: title.to_owned(),
        caption: String::new(),
        kind: InputKind::Text {
            default: String::new(),
        },
    })
}

fn choose(many: bool) -> Waiting {
    let choice = |id: &str, chosen| Choice {
        id: id.to_owned(),
        title: id.to_owned(),
        caption: String::new(),
        chosen,
    };
    Waiting::Input(Input {
        title: "Programs".to_owned(),
        caption: String::new(),
        kind: InputKind::Choose {
            choices: vec![
                choice("chat", true),
                choice("forge", true),
                choice("arcade", false),
            ],
            many,
        },
    })
}

#[gpui_kit::test]
fn each_state_the_node_shows_is_drawn_once_and_an_older_one_is_passed_over(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.hear(3, text("Name your network"), cx);
    assert_eq!(at.drawn(cx).map(|drawn| drawn.seen), Some(3));
    at.hear(2, Waiting::Working, cx);
    let drawn = at.drawn(cx).expect("a state");
    assert_eq!((drawn.seen, drawn.waiting), (3, text("Name your network")));
    let shown = at.screen.read_with(cx, |screen, _| *screen.get());
    assert_eq!(shown, Screen::Founding);
}

#[gpui_kit::test]
fn a_choice_starts_from_what_the_node_chose_and_many_toggle_while_one_replaces(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.hear(1, choose(true), cx);
    assert_eq!(at.attached(cx).chosen, ["chat", "forge"]);
    let toggle = |id: &str, cx: &mut TestAppContext| {
        let id = id.to_owned();
        at.founding
            .update(cx, |founding, cx| founding.toggle(id, cx));
    };
    toggle("forge", cx);
    toggle("arcade", cx);
    assert_eq!(at.attached(cx).chosen, ["chat", "arcade"]);
    at.hear(2, choose(false), cx);
    toggle("arcade", cx);
    assert_eq!(at.attached(cx).chosen, ["arcade"]);
}

#[gpui_kit::test]
fn a_frame_to_sign_before_the_founder_pressed_found_stops_the_founding_on_screen(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.hear(4, Waiting::Sign { body: vec![1, 2] }, cx);
    let refused = at.attached(cx).refused.expect("a refusal");
    assert!(refused.contains("before you pressed Found"), "{refused}");
    assert_eq!(at.attached(cx).stopped, None);
    at.hear(5, Waiting::Working, cx);
    assert_eq!(at.attached(cx).refused, None);
}

#[gpui_kit::test]
fn back_leaves_a_founding_after_the_founder_pressed_found_too(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.hear(1, text("Name your network"), cx);
    at.founding.update(cx, |founding, cx| {
        let mut attached = match founding.get().stage.clone() {
            Stage::Attached(attached) => attached,
            other => panic!("not attached: {other:?}"),
        };
        attached.network = Some("pond".to_owned());
        founding.stage(Stage::Attached(attached), cx);
        founding.back(cx);
    });
    assert_eq!(at.stage(cx), Stage::Closed);
    let shown = at.screen.read_with(cx, |screen, _| *screen.get());
    assert!(matches!(shown, Screen::Connect), "{shown:?}");
}

#[gpui_kit::test]
fn a_founding_another_device_founded_still_leaves_by_back(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.hear(8, Waiting::Done, cx);
    let open = at
        .founding
        .read_with(cx, |founding, _| courses(founding.get()));
    assert!(open.contains(&Course::Back), "{open:?}");
    at.founding
        .update(cx, |founding, cx| founding.take(Course::Back, cx));
    assert_eq!(at.stage(cx), Stage::Closed);
}

#[test]
fn every_founding_state_has_a_way_on_or_out() {
    let mut failed = install_steps(1);
    failed[1].progress = Progress::Failed;
    let installs = [
        install_steps(0),
        install_steps(1),
        install_steps(2),
        install_steps(3),
        failed,
    ];
    let waitings = [
        Waiting::Working,
        text("Name your network"),
        Waiting::Key {
            network: "pond".to_owned(),
            founded: 7,
        },
        Waiting::Sign { body: vec![1] },
        Waiting::Details {
            level: abi::founding::LEVEL,
            node: vec![2; 32],
        },
        Waiting::Stopped {
            why: "limit".into(),
            node: vec![3; 32],
        },
        Waiting::Done,
        Waiting::Failed("no".to_owned()),
    ];
    let endpoint = "http://127.0.0.1:8545".to_owned();
    let stops = [None, Some("unreached".to_owned())];
    let mut stages = vec![Stage::Where, Stage::Address, Stage::Details];
    stages.extend(installs.into_iter().map(Stage::Installing));
    for network in [None, Some("pond".to_owned())] {
        for stopped in &stops {
            let heard = waitings.iter().map(|waiting| {
                Some(Drawn {
                    founding: 9,
                    seen: 1,
                    progress: Vec::new(),
                    waiting: waiting.clone(),
                })
            });
            for heard in std::iter::once(None).chain(heard) {
                stages.push(Stage::Attached(Attached {
                    endpoint: endpoint.clone(),
                    network: network.clone(),
                    heard,
                    chosen: Vec::new(),
                    stopped: stopped.clone(),
                    refused: None,
                }));
            }
        }
    }
    for stopped in stops {
        stages.push(Stage::Opening(Founded {
            network: "pond".to_owned(),
            endpoint: endpoint.clone(),
            steps: Vec::new(),
            stopped,
            missing: false,
        }));
    }
    for stage in stages {
        for busy in [false, true] {
            for node in [None, Some(std::path::PathBuf::from("/nodes/a"))] {
                let state = FoundingState {
                    stage: stage.clone(),
                    busy,
                    node,
                    ..FoundingState::default()
                };
                way_on_or_out(&state, &courses(&state));
            }
        }
    }
}

fn way_on_or_out(state: &FoundingState, open: &[Course]) {
    let leaves = open.contains(&Course::Back) || open.contains(&Course::Remove);
    assert!(leaves, "{state:?} has no way on or out");
    assert_eq!(open.contains(&Course::Remove), state.node.is_some());
    let (failed, stopped) = match &state.stage {
        Stage::Attached(attached) => {
            let waiting = attached.heard.as_ref().map(|heard| &heard.waiting);
            let failed = matches!(waiting, Some(Waiting::Failed(_)));
            (
                failed && attached.stopped.is_none(),
                attached.stopped.is_some(),
            )
        }
        Stage::Opening(_) => (false, true),
        _ => (false, false),
    };
    assert!(!failed || open.contains(&Course::StartOver), "{state:?}");
    assert!(!stopped || open.contains(&Course::TryAgain), "{state:?}");
}

#[gpui_kit::test]
fn a_founding_the_node_ended_without_the_founders_press_says_the_node_is_founded(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.founding.update(cx, |founding, cx| {
        founding.heard(Heard::Over, cx);
    });
    let error = at
        .founding
        .read_with(cx, |founding, _| founding.get().error.clone());
    assert_eq!(error, FOUNDED_ALREADY);
}

#[gpui_kit::test]
fn a_founding_the_node_says_is_done_without_the_founders_press_says_the_node_is_founded(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.hear(8, Waiting::Done, cx);
    let error = at
        .founding
        .read_with(cx, |founding, _| founding.get().error.clone());
    assert_eq!(error, FOUNDED_ALREADY);
}

#[gpui_kit::test]
fn a_done_founding_opens_its_network_and_the_founders_account_leads_to_the_desk(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.consent(cx);
    at.hear(8, Waiting::Done, cx);
    let opening = match at.stage(cx) {
        Stage::Opening(opening) => opening,
        other => panic!("not opening: {other:?}"),
    };
    assert_eq!(opening.network, at.network);
    assert_eq!(opening.endpoint, at.node);
    let (node, key) = (at.node.clone(), at.key.clone());
    let status = crate::backend::NodeStatus {
        network: at.network.clone(),
        time: 7,
        genesis: [7; 32],
        ..super::super::tests::status(1)
    };
    let chain = crate::runtime::chain_of(&status);
    let session = at.founding.read_with(cx, |this, _| this.session.clone());
    session.update(cx, |this, cx| {
        this.seed(
            SessionState {
                chain: chain.clone(),
                connected: true,
                connected_rpc: node.clone(),
                ..SessionState::default()
            },
            cx,
        )
    });
    at.account.update(cx, |account, cx| {
        account.seed_network(&node, &chain, "");
        account.seed(
            super::super::AccountState {
                key: crate::backend::KeySeat::Open(key.clone()),
                ..Default::default()
            },
            None,
            None,
            cx,
        );
    });
    at.founding.update(cx, |this, cx| {
        this.call = None;
        let source = (this.reach.status)(&node);
        this.identified(
            super::Identified {
                origin: node.clone(),
                status,
                source,
            },
            cx,
        );
        this.open_on(&at.founding, cx);
    });
    assert!(matches!(at.stage(cx), Stage::Opening(_)));
    at.account
        .update(cx, |account, cx| account.resolved(&node, &key, None, cx));
    let Stage::Opening(missing) = at.stage(cx) else {
        panic!("no account opened a desk")
    };
    assert!(missing.stopped.as_deref().unwrap().contains("no account"));
    assert!(missing.missing);
    at.account.update(cx, |account, cx| {
        account.resolved(&node, &key, Some((4, "eddy".to_owned())), cx)
    });
    assert_eq!(at.stage(cx), Stage::Closed);
    let shown = at.screen.read_with(cx, |screen, _| *screen.get());
    assert!(matches!(shown, Screen::Layout | Screen::Desk), "{shown:?}");
    let welcomed = at.account.read_with(cx, |account, _| account.get().welcome);
    assert!(welcomed, "the founder arrives as every new account does");
}

#[gpui_kit::test]
fn a_model_account_the_founding_asks_for_is_sealed_to_the_node_it_names(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let asked = Waiting::Input(Input {
        title: "Model account".to_owned(),
        caption: String::new(),
        kind: InputKind::ModelAccount { node: vec![3; 32] },
    });
    at.hear(5, asked, cx);
    let sealing = at
        .founding
        .read_with(cx, |founding, _| founding.sealing_for());
    assert_eq!(sealing, Some((vec![3; 32], at.node.clone())));
    at.hear(6, Waiting::Working, cx);
    let sealing = at
        .founding
        .read_with(cx, |founding, _| founding.sealing_for());
    assert_eq!(sealing, None);
}

#[gpui_kit::test]
fn a_node_and_code_a_link_carries_open_the_founding_screen(cx: &mut TestAppContext) {
    let founding = device(cx);
    let screen = founding.read_with(cx, |this, _| this.screen.clone());
    founding.update(cx, |founding, cx| {
        founding.attach(
            "http://127.0.0.1:8545".to_owned(),
            "not a code".to_owned(),
            cx,
        )
    });
    let shown = screen.read_with(cx, |screen, _| *screen.get());
    assert!(matches!(shown, Screen::Founding), "{shown:?}");
}

fn record(endpoint: &str) -> Record {
    Record {
        endpoint: endpoint.to_owned(),
        code: node_seal::SetupCode::mint().to_string(),
        consent: None,
        workspace: None,
        keyring: None,
    }
}

fn standing(founding: &Founding) -> (bool, Option<Record>, bool) {
    let keeping = founding.keeping.is_some();
    let watching = founding.watching.is_some();
    (keeping, founding.record.clone(), watching)
}

#[gpui_kit::test]
fn an_attached_founding_is_kept_on_this_device_before_its_node_is_watched(cx: &mut TestAppContext) {
    let founding = device(cx);
    let code = node_seal::SetupCode::mint().to_string();
    founding.update(cx, |founding, cx| {
        founding.attach("http://127.0.0.1:8545".to_owned(), code.clone(), cx)
    });
    let before = founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(before, (true, None, false));
    let stage = founding.read_with(cx, |founding, _| founding.get().stage.clone());
    let Stage::Attached(attached) = stage else {
        panic!("not attached: {stage:?}");
    };
    let kept = Record {
        endpoint: attached.endpoint,
        code,
        consent: None,
        workspace: None,
        keyring: None,
    };
    founding.update(cx, |founding, cx| {
        founding.saved(kept.clone(), false, Ok(()), cx)
    });
    let after = founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(after, (false, Some(kept), true));
}

#[gpui_kit::test]
fn a_founding_this_device_cannot_keep_says_why_and_is_not_watched(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let refused = "The keychain refused the founding.".to_owned();
    let kept = record(&at.node);
    at.founding.update(cx, |founding, cx| {
        founding.saved(kept, false, Err(refused.clone()), cx)
    });
    let after = at.founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(after, (false, None, false));
    let error = at
        .founding
        .read_with(cx, |founding, _| founding.get().error.clone());
    assert_eq!(error, refused);
}

#[gpui_kit::test]
fn choosing_a_computer_does_not_install_or_attach_before_a_checked_login(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.founding.update(cx, |this, cx| {
        this.stage(Stage::Where, cx);
        this.place(cx);
        assert_eq!(this.state.stage, Stage::Details);
        let login = super::LoginId {
            provider: "anthropic".into(),
            name: "home".into(),
        };
        let model = super::TeamModel {
            login,
            id: "one".into(),
        };
        this.confirm("pond".into(), "Ada".into(), model, cx);
        assert!(!this.state.error.is_empty());
        assert!(this.call.is_none());
        assert!(this.state.node.is_none());
        this.elsewhere(
            at.node.clone(),
            node_seal::SetupCode::mint().to_string(),
            cx,
        );
        assert_eq!(this.state.stage, Stage::Details);
        assert!(this.keeping.is_none());
        assert!(this.watching.is_none());
    });
}

#[gpui_kit::test]
fn automatic_key_consent_is_only_for_the_network_the_person_confirmed(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.founding.update(cx, |this, _| {
        this.record = Some(record(&at.node));
        this.preparation = super::Preparation::Confirmed {
            network: at.network.clone(),
            name: "Ada".into(),
            logins: Default::default(),
            selected: super::TeamModel {
                login: super::LoginId {
                    provider: "anthropic".into(),
                    name: "home".into(),
                },
                id: "one".into(),
            },
        };
    });
    at.hear(
        1,
        Waiting::Key {
            network: "lake".into(),
            founded: 7,
        },
        cx,
    );
    assert!(!at.founding.read_with(cx, |this, _| this.keeping.is_some()));
    at.hear(
        2,
        Waiting::Key {
            network: at.network.clone(),
            founded: 7,
        },
        cx,
    );
    assert!(at.founding.read_with(cx, |this, _| this.keeping.is_some()));
}

#[gpui_kit::test]
fn found_keeps_the_consent_before_the_founders_key_is_made(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let kept = record(&at.node);
    at.founding
        .update(cx, |founding, _| founding.record = Some(kept.clone()));
    let key = Waiting::Key {
        network: at.network.clone(),
        founded: 7,
    };
    at.hear(4, key, cx);
    at.founding.update(cx, |founding, cx| {
        founding.write_record = |record| {
            assert_eq!(record.unwrap().consent, Some(("pond".to_owned(), 7)));
            Box::pin(std::future::ready(Err("Consent not saved".to_owned())))
        };
        founding.found(cx);
    });
    let after = at.founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(after, (true, Some(kept), false));
    let making = at
        .founding
        .read_with(cx, |founding, _| founding.call.is_some());
    assert!(!making, "the key is made before the consent is kept");
    cx.run_until_parked();
    at.founding.read_with(cx, |founding, _| {
        assert!(founding.keeping.is_none());
        assert!(founding.call.is_none());
        assert_eq!(founding.get().error, "Consent not saved");
    });
    assert_eq!(at.attached(cx).network, None);
}

#[gpui_kit::test]
fn a_founding_read_back_on_open_goes_on_without_writing_it_again(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let kept = record(&at.node);
    at.founding.update(cx, |founding, cx| {
        founding.opened(Ok(Some(kept.clone())), cx)
    });
    let after = at.founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(after, (false, Some(kept), true));
}

#[derive(Default)]
struct Held {
    places: Vec<What>,
    stopped: std::sync::Mutex<Vec<std::path::PathBuf>>,
    removed: std::sync::Mutex<Vec<What>>,
}

impl ducktape_teardown::Computer for Held {
    fn workspace(&self, _: &Chain) -> rt::Fut<'static, Result<Option<std::path::PathBuf>, String>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    fn size(&self, _: std::path::PathBuf) -> rt::Fut<'static, u64> {
        Box::pin(std::future::ready(0))
    }

    fn places(&self, _: &Chain) -> rt::Fut<'static, Result<Vec<Place>, String>> {
        let places = self.places.iter().cloned().map(|what| Place {
            what,
            present: true,
            bytes: 0,
        });
        Box::pin(std::future::ready(Ok(places.collect())))
    }

    fn leave(&self, _: std::path::PathBuf) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(std::future::ready(Ok(())))
    }

    fn stop_node(&self, workspace: std::path::PathBuf) -> rt::Fut<'static, Result<(), String>> {
        self.stopped.lock().unwrap().push(workspace);
        Box::pin(std::future::ready(Ok(())))
    }

    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, String>> {
        self.removed.lock().unwrap().push(what);
        Box::pin(std::future::ready(Ok(Ended::Done)))
    }
}

#[test]
fn removing_a_founded_node_ends_it_as_teardown_does_with_its_keys() {
    let computer = Held {
        places: vec![
            What::Keys("/keys/pond".into()),
            What::DeviceKey("pond".into()),
        ],
        ..Held::default()
    };
    let chain = Chain {
        name: "pond".to_owned(),
        founded: 7,
    };
    let removing = removed_here(&computer, Some("/nodes/a".into()), Some(chain));
    assert_eq!(rt::task::handle().block_on(removing), Ok(()));
    let stopped = vec![std::path::PathBuf::from("/nodes/a")];
    assert_eq!(*computer.stopped.lock().unwrap(), stopped);
    let removed = vec![
        What::Workspace("/nodes/a".into()),
        What::Keys("/keys/pond".into()),
        What::DeviceKey("pond".into()),
    ];
    assert_eq!(*computer.removed.lock().unwrap(), removed);
}

#[test]
fn removing_a_node_before_found_takes_its_service_and_workspace_only() {
    let computer = Held {
        places: vec![What::Keys("/keys/pond".into())],
        ..Held::default()
    };
    let removing = removed_here(&computer, Some("/nodes/a".into()), None);
    assert_eq!(rt::task::handle().block_on(removing), Ok(()));
    let removed = vec![What::Workspace("/nodes/a".into())];
    assert_eq!(*computer.removed.lock().unwrap(), removed);
}

#[test]
fn a_saved_network_is_looked_up_on_this_computer_regardless_of_its_endpoint() {
    let mut saved = Record {
        endpoint: "http://127.0.0.1:8844".into(),
        consent: None,
        code: String::new(),
        workspace: None,
        keyring: None,
    };
    assert!(saved.chain_to_locate().is_none());
    saved.consent = Some(("pond".into(), 7));
    for host in ["127.0.0.1", "localhost", "[::1]", "192.168.0.2", "host.lan"] {
        saved.endpoint = format!("http://{host}:8844");
        let chain = saved.chain_to_locate().unwrap();
        assert_eq!((chain.name.as_str(), chain.founded), ("pond", 7));
    }
    saved.workspace = Some("pond".into());
    assert!(saved.chain_to_locate().is_none());
}

#[gpui_kit::test]
fn a_resumed_founding_whose_node_is_silent_can_try_again_or_be_forgotten(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let network = at.network.clone();
    at.founding.update(cx, |founding, cx| {
        founding.begin(cx);
        let signer: std::sync::Arc<dyn noded_client::Signer> =
            std::sync::Arc::new(crate::contract::testing::FakeKey([5; 32]));
        let taken_up = super::Keying::ForAct;
        founding.keyed(network, 7, taken_up, Ok(("silent".to_owned(), signer)), cx);
        let silent = "error sending request for url (http://127.0.0.1:61785/v1/setup)";
        founding.stop(silent.to_owned(), cx);
    });
    let state = at
        .founding
        .read_with(cx, |founding, _| founding.get().clone());
    assert!(
        !state.busy,
        "the key is made: nothing of the founder's is in flight"
    );
    assert_eq!(
        courses(&state),
        [Course::TryAgain, Course::Back, Course::Forget]
    );
}

#[gpui_kit::test]
fn a_resumed_founding_whose_key_cannot_be_read_says_why_and_can_be_forgotten(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let network = at.network.clone();
    let lost = "The keychain refused the key.";
    at.founding.update(cx, |founding, cx| {
        founding.begin(cx);
        let taken_up = super::Keying::ForAct;
        founding.keyed(network, 7, taken_up, Err(lost.to_owned()), cx);
    });
    let (state, founder, watching) = at.founding.read_with(cx, |founding, _| {
        let state = founding.get().clone();
        (
            state,
            founding.founder.is_some(),
            founding.watching.is_some(),
        )
    });
    assert!(!state.busy);
    assert_eq!(state.error, lost);
    assert!(
        !founder && !watching,
        "no key, so the node is not watched as its founder"
    );
    assert_eq!(
        courses(&state),
        [Course::TryAgain, Course::Back, Course::Forget]
    );
}

#[test]
fn a_resumed_founding_takes_up_the_key_found_made_under_the_keyring_it_kept() {
    use crate::backend::founding::{founder_key, held_founder_key};
    let found = futures::executor::block_on(founder_key("taken-up", 7));
    let (keyring, made) = found.expect("found makes the founder's key");
    let held = futures::executor::block_on(held_founder_key(Some(keyring.clone()), "taken-up", 7));
    let (held_in, key) = held.expect("the key found made is held");
    assert_eq!(held_in, keyring);
    assert_eq!(
        noded_client::Signer::public_key(&*key),
        noded_client::Signer::public_key(&*made)
    );
}

#[test]
fn a_resumed_founding_whose_key_is_gone_says_so_and_makes_none() {
    use crate::backend::founding::held_founder_key;
    let lost =
        futures::executor::block_on(held_founder_key(Some("lost-key".to_owned()), "lost-key", 7));
    let Err(said) = lost else {
        panic!("a key no store holds was taken up");
    };
    assert!(said.contains("no longer holds"), "{said}");
    assert!(
        !crate::contract::testing::held_key_for_test("lost-key", crate::contract::KeyKind::Ed25519),
        "looking for the key made one"
    );
}

#[test]
fn a_founding_kept_by_an_older_build_finds_its_keyring_by_its_mark_or_says_its_key_is_gone() {
    use crate::backend::founding::{founder_key, held_founder_key};
    let found = futures::executor::block_on(founder_key("older-build", 7));
    let (keyring, _) = found.expect("found makes the founder's key");
    let held = futures::executor::block_on(held_founder_key(None, "older-build", 7));
    assert_eq!(held.map(|(held_in, _)| held_in), Ok(keyring));
    let unmarked = futures::executor::block_on(held_founder_key(None, "mark-gone", 7));
    assert!(unmarked.is_err_and(|said| said.contains("no longer holds")));
}

#[gpui_kit::test]
fn a_resumed_founding_takes_up_no_key_while_its_node_still_asks_for_one(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let kept = Record {
        consent: Some((at.network.clone(), 7)),
        ..record(&at.node)
    };
    at.founding
        .update(cx, |founding, cx| founding.go_on(kept, false, cx));
    let key = Waiting::Key {
        network: at.network.clone(),
        founded: 7,
    };
    at.hear(4, key, cx);
    let (asking, founder, error) = at.founding.read_with(cx, |founding, _| {
        let error = founding.get().error.clone();
        (founding.call.is_some(), founding.founder.is_some(), error)
    });
    assert!(
        !asking && !founder,
        "a key was taken up before the node was told one"
    );
    assert!(error.is_empty(), "{error}");
}

#[gpui_kit::test]
fn a_resumed_founding_takes_up_its_held_key_once_its_node_asks_it_to_sign(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let kept = Record {
        consent: Some((at.network.clone(), 7)),
        keyring: Some("held".to_owned()),
        ..record(&at.node)
    };
    at.founding
        .update(cx, |founding, cx| founding.go_on(kept, false, cx));
    let asking = at
        .founding
        .read_with(cx, |founding, _| founding.call.is_some());
    assert!(
        !asking,
        "a key was taken up before the node asked for anything"
    );
    at.hear(4, Waiting::Sign { body: vec![1, 2] }, cx);
    let (asking, founder) = at.founding.read_with(cx, |founding, _| {
        (founding.call.is_some(), founding.founder.is_some())
    });
    assert!(asking || founder, "the held key was not asked for");
    let refused = at.attached(cx).refused.unwrap_or_default();
    assert!(!refused.contains("before you pressed Found"), "{refused}");
}
