use super::{
    Arrived, Attached, Course, Entry, Founded, Founder, Founding, FoundingState, Heard as Drawn,
    INSTALL, Link, NOT_YET, NodeAt, Progress, Record, Screen, SessionState, Stage, Unnamed,
    courses, install_steps, reach, unreached,
};
use crate::teardown::{Found, Step, What};
use ducktape_founding::{Consent, FOUNDED_ALREADY, Heard};
use ducktape_locale::{Phrase, Tongue, phrase};
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use noded_client::wire::setup::{Choice, Input, InputKind};
use noded_client::wire::{Setup, SetupAsk, Waiting};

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
        error: Phrase::as_is("127.0.0.1:8545 refused the connection"),
        ..SessionState::default()
    };
    assert_eq!(
        unreached(&refused),
        Some(Phrase::as_is("127.0.0.1:8545 refused the connection"))
    );
    let gone = SessionState {
        connected: true,
        link: Link::Disconnected(phrase("it stopped answering", "응답이 멈췄습니다")),
        ..SessionState::default()
    };
    assert_eq!(
        unreached(&gone),
        Some(phrase(
            "Your node can't be reached: it stopped answering.",
            "노드에 연결할 수 없습니다: 응답이 멈췄습니다."
        ))
    );
}

#[test]
fn installing_runs_each_step_in_turn() {
    use Progress::{Done, Running, Waiting};
    let progress = |reached: usize| -> Vec<Progress> {
        let steps = install_steps(reached);
        let steps = steps.of(Tongue::Korean).iter();
        steps.map(|step| step.progress).collect()
    };
    assert_eq!(progress(0), [Running, Waiting]);
    assert_eq!(progress(1), [Done, Running]);
    assert_eq!(progress(2), [Done, Done]);
    let mut steps = install_steps(0);
    steps.change(|_, steps| reach(steps, 1));
    assert_eq!(steps.of(Tongue::English)[1].progress, Running);
}

#[gpui_kit::test]
fn an_install_that_fails_says_what_is_still_missing(cx: &mut TestAppContext) {
    let founding = device(cx);
    founding.update(cx, |founding, cx| {
        founding.stage(Stage::Installing(install_steps(1)), cx);
        founding.fail(Phrase::as_is("The disk is full."), cx);
        let Stage::Installing(steps) = &founding.state.stage else {
            panic!("the install left the screen");
        };
        for tongue in [Tongue::English, Tongue::Korean] {
            let stand: Vec<_> = steps
                .of(tongue)
                .iter()
                .map(|step| (step.progress, step.caption.clone()))
                .collect();
            assert_eq!(stand[0].0, Progress::Done);
            let missing = NOT_YET[1].said(tongue).into();
            assert_eq!(stand[1], (Progress::Failed, missing));
        }
        assert_eq!(founding.state.error, Phrase::as_is("The disk is full."));
        assert_eq!(courses(&founding.state), [Course::TryAgain, Course::Leave]);
    });
}

#[gpui_kit::test]
fn a_founding_here_downloads_nothing_while_this_device_would_keep_no_key(cx: &mut TestAppContext) {
    use super::super::local_nodes::played::Played;
    use crate::contract::testing::{local_node_for_test, refuse_keys_for_test};
    let played: &'static Played = Box::leak(Box::default());
    local_node_for_test(Some(played));
    refuse_keys_for_test(true);
    let founding = device(cx);
    founding.update(cx, |this, cx| {
        this.ask_names(NodeAt::Here, cx);
        this.confirm(["pond", "Ada", "", ""].map(str::to_owned), cx);
    });
    cx.run_until_parked();
    let error = founding.read_with(cx, |this, _| this.state.error.clone());
    assert_eq!(error, phrase("dismissed", "취소됨"));
    assert!(played.asked().is_empty(), "a founding in vain downloaded");
    refuse_keys_for_test(false);
    founding.update(cx, |this, cx| this.take(Course::TryAgain, cx));
    cx.run_until_parked();
    assert_eq!(played.asked(), ["fetch /new"]);
    local_node_for_test(None);
}

#[gpui_kit::test]
fn the_node_owns_the_entire_progress_answer(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let setup = Setup {
        founding: 7,
        seen: 3,
        progress: vec![noded_client::wire::setup::Step {
            title: "The network".to_owned(),
            caption: "Waiting for program code".to_owned(),
            progress: Progress::Running,
            about: "Your node creates the network".to_owned(),
            parts: vec![noded_client::wire::setup::Part {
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
        this.told(Err(Phrase::as_is("node refused the answer")), cx);
        assert!(!this.state.busy);
        assert_eq!(this.state.error, Phrase::as_is("node refused the answer"));
        let offered = [Course::TryAgain, Course::Leave, Course::Forget];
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
    let teardown = cx.new(|cx| super::Teardown::new(account.clone(), &session, cx));
    cx.new(|cx| {
        let reach = super::super::tests::still();
        let mut founding = Founding::new(screen, session, account, teardown, reach, cx);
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
            ..Attached::default()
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

    fn opening(&self, cx: &mut TestAppContext) {
        self.consent(cx);
        self.hear(8, Waiting::Done, cx);
        let (node, key) = (self.node.clone(), self.key.clone());
        let status = crate::backend::NodeStatus {
            network: self.network.clone(),
            time: 7,
            genesis: [7; 32],
            ..super::super::tests::status(1)
        };
        let chain = crate::runtime::chain_of(&status);
        let session = self.founding.read_with(cx, |this, _| this.session.clone());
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
        self.account.update(cx, |account, cx| {
            account.seed_network(&node, &chain, "");
            account.seed(
                super::super::AccountState {
                    key: crate::backend::KeySeat::Open(key),
                    ..Default::default()
                },
                None,
                None,
                cx,
            );
        });
        self.founding.update(cx, |this, cx| {
            this.call = None;
            let source = (this.reach.status)(&node);
            this.identified(
                super::Identified {
                    origin: node,
                    status,
                    source,
                },
                cx,
            );
            this.open_on(&self.founding, cx);
        });
    }

    fn known(&self, account: Option<u64>, cx: &mut TestAppContext) {
        let known = account.map(|number| (number, "eddy".to_owned()));
        self.account.update(cx, |account, cx| {
            account.resolved(&self.node, &self.key, known, cx)
        });
    }

    fn arrivals(&self, cx: &mut TestAppContext) -> std::rc::Rc<std::cell::RefCell<Vec<Arrived>>> {
        let arrived = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let telling = arrived.clone();
        cx.update(|cx| {
            cx.subscribe(&self.founding, move |_, left: &Arrived, _| {
                telling.borrow_mut().push(left.clone())
            })
            .detach()
        });
        arrived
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
    let chosen = |cx: &mut TestAppContext| {
        let choosing = at.attached(cx).choosing.pop();
        choosing.expect("choices").chosen
    };
    at.hear(1, choose(true), cx);
    assert_eq!(chosen(cx), ["chat", "forge"]);
    let toggle = |id: &str, cx: &mut TestAppContext| {
        let id = id.to_owned();
        at.founding
            .update(cx, |founding, cx| founding.toggle(id, cx));
    };
    toggle("forge", cx);
    toggle("arcade", cx);
    assert_eq!(chosen(cx), ["chat", "arcade"]);
    at.hear(2, choose(false), cx);
    toggle("arcade", cx);
    assert_eq!(chosen(cx), ["arcade"]);
}

#[gpui_kit::test]
fn a_way_pressed_is_sent_once_and_pressed_again_only_if_it_never_arrived(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.founding.update(cx, |founding, _| {
        founding.asking = ducktape_founding::asking(&setup_code()).ok();
    });
    let ways = |cx: &mut TestAppContext| {
        let choice = |id: &str| Choice {
            id: id.to_owned(),
            title: id.to_owned(),
            caption: String::new(),
            chosen: false,
        };
        let asked = Input {
            title: "Sign in to a model".to_owned(),
            caption: String::new(),
            kind: InputKind::Choose {
                choices: vec![choice("later"), choice("claude"), choice("key")],
                many: false,
            },
        };
        at.hear(1, Waiting::Input(asked), cx);
    };
    let secret = |title: &str| {
        Waiting::Input(Input {
            title: title.to_owned(),
            caption: String::new(),
            kind: InputKind::Secret,
        })
    };
    let press = |id: &str, cx: &mut TestAppContext| {
        let id = id.to_owned();
        at.founding.update(cx, |founding, cx| {
            founding.call = None;
            founding.toggle(id, cx);
            let Stage::Attached(attached) = &founding.state.stage else {
                panic!("not attached");
            };
            let choosing = attached.choosing.last().cloned().expect("the ways");
            (choosing.sent, founding.call.is_some())
        })
    };
    let sent = |id: &str| (Some(id.to_owned()), true);
    ways(cx);
    assert_eq!(press("claude", cx), sent("claude"));
    assert_eq!(
        press("key", cx),
        (Some("claude".to_owned()), false),
        "a second press while the first is on its way"
    );
    at.founding.update(cx, |founding, cx| {
        founding.told(Err(Phrase::as_is("the node went away")), cx)
    });
    assert_eq!(press("claude", cx), sent("claude"));
    at.founding.update(cx, |founding, cx| {
        founding.edit(|state| state.busy = false, cx);
    });
    at.hear(2, secret("Claude"), cx);
    assert_eq!(
        press("claude", cx),
        (None, false),
        "the way that is open answers nothing"
    );
    assert_eq!(press("key", cx), sent("key"), "another way is one press");
}

#[gpui_kit::test]
fn a_frame_to_sign_before_the_founder_pressed_found_stops_the_founding_on_screen(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.hear(4, Waiting::Sign { body: vec![1, 2] }, cx);
    let refused = at.attached(cx).refused.expect("a refusal");
    let refused = refused.of(Tongue::English);
    assert!(refused.contains("on another device"), "{refused}");
    assert_eq!(at.attached(cx).stopped, None);
    at.hear(5, Waiting::Working, cx);
    assert_eq!(at.attached(cx).refused, None);
}

#[gpui_kit::test]
fn a_founding_is_left_after_the_founder_pressed_found_too(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.hear(1, text("Name your network"), cx);
    at.founding.update(cx, |founding, cx| {
        let mut attached = match founding.get().stage.clone() {
            Stage::Attached(attached) => attached,
            other => panic!("not attached: {other:?}"),
        };
        attached.network = Some("pond".to_owned());
        founding.stage(Stage::Attached(attached), cx);
        founding.take(Course::Leave, cx);
    });
    assert_eq!(at.stage(cx), Stage::Closed);
    let shown = at.screen.read_with(cx, |screen, _| *screen.get());
    assert!(matches!(shown, Screen::Connect), "{shown:?}");
}

#[gpui_kit::test]
fn a_founding_another_device_founded_is_still_left(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.hear(8, Waiting::Done, cx);
    let open = at
        .founding
        .read_with(cx, |founding, _| courses(founding.get()));
    assert!(open.contains(&Course::Leave), "{open:?}");
    at.founding
        .update(cx, |founding, cx| founding.take(Course::Leave, cx));
    assert_eq!(at.stage(cx), Stage::Closed);
}

#[test]
fn every_founding_state_has_a_way_on_or_out() {
    let mut failed = install_steps(1);
    failed.change(|_, steps| steps[1].progress = Progress::Failed);
    let installs = [
        install_steps(0),
        install_steps(1),
        install_steps(INSTALL.len()),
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
            level: noded_client::wire::setup::LEVEL,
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
    let stops = [None, Some(Phrase::as_is("unreached"))];
    let mut stages = vec![Stage::Names];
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
                    stopped: stopped.clone(),
                    ..Attached::default()
                }));
            }
        }
    }
    for stopped in &stops {
        for words_refused in [false, true] {
            stages.push(Stage::Opening(Founded {
                network: "pond".to_owned(),
                endpoint: endpoint.clone(),
                steps: Vec::new(),
                stopped: stopped.clone(),
                missing: false,
                words_refused,
            }));
        }
    }
    let nodes = [
        Found::Nowhere,
        Found::Here("/nodes/a".into()),
        Found::Unsaid(Vec::new()),
    ];
    for stage in stages {
        for busy in [false, true] {
            for node in &nodes {
                let state = FoundingState {
                    stage: stage.clone(),
                    busy,
                    node: node.clone(),
                    ..FoundingState::default()
                };
                way_on_or_out(&state, &courses(&state));
            }
        }
    }
}

fn way_on_or_out(state: &FoundingState, open: &[Course]) {
    let named = state.stage == Stage::Names;
    let out = match named {
        true => Course::Back,
        false => Course::Leave,
    };
    assert!(open.contains(&out), "{state:?} has no way out");
    let removes = !named && state.node != Found::Nowhere;
    assert_eq!(open.contains(&Course::Remove), removes, "{state:?}");
    let (failed, stopped) = match &state.stage {
        Stage::Attached(attached) => {
            let waiting = attached.heard.as_ref().map(|heard| &heard.waiting);
            let failed = matches!(waiting, Some(Waiting::Failed(_)));
            (
                failed && attached.stopped.is_none(),
                attached.stopped.is_some(),
            )
        }
        Stage::Opening(opening) => {
            let offered = open.contains(&Course::WithoutWords);
            assert_eq!(offered, opening.words_refused, "{state:?}");
            (false, opening.stopped.is_some())
        }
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
    assert_eq!(error, FOUNDED_ALREADY.into());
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
    assert_eq!(error, FOUNDED_ALREADY.into());
}

#[gpui_kit::test]
fn a_done_founding_opens_its_network_and_the_founders_account_leads_to_the_desk(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let arrived = at.arrivals(cx);
    at.opening(cx);
    let opening = match at.stage(cx) {
        Stage::Opening(opening) => opening,
        other => panic!("not opening: {other:?}"),
    };
    assert_eq!(opening.network, at.network);
    assert_eq!(opening.endpoint, at.node);
    at.known(None, cx);
    let Stage::Opening(missing) = at.stage(cx) else {
        panic!("no account opened a desk")
    };
    assert!(
        missing
            .stopped
            .unwrap()
            .of(Tongue::English)
            .contains("no account")
    );
    assert!(missing.missing);
    assert!(arrived.borrow().is_empty());
    at.known(Some(4), cx);
    let left = Arrived {
        network: at.network.clone(),
        node: None,
    };
    assert_eq!(*arrived.borrow(), [left], "what is left to do is told once");
    assert_eq!(at.stage(cx), Stage::Closed);
    let shown = at.screen.read_with(cx, |screen, _| *screen.get());
    assert!(matches!(shown, Screen::Layout | Screen::Desk), "{shown:?}");
    let welcomed = at.account.read_with(cx, |account, _| account.get().welcome);
    assert!(welcomed, "the founder arrives as every new account does");
}

#[cfg(feature = "recovery")]
use super::{Words, WordsStand};

#[cfg(feature = "recovery")]
const PAPER: [&str; 4] = ["canoe", "pond", "forest", "lamp"];

#[cfg(feature = "recovery")]
impl Attaching {
    fn with_words(&self, written: bool, cx: &mut TestAppContext) {
        self.founding.update(cx, |founding, cx| {
            founding.write_record = |_| Box::pin(std::future::ready(Ok(())));
            founding.record = Some(Record {
                consent: Some((self.network.clone(), 7)),
                keyring: Some("a keyring".to_owned()),
                words: Some(Words {
                    phrase: PAPER.join(" ").into(),
                    written,
                }),
                ..record(&self.node)
            });
            founding.words_moved(cx);
        });
    }

    fn words(&self, cx: &mut TestAppContext) -> (WordsStand, bool) {
        let shown = self
            .account
            .read_with(cx, |account, _| account.phrase().is_some());
        let stand = self.founding.read_with(cx, |this, _| this.state.words);
        (stand, shown)
    }

    fn write_words(&self, cx: &mut TestAppContext) {
        self.account.update(cx, |account, cx| {
            account.phrase_written_down(cx);
            let asked = account.get().quiz.expect("three words asked back");
            account.recovery_words_typed(asked.map(|nth| PAPER[nth].to_owned()), cx);
        });
        cx.run_until_parked();
    }
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn words_are_made_only_for_a_node_elsewhere_and_kept_before_they_are_shown(
    cx: &mut TestAppContext,
) {
    let keyed = || ducktape_founding::keyed(&crate::contract::testing::FakeKey([5; 32]));
    let made = |workspace: Option<&str>, cx: &mut TestAppContext| {
        let at = Attaching::new(cx);
        let kept = Record {
            workspace: workspace.map(std::path::PathBuf::from),
            ..record(&at.node)
        };
        let shown = |cx: &mut TestAppContext| {
            at.account
                .read_with(cx, |account, _| account.phrase().cloned())
        };
        at.founding.update(cx, |founding, cx| {
            founding.record = Some(kept);
            founding.keep_keyring("a keyring".to_owned(), keyed(), cx);
        });
        assert_eq!(shown(cx), None, "shown before this device keeps them");
        at.founding.update(cx, |founding, cx| {
            founding.write_record = |_| Box::pin(std::future::ready(Ok(())));
            founding.keep_keyring("a keyring".to_owned(), keyed(), cx);
        });
        cx.run_until_parked();
        let words = at.founding.read_with(cx, |founding, _| {
            founding.words().map(|words| words.phrase.0.clone())
        });
        assert_eq!(shown(cx), words);
        words.is_some()
    };
    assert!(made(None, cx));
    assert!(!made(Some("/nodes/a"), cx));
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn words_written_while_the_record_is_being_kept_stop_nothing_and_are_kept_with_it(
    cx: &mut TestAppContext,
) {
    static KEPT: std::sync::Mutex<Vec<Option<bool>>> = std::sync::Mutex::new(Vec::new());
    let at = Attaching::new(cx);
    at.with_words(false, cx);
    let went_on = std::rc::Rc::new(std::cell::Cell::new(false));
    let going = went_on.clone();
    at.founding.update(cx, |founding, cx| {
        founding.write_record = |record| {
            let words = record.and_then(|record| record.words);
            KEPT.lock().unwrap().push(words.map(|words| words.written));
            Box::pin(std::future::ready(Ok(())))
        };
        founding.keep(move |_, _| going.set(true), cx);
    });
    at.write_words(cx);
    assert_eq!(*KEPT.lock().unwrap(), [Some(false), Some(true)]);
    assert_eq!(at.words(cx), (WordsStand::Written, false));
    assert!(went_on.get(), "what waited on the record went no further");
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn words_not_written_yet_come_back_with_the_founding_and_are_never_lost_from_the_screen(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    at.with_words(false, cx);
    assert_eq!(at.words(cx), (WordsStand::ToWrite, true));
    let held = at
        .founding
        .read_with(cx, |founding, _| founding.record.clone());
    at.founding
        .update(cx, |founding, cx| founding.take(Course::Leave, cx));
    assert_eq!(at.words(cx), (WordsStand::Unmade, false));
    at.founding
        .update(cx, |founding, cx| founding.opened(Ok(held), cx));
    assert_eq!(at.words(cx), (WordsStand::ToWrite, true));
    at.account
        .update(cx, |account, cx| account.put_words_away(cx));
    assert_eq!(at.words(cx), (WordsStand::ToWrite, true));
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn the_desk_waits_for_the_words_and_the_account_holds_them_before_it_opens(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let arrived = at.arrivals(cx);
    at.with_words(false, cx);
    at.opening(cx);
    at.known(Some(4), cx);
    assert!(matches!(at.stage(cx), Stage::Opening(_)));
    assert_eq!(at.words(cx), (WordsStand::ToWrite, true));
    at.write_words(cx);
    assert_eq!(at.words(cx), (WordsStand::Written, false));
    assert!(arrived.borrow().is_empty(), "the account has no words yet");
    at.founding.update(cx, |founding, cx| {
        founding.call = None;
        founding.words_refused(Phrase::as_is("The node went away."), cx);
        let offered = [Course::TryAgain, Course::WithoutWords];
        assert_eq!(courses(&founding.state)[..2], offered);
        founding.clear_error(cx);
        founding.words_added(cx);
    });
    assert_eq!(arrived.borrow().len(), 1);
    let made = at
        .account
        .read_with(cx, |account, _| account.get().recovery_made);
    assert!(made);
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn words_put_off_or_refused_never_keep_the_founder_from_the_desk(cx: &mut TestAppContext) {
    let put_off = Attaching::new(cx);
    let arrived = put_off.arrivals(cx);
    put_off.with_words(false, cx);
    put_off
        .founding
        .update(cx, |founding, cx| founding.words_later(cx));
    assert_eq!(put_off.words(cx), (WordsStand::PutOff, false));
    cx.run_until_parked();
    put_off.opening(cx);
    put_off.known(Some(4), cx);
    assert_eq!(arrived.borrow().len(), 1);

    let refused = Attaching::new(cx);
    let arrived = refused.arrivals(cx);
    refused.with_words(true, cx);
    refused.opening(cx);
    refused.known(Some(4), cx);
    assert!(arrived.borrow().is_empty());
    refused.founding.update(cx, |founding, cx| {
        founding.call = None;
        founding.words_refused(Phrase::as_is("The network refused it."), cx);
        founding.take(Course::WithoutWords, cx);
    });
    cx.run_until_parked();
    assert_eq!(arrived.borrow().len(), 1);
    let made = refused
        .account
        .read_with(cx, |account, _| account.get().recovery_made);
    assert!(!made, "a refused key is not a way back in");
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn the_founders_device_may_move_its_key_wherever_the_words_stand(cx: &mut TestAppContext) {
    let public = |byte: u8| format!("{byte:02x}").repeat(32);
    let opened = |written: bool, seated: u8, cx: &mut TestAppContext| {
        let at = Attaching {
            node: String::new(),
            key: public(seated),
            ..Attaching::new(cx)
        };
        at.with_words(written, cx);
        at.opening(cx);
        let seat = at
            .account
            .read_with(cx, |account, _| account.seat().clone());
        seat.seat_device_keys(vec![public(5), public(6)]);
        at.known(Some(4), cx);
        at
    };
    let moves = |at: &Attaching, cx: &mut TestAppContext| {
        let key = std::sync::Arc::new(crate::contract::testing::FakeKey([6; 32]));
        let seat = at
            .account
            .read_with(cx, |account, _| account.seat().clone());
        futures::executor::block_on(seat.seat_key(key));
        at.account.update(cx, |account, cx| account.seat_moved(cx));
        let signer = at
            .account
            .read_with(cx, |account, _| account.get().signer_key().to_owned());
        assert_eq!(signer, public(6));
    };
    let goes_on = |at: &Attaching, cx: &mut TestAppContext| match at.stage(cx) {
        Stage::Opening(opening) => assert_eq!(opening.stopped, None),
        other => panic!("not opening: {other:?}"),
    };

    let writing = opened(false, 5, cx);
    let arrived = writing.arrivals(cx);
    moves(&writing, cx);
    goes_on(&writing, cx);
    assert_eq!(writing.words(cx), (WordsStand::ToWrite, true));
    writing.write_words(cx);
    goes_on(&writing, cx);
    writing.founding.update(cx, |founding, cx| {
        founding.call = None;
        founding.clear_error(cx);
        founding.words_added(cx);
    });
    assert_eq!(arrived.borrow().len(), 1, "written, then added");

    let refused = opened(true, 5, cx);
    let arrived = refused.arrivals(cx);
    refused.founding.update(cx, |founding, cx| {
        founding.call = None;
        founding.words_refused(Phrase::as_is("The network refused it."), cx);
    });
    moves(&refused, cx);
    refused.founding.update(cx, |founding, cx| {
        founding.take(Course::WithoutWords, cx);
    });
    cx.run_until_parked();
    assert_eq!(arrived.borrow().len(), 1, "refused, then gone without");

    let resumed = opened(true, 6, cx);
    let arrived = resumed.arrivals(cx);
    goes_on(&resumed, cx);
    resumed.founding.update(cx, |founding, cx| {
        founding.call = None;
        founding.words_added(cx);
    });
    assert_eq!(arrived.borrow().len(), 1, "taken up after the move");
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn going_in_without_the_words_is_pressed_again_when_this_device_could_not_keep_it(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let arrived = at.arrivals(cx);
    at.with_words(true, cx);
    at.opening(cx);
    at.known(Some(4), cx);
    let without = |keeps: bool, cx: &mut TestAppContext| {
        at.founding.update(cx, |founding, cx| {
            founding.write_record = match keeps {
                true => |_| Box::pin(std::future::ready(Ok(()))),
                false => |_| {
                    Box::pin(std::future::ready(Err(Phrase::as_is(
                        "The keychain is shut.",
                    ))))
                },
            };
            founding.take(Course::WithoutWords, cx);
        });
        cx.run_until_parked();
        at.founding
            .read_with(cx, |founding, _| founding.state.error.clone())
    };
    at.founding.update(cx, |founding, cx| {
        founding.call = None;
        founding.words_refused(Phrase::as_is("The network refused it."), cx);
    });
    assert_eq!(without(false, cx), Phrase::as_is("The keychain is shut."));
    assert!(arrived.borrow().is_empty());
    assert!(without(true, cx).is_empty());
    assert_eq!(arrived.borrow().len(), 1);
}

#[cfg(feature = "recovery")]
#[gpui_kit::test]
fn the_words_finish_by_themselves_once_the_three_asked_are_right(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let words = ["canoe", "pond", "forest", "lamp"];
    at.account.update(cx, |account, cx| {
        account.recovery_key_start(words.join(" ").into(), cx);
        account.phrase_written_down(cx);
        let asked = account.get().quiz.expect("three words asked back");
        let right = asked.map(|nth| words[nth].to_owned());
        let mut wrong = right.clone();
        wrong[2] = "river".to_owned();
        account.recovery_words_typed(wrong.clone(), cx);
        assert!(
            account.get().error.is_empty(),
            "nothing is refused as it is typed"
        );
        assert!(!account.words_match(&wrong));
        assert!(account.words_match(&right));
        assert!(account.phrase_check(wrong, cx).is_none());
        assert!(!account.get().error.is_empty(), "asked with Enter, it says");
        assert!(account.phrase_check(right, cx).is_some());
    });
}

#[gpui_kit::test]
fn a_key_this_device_moves_keeps_the_words_and_only_another_key_puts_them_away(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let shown = |cx: &mut TestAppContext| at.screen.read_with(cx, |screen, _| *screen.get());
    let words = |cx: &mut TestAppContext| {
        at.account.read_with(cx, |account, _| {
            (account.phrase().is_some(), account.get().quiz.is_some())
        })
    };
    let public = |byte: u8| format!("{byte:02x}").repeat(32);
    let seat = at.account.update(cx, |account, _| {
        account.seed_network("", "moving", "");
        account.seat().clone()
    });
    seat.seat_device_keys(vec![public(1), public(2)]);
    let seated = |byte: u8, cx: &mut TestAppContext| {
        let key = std::sync::Arc::new(crate::contract::testing::FakeKey([byte; 32]));
        futures::executor::block_on(seat.seat_key(key));
        at.account.update(cx, |account, cx| account.seat_moved(cx));
    };
    seated(1, cx);
    let founder = Some((4, "eddy".to_owned()));
    at.account.update(cx, |account, cx| {
        account.resolved("", &public(1), founder.clone(), cx);
        account.words_shown("four words of it".to_owned().into(), cx);
    });
    assert_eq!(words(cx), (true, false));
    seated(2, cx);
    assert_eq!(shown(cx), Screen::Founding);
    assert_eq!(
        words(cx),
        (true, false),
        "the words left the screen as they were written down"
    );
    at.account.update(cx, |account, cx| {
        assert_eq!(account.get().signer_key(), public(2));
        assert_eq!(account.get().account, Some(founder));
        account.phrase_written_down(cx);
    });
    assert_eq!(words(cx), (true, true), "the words were dropped");
    seated(3, cx);
    assert_eq!(shown(cx), Screen::Founding, "the network is still opened");
    assert_eq!(words(cx), (false, false), "another key, another's words");
    at.account.read_with(cx, |account, _| {
        assert_eq!(account.get().account, None, "another key, another account");
    });
}

#[gpui_kit::test]
fn names_a_node_refuses_are_asked_again_and_never_sent_again_by_themselves(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let details = || Waiting::Details {
        level: noded_client::wire::setup::LEVEL,
        node: vec![2; 32],
    };
    let telling = |cx: &mut TestAppContext| {
        at.founding
            .read_with(cx, |founding, _| founding.call.is_some())
    };
    let confirm = |cx: &mut TestAppContext| {
        at.founding.update(cx, |founding, cx| {
            founding.confirm(["pond", "Ada", "", ""].map(str::to_owned), cx)
        });
    };
    at.founding.update(cx, |founding, _| {
        founding.asking = ducktape_founding::asking(&setup_code()).ok();
        founding.record = Some(record(&at.node));
    });
    at.hear(1, details(), cx);
    assert!(!telling(cx));
    confirm(cx);
    assert!(telling(cx), "the names go to the node once confirmed");
    at.founding.update(cx, |founding, cx| {
        founding.told(Err(Phrase::as_is("The node refuses this name.")), cx);
        founding.watch_again(cx);
    });
    at.hear(2, details(), cx);
    assert!(!telling(cx), "the refused names were sent again");
    confirm(cx);
    assert!(telling(cx));
}

#[gpui_kit::test]
fn a_page_the_founding_opens_is_caught_back_only_while_the_node_still_asks_for_it(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let page = |back: &str| {
        Waiting::Input(Input {
            title: "Sign in".to_owned(),
            caption: String::new(),
            kind: InputKind::Open {
                url: "https://example.com/authorize".to_owned(),
                back: back.to_owned(),
            },
        })
    };
    let stands = |cx: &mut TestAppContext| {
        let caught = at
            .founding
            .read_with(cx, |founding, _| founding.catching.is_some());
        (caught, at.attached(cx).pasted)
    };
    at.hear(5, page(""), cx);
    assert_eq!(
        stands(cx),
        (false, true),
        "a page that comes back to no loopback is pasted"
    );
    let loopback = page("http://127.0.0.1:1455/auth/callback");
    at.hear(6, loopback.clone(), cx);
    assert_eq!(stands(cx), (true, false), "it comes back by itself");
    at.hear(7, loopback, cx);
    assert_eq!(stands(cx), (true, false), "asked again, it is still caught");
    at.hear(8, Waiting::Working, cx);
    assert_eq!(
        stands(cx),
        (false, false),
        "the founding moved on, so the page's return is no longer caught"
    );
}

#[gpui_kit::test]
fn a_page_opens_by_itself_only_where_a_press_here_led_to_it(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let page = |url: &str| {
        Waiting::Input(Input {
            title: "Sign in".to_owned(),
            caption: String::new(),
            kind: InputKind::Open {
                url: url.to_owned(),
                back: String::new(),
            },
        })
    };
    at.hear(1, page("https://example.com/taken-up"), cx);
    assert_eq!(cx.opened_url(), None, "nobody here asked for it");
    let mut ways = choose(false);
    let Waiting::Input(input) = &mut ways else {
        unreachable!()
    };
    let InputKind::Choose { choices, .. } = &mut input.kind else {
        unreachable!()
    };
    for choice in choices {
        choice.chosen = false;
    }
    at.hear(2, ways, cx);
    at.founding
        .update(cx, |founding, cx| founding.toggle("chat".to_owned(), cx));
    at.hear(3, page("https://example.com/pressed"), cx);
    let opened = cx.opened_url();
    assert_eq!(opened.as_deref(), Some("https://example.com/pressed"));
}

#[gpui_kit::test]
fn a_founding_left_is_gone_on_with_from_the_first_screen(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let shown = |cx: &mut TestAppContext| at.screen.read_with(cx, |screen, _| *screen.get());
    at.founding.update(cx, |founding, cx| {
        assert_eq!(founding.entry(), Entry::New);
        founding.record = Some(record(&at.node));
        assert_eq!(founding.entry(), Entry::GoOn(None));
        founding.record = Some(Record {
            consent: Some((at.network.clone(), 7)),
            ..record(&at.node)
        });
        founding.take(Course::Leave, cx);
        assert_eq!(founding.entry(), Entry::GoOn(Some("pond")));
    });
    assert_eq!(shown(cx), Screen::Connect);
    at.founding.update(cx, |founding, cx| {
        founding.record = None;
        founding.stage(Stage::Installing(install_steps(1)), cx);
        founding.edit(|state| state.network = "pond".into(), cx);
        founding.show(Screen::Founding, cx);
        founding.take(Course::Leave, cx);
    });
    assert_eq!(shown(cx), Screen::Connect);
    at.founding.update(cx, |founding, cx| founding.open(cx));
    assert_eq!(shown(cx), Screen::Founding);
    assert_eq!(
        at.stage(cx),
        Stage::Names,
        "the names typed are still there"
    );
}

#[gpui_kit::test]
fn a_founding_ended_in_another_window_is_offered_no_more(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let left = Record {
        consent: Some((at.network.clone(), 7)),
        ..record(&at.node)
    };
    at.founding.update(cx, |founding, cx| {
        founding.take(Course::Leave, cx);
        founding.recalled(Ok(Some(left.clone())), cx);
        assert_eq!(founding.entry(), Entry::GoOn(Some("pond")));
        founding.recalled(Ok(None), cx);
        assert_eq!(founding.entry(), Entry::New, "read again on the way back");
        founding.record = Some(left);
        founding.opened(Ok(None), cx);
        assert_eq!(founding.state.stage, Stage::Names);
        founding.take(Course::Back, cx);
        assert_eq!(founding.entry(), Entry::New, "pressed before it was");
    });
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

fn setup_code() -> String {
    node_seal::SetupCode::mint().to_string()
}

fn record(endpoint: &str) -> Record {
    Record {
        endpoint: endpoint.to_owned(),
        code: setup_code(),
        consent: None,
        workspace: None,
        keyring: None,
        words: None,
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
    let code = setup_code();
    founding.update(cx, |founding, cx| {
        let node = "http://127.0.0.1:8545".to_owned();
        founding.linked(node, code.clone(), Ok(None), cx)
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
        words: None,
    };
    founding.update(cx, |founding, cx| {
        founding.taken_on(kept.clone(), Ok(()), cx)
    });
    let after = founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(after, (false, Some(kept), true));
}

#[gpui_kit::test]
fn a_setup_link_opened_again_goes_on_with_the_founding_this_device_keeps(cx: &mut TestAppContext) {
    let founding = device(cx);
    let kept = Record {
        consent: Some(("pond".to_owned(), 7)),
        keyring: Some("held".to_owned()),
        ..record("http://127.0.0.1:8545")
    };
    let (node, code) = (kept.endpoint.clone(), kept.code.clone());
    founding.update(cx, |founding, cx| {
        founding.attach(node.clone(), code.clone(), cx);
        assert!(
            founding.keeping.is_none(),
            "written over before it was read"
        );
        founding.linked(node, code, Ok(Some(kept.clone())), cx);
    });
    let after = founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(after, (false, Some(kept), true));
}

#[gpui_kit::test]
fn a_founding_this_device_cannot_keep_says_why_and_is_not_watched(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let refused = Phrase::as_is("The keychain refused the founding.");
    let kept = record(&at.node);
    at.founding.update(cx, |founding, cx| {
        founding.taken_on(kept, Err(refused.clone()), cx)
    });
    let after = at.founding.read_with(cx, |founding, _| standing(founding));
    assert_eq!(after, (false, None, false));
    let error = at
        .founding
        .read_with(cx, |founding, _| founding.get().error.clone());
    assert_eq!(error, refused);
}

#[gpui_kit::test]
fn nothing_is_installed_or_reached_before_every_answer_beside_it_is_right(cx: &mut TestAppContext) {
    let founding = device(cx);
    let node = "http://127.0.0.1:1";
    let code = setup_code();
    founding.update(cx, |this, cx| {
        this.ask_names(NodeAt::Elsewhere, cx);
        let refused = [
            ["pond", " ", node, &code],
            ["pond", "Ada", "", &code],
            ["pond", "Ada", node, "not a code"],
        ];
        let mut said = Vec::new();
        for typed in refused {
            this.confirm(typed.map(str::to_owned), cx);
            assert_eq!(this.state.stage, Stage::Names, "{typed:?}");
            assert!(this.named.is_none(), "{typed:?}");
            assert!(this.keeping.is_none(), "{typed:?}");
            assert!(this.call.is_none(), "{typed:?}");
            said.push(std::mem::take(&mut this.state.error));
        }
        assert_eq!(said[0], Unnamed::Founder.said());
        assert_eq!(said[1], noded_client::endpoint::ENDPOINT_REFUSAL.into());
        assert!(!said[2].is_empty());
        this.confirm(["pond", "Ada", node, &code].map(str::to_owned), cx);
        assert!(matches!(this.state.stage, Stage::Attached(_)));
        assert!(this.keeping.is_some());
        assert_eq!(this.state.network, "pond");
    });
}

#[gpui_kit::test]
fn automatic_key_consent_is_only_for_the_network_the_person_confirmed(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    at.founding.update(cx, |this, _| {
        this.record = Some(record(&at.node));
        this.named = ducktape_founding::named(&at.network, "Ada").ok();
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
            Box::pin(std::future::ready(Err(Phrase::as_is("Consent not saved"))))
        };
        founding.found(cx);
    });
    let after = at.founding.read_with(cx, |founding, _| standing(founding));
    let consented = Record {
        consent: Some((at.network.clone(), 7)),
        ..kept
    };
    assert_eq!(after, (true, Some(consented), false));
    let making = at
        .founding
        .read_with(cx, |founding, _| founding.call.is_some());
    assert!(!making, "the key is made before the consent is kept");
    cx.run_until_parked();
    at.founding.read_with(cx, |founding, _| {
        assert!(founding.keeping.is_none());
        assert!(founding.call.is_none());
        assert_eq!(founding.get().error, Phrase::as_is("Consent not saved"));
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

fn giving_up(at: &Attaching, cx: &mut TestAppContext) -> Entity<super::Teardown> {
    at.founding.update(cx, |founding, cx| {
        founding.record = Some(Record {
            consent: Some((at.network.clone(), 7)),
            ..record(&at.node)
        });
        founding.state.node = Found::Here("/nodes/a".into());
        let signer = std::sync::Arc::new(crate::contract::testing::FakeKey([5; 32]));
        founding.founder = Some(Founder {
            consent: Consent {
                network: at.network.clone(),
                founded: 7,
                key: vec![5; 32],
            },
            signer,
        });
        founding.take(Course::Remove, cx);
        founding.teardown.clone()
    })
}

#[gpui_kit::test]
fn a_node_with_a_founder_key_is_removed_only_once_the_person_confirmed_it(cx: &mut TestAppContext) {
    let keys = What::Keys("/keys/pond".into());
    let computer = crate::contract::testing::computer_for_test(None, vec![keys.clone()]);
    let at = Attaching::new(cx);
    let teardown = giving_up(&at, cx);
    cx.run_until_parked();
    let phase = teardown.read_with(cx, |teardown, _| teardown.get().phase());
    assert_eq!(phase, super::super::Phase::Confirming);
    assert!(computer.removed().is_empty(), "deleted before the confirm");
    teardown.update(cx, |teardown, cx| teardown.end(cx));
    cx.run_until_parked();
    let removed = vec![Step::Node("/nodes/a".into()), Step::Place(keys)];
    assert_eq!(computer.removed(), removed);
    at.founding.read_with(cx, |founding, _| {
        assert!(founding.record.is_none());
        assert!(founding.founder.is_none());
        assert_eq!(founding.get().node, Found::Nowhere);
    });
}

#[gpui_kit::test]
fn a_founding_whose_removal_is_cancelled_goes_on(cx: &mut TestAppContext) {
    let computer = crate::contract::testing::computer_for_test(None, Vec::new());
    let at = Attaching::new(cx);
    let teardown = giving_up(&at, cx);
    cx.run_until_parked();
    teardown.update(cx, |teardown, cx| teardown.close(cx));
    cx.run_until_parked();
    assert!(computer.removed().is_empty());
    at.founding.read_with(cx, |founding, _| {
        assert!(founding.record.is_some());
        assert!(!founding.get().busy);
        assert_eq!(founding.get().node, Found::Here("/nodes/a".into()));
    });
}

#[gpui_kit::test]
fn a_node_that_says_no_network_fails_no_founding_and_can_be_removed_from_it(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let unsaid = Found::Unsaid(vec![(
        "/nodes/b".into(),
        Phrase::as_is("it does not decode"),
    )]);
    at.founding.update(cx, |founding, cx| {
        founding.found_workspace(Ok(unsaid), cx);
        assert!(founding.get().error.is_empty());
        let open = courses(founding.get());
        assert_eq!(open, [Course::Leave, Course::Forget, Course::Remove]);
    });
}

#[test]
fn a_saved_network_is_looked_up_on_this_computer_regardless_of_its_endpoint() {
    let mut saved = Record {
        endpoint: "http://127.0.0.1:8844".into(),
        consent: None,
        code: String::new(),
        workspace: None,
        keyring: None,
        words: None,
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
        let silent = "error sending request for url (http://127.0.0.1:61785/v1/setup/ask)";
        founding.stop(Phrase::as_is(silent), cx);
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
        [Course::TryAgain, Course::Leave, Course::Forget]
    );
}

#[gpui_kit::test]
fn a_resumed_founding_whose_key_cannot_be_read_says_why_and_can_be_forgotten(
    cx: &mut TestAppContext,
) {
    let at = Attaching::new(cx);
    let network = at.network.clone();
    let lost = Phrase::as_is("The keychain refused the key.");
    at.founding.update(cx, |founding, cx| {
        founding.begin(cx);
        let taken_up = super::Keying::ForAct;
        founding.keyed(network, 7, taken_up, Err(lost.clone()), cx);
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
        [Course::TryAgain, Course::Leave, Course::Forget]
    );
}

#[test]
fn a_resumed_founding_takes_up_the_key_found_made_under_the_keyring_it_kept() {
    use crate::backend::founding::{founder_key, held_founder_key};
    let found = futures::executor::block_on(founder_key("taken-up", 7));
    let (keyring, made) = found.expect("found makes the founder's key");
    assert_eq!(made.scheme(), abi::Scheme::MlDsa65);
    assert!(
        !crate::contract::testing::held_key_for_test(&keyring, crate::contract::KeyKind::Ed25519),
        "founding made a classical key"
    );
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
    assert!(
        said.of(Tongue::English).contains("no longer holds"),
        "{said:?}"
    );
    let held = crate::contract::testing::held_key_for_test;
    assert!(
        !held("lost-key", crate::contract::KeyKind::MlDsa65),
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
    let classical = crate::contract::testing::keep_classical_key_for_test("founded-classical");
    let old = held_founder_key(Some("founded-classical".to_owned()), "founded-classical", 7);
    let (_, old) = futures::executor::block_on(old).expect("an older build's founder key is held");
    assert_eq!(old.public_key(), classical.public_key());
    let unmarked = futures::executor::block_on(held_founder_key(None, "mark-gone", 7));
    assert!(unmarked.is_err_and(|said| said.of(Tongue::Korean).contains("더는 없어")));
}

#[gpui_kit::test]
fn a_resumed_founding_takes_up_no_key_while_its_node_still_asks_for_one(cx: &mut TestAppContext) {
    let at = Attaching::new(cx);
    let kept = Record {
        consent: Some((at.network.clone(), 7)),
        ..record(&at.node)
    };
    at.founding
        .update(cx, |founding, cx| founding.go_on(kept, cx));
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
    assert!(error.is_empty(), "{error:?}");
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
        .update(cx, |founding, cx| founding.go_on(kept, cx));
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
    let refused = refused.of(Tongue::English);
    assert!(!refused.contains("on another device"), "{refused}");
}

async fn next_ask(
    listener: &tokio::net::TcpListener,
    answering: &node_seal::channel::Answering,
) -> (tokio::net::TcpStream, SetupAsk) {
    use tokio::io::AsyncReadExt as _;
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    let head = String::from_utf8(head).unwrap().to_lowercase();
    let length = head.split("content-length: ").nth(1).unwrap();
    let length = length.split("\r\n").next().unwrap().parse().unwrap();
    let mut closed = vec![0; length];
    stream.read_exact(&mut closed).await.unwrap();
    let (ask, _) = answering.take(&closed).unwrap();
    (stream, abi::decode(&ask).unwrap())
}

#[gpui_kit::test]
async fn a_node_is_asked_in_the_language_chosen_in_settings(cx: &mut TestAppContext) {
    use crate::session::slice::on_runtime;
    cx.executor().allow_parking();
    let founding = device(cx);
    let code = node_seal::SetupCode::mint();
    let asking = ducktape_founding::asking(&code.to_string()).unwrap();
    let answering = node_seal::channel::Answering::new(code);
    asking.heard_run(answering.run().bytes()).unwrap();
    let listener = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let listener = listener.await.unwrap();
    let attached = Attached {
        endpoint: format!("http://{}", listener.local_addr().unwrap()),
        ..Attached::default()
    };
    cx.update(|cx| crate::locale::choose(Some("ko-KR"), cx));
    founding.update(cx, |founding, cx| {
        founding.stage(Stage::Attached(attached), cx);
        founding.asking = Some(asking);
        founding.watch(super::first_watch(), cx);
    });
    let (_unanswered, watched) = on_runtime(next_ask(&listener, &answering)).await;
    assert!(matches!(watched, SetupAsk::WatchFor { .. }), "{watched:?}");
    assert_eq!(watched.languages(), ["ko-KR"]);
    founding.update(cx, |founding, cx| {
        founding.tell_at(super::first_watch(), super::Said::Restart, cx);
    });
    let (_unanswered, said) = on_runtime(next_ask(&listener, &answering)).await;
    assert!(matches!(said, SetupAsk::SayFor { .. }), "{said:?}");
    assert_eq!(said.languages(), ["ko-KR"]);
}
