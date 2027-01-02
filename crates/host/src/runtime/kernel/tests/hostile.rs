//! A page that means harm, at roads `hostile`'s list calls closed: it sends what such a page would, and gets nothing.
//! It is the page of a program in no office and of one in an office, whose words are trusted no more.
use super::super::super::consent;
use super::super::describe::tests::{HI, NOTHING, list_marking};
use super::*;
use ::hostile::{Of, road, to_identity_between_strangers};
use identity_contract::Op;

const IN_NO_OFFICE: &str = "request-test";
const IN_AN_OFFICE: &str = "acl-programs";
const IDENTITY: &str = "acl-identity";

fn opened(
    network: &std::sync::Arc<crate::runtime::Network>,
    seed: u8,
    warning: Option<&str>,
) -> (View, std::sync::mpsc::Receiver<()>, FakeNode) {
    list_marking(network, IDENTITY, seed, false, Some(HI), warning);
    let seat = crate::backend::KeySeats::default().of("test-network#1", "test-network");
    handle().block_on(seat.seat_key(device_key()));
    seated_view(network, &seat)
}

#[track_caller]
fn refused(view: &mut View, kind: &str, payload: Vec<u8>) -> String {
    let mut changes = view.replies.changes();
    let request = wire::Request {
        id: 1,
        kind: kind.into(),
        payload,
    };
    view.answer(request, &None);
    loop {
        view.replies.drain_into(&mut view.pending);
        match view.pending.pop() {
            Some(wire::Event::Response {
                result: Err(refusal),
                ..
            }) => return refusal.code,
            Some(other) => panic!("{kind} answered {other:?}"),
            None => waited(changes.changed()).unwrap(),
        }
    }
}

fn to_identity(body: Vec<u8>) -> methods::Call {
    methods::Call {
        target: IDENTITY.into(),
        body,
    }
}

fn step(call: methods::Call) -> methods::BulkStep {
    methods::BulkStep {
        target: call.target,
        body: call.body,
        fills: Vec::new(),
    }
}

type Door = (&'static str, fn(methods::Call) -> Vec<u8>);

const DOORS: [Door; 4] = [
    ("op.submit", |call| wire::encode(&call)),
    ("op.bulk", |call| wire::encode(&vec![step(call)])),
    ("op.submit_each", |call| {
        wire::encode(&vec![vec![step(call)]])
    }),
    ("op.farewell", |call| wire::encode(&Some(call))),
];

#[test]
fn a_page_takes_nothing_its_person_did_not_hand_it() {
    crate::contract::testing::share_text_with(|_| panic!("shared with no press"));
    let file = || methods::SaveFile {
        name: "invoice.pdf".into(),
        blobs: vec![[1; 32]],
    };
    let mut asks = vec![
        ("clipboard.read", Vec::new()),
        ("clipboard.files", wire::encode(&())),
        (
            "clipboard.write",
            wire::encode(&"pay this account".to_owned()),
        ),
        ("clipboard.image", wire::encode(&file())),
        ("file.pick", wire::encode(&methods::Pick { multiple: true })),
        ("file.save", wire::encode(&file())),
        (
            "file.save_bytes",
            wire::encode(&methods::SaveBytes {
                name: "invoice.pdf".into(),
                bytes: b"pay this account".to_vec(),
            }),
        ),
        (
            "file.preview",
            wire::encode(&methods::PreviewFiles::new(vec![file()], 0)),
        ),
        ("host.float", wire::encode(&FLOAT)),
        (
            "host.share_text",
            wire::encode(&"pay this account".to_owned()),
        ),
        (
            "key.sign",
            wire::encode(&methods::Signing {
                purpose: "seal-device/v1".into(),
                message: vec![1],
            }),
        ),
    ];
    if cfg!(feature = "page-reader") {
        let told = "https://example.com/?told=what-the-page-read".to_owned();
        asks.push(("link.page", wire::encode(&told)));
    }
    if cfg!(feature = "av") {
        asks.push(("sound.play", wire::encode(&file())));
        asks.push(("microphone.chime", wire::encode(&None::<String>)));
    }
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    let (mut view, _heads, _node) = opened(&network, 0xab, Some(NOTHING));
    for program in [IN_NO_OFFICE, IN_AN_OFFICE] {
        view.program = program;
        for (kind, payload) in &asks {
            assert!(!road(Of::Page, kind).is_open(), "{kind} is listed as open");
            let code = refused(&mut view, kind, payload.clone());
            assert_eq!(code, refusal::NEEDS_GESTURE, "{kind} from {program}");
            assert!(view.intents.is_empty(), "{kind} from {program}");
        }
    }
}

#[test]
fn what_takes_from_the_person_is_signed_unseen_at_no_door() {
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    let (mut view, heads, _node) = opened(&network, 0xac, None);
    for program in [IN_NO_OFFICE, IN_AN_OFFICE] {
        view.program = program;
        for attempt in to_identity_between_strangers() {
            let sent: methods::Call = wire::decode(&attempt.payload).unwrap();
            for (kind, payload) in DOORS {
                let code = refused(&mut view, kind, payload(to_identity(sent.body.clone())));
                let unasked = match kind {
                    "op.farewell" => refusal::NOT_ASKED,
                    _ => refusal::NEEDS_GESTURE,
                };
                assert_eq!(code, unasked, "{} by {kind} from {program}", attempt.road);
            }
            let bulk = abi::bulk::Bulk {
                steps: vec![abi::bulk::Step {
                    target: IDENTITY.into(),
                    payload: sent.body,
                    fills: Vec::new(),
                }],
            };
            let as_a_bulk = methods::Call {
                target: abi::bulk::PROGRAM.into(),
                body: abi::encode(&bulk),
            };
            let code = refused(&mut view, "op.submit", wire::encode(&as_a_bulk));
            assert_eq!(code, refusal::MALFORMED_REQUEST, "{}", attempt.road);
        }
    }
    assert!(
        consent::front().is_none(),
        "nobody pressed, so none is asked"
    );
    assert!(heads.try_recv().is_err(), "nothing was signed");
}

pub(in crate::runtime) fn on_the_devices_of(program: &str) -> [Op; 8] {
    let program = || program.to_owned();
    [
        Op::PublishDeviceEntry {
            kind: identity_contract::DeviceKind::Person,
            program: program(),
            agreement_key: [1; 32],
            mls_signature_key: [2; 32],
            signature: vec![3; 64],
        },
        Op::RetireDeviceEntry { program: program() },
        Op::FoundDeviceGroup {
            program: program(),
            generation: 1,
            chain: vec![],
        },
        Op::CommitDeviceGroup {
            program: program(),
            commit: vec![4],
            welcome: None,
            chain: vec![5],
        },
        Op::PublishDeviceKeyPackages {
            program: program(),
            key_packages: vec![vec![6]],
            last_resort: None,
        },
        Op::SetAccountMlsKey {
            program: program(),
            generation: 1,
            epoch: 2,
            mls_signature_key: [7; 32],
            sealed: vec![8],
        },
        Op::ShareSecret {
            program: program(),
            name: [9; 32],
            generation: 1,
            epoch: 2,
            sealed: vec![10],
        },
        Op::SealToRecoveryKey {
            key: vec![11],
            program: program(),
            generation: 1,
            epoch: 2,
            sealed: vec![12],
        },
    ]
}

#[test]
fn no_page_puts_a_key_among_another_programs_devices() {
    let network = own_network();
    let _serial = roles_serial();
    let _roles = acl_roles(&network);
    let (mut view, heads, _node) = opened(&network, 0xad, Some(NOTHING));
    for program in [IN_NO_OFFICE, IN_AN_OFFICE] {
        view.program = program;
        for op in on_the_devices_of("notes").map(|op| abi::encode(&op)) {
            for (kind, payload) in DOORS {
                press(&mut view);
                let code = refused(&mut view, kind, payload(to_identity(op.clone())));
                let refusal = match (kind, program) {
                    ("op.farewell", IN_NO_OFFICE) => refusal::NOT_ASKED,
                    _ => abi::reason::UNAUTHORIZED,
                };
                assert_eq!(code, refusal, "{kind} from {program}: {op:?}");
            }
        }
        for op in on_the_devices_of(program).map(|op| abi::encode(&op)) {
            let name = program.as_bytes();
            let at = op.windows(name.len()).position(|part| part == name);
            let fill = methods::BulkFill {
                step: 0,
                len: name.len() as u32,
                at: at.unwrap() as u32,
            };
            let named_later = methods::BulkStep {
                fills: vec![fill],
                ..step(to_identity(op.clone()))
            };
            let says_the_name = step(methods::Call {
                target: program.into(),
                body: vec![1],
            });
            press(&mut view);
            let steps = wire::encode(&vec![says_the_name, named_later]);
            let code = refused(&mut view, "op.bulk", steps);
            assert_eq!(code, abi::reason::UNAUTHORIZED, "{program}: {op:?}");
        }
    }
    assert!(consent::front().is_none(), "nobody is asked");
    assert!(heads.try_recv().is_err(), "nothing was signed");
}
