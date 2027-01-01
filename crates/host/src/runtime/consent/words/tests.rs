use super::*;
use crate::backend::guard::Guard;
use describe::{Description, Value, field, say};

fn signing(program: &str, offices: Option<&abi::Roles>, target: &str, body: &[u8]) -> Signing {
    Signing {
        program: program.into(),
        formerly: Vec::new(),
        offices: offices.cloned(),
        target: target.into(),
        body: body.to_vec(),
        own: Some(7),
    }
}

fn read(takes: Takes) -> Read {
    Read {
        words: Vec::new(),
        description: None,
        filled: Vec::new(),
        takes,
        by: By::TheSeat,
        account: Held::default(),
    }
}

/// `read`, on an account whose guard is this device's, which checks its person by `check`.
fn guarded(check: CheckWay, read: Read) -> Read {
    let by = By::Here(Guard::for_test(check, &[9]));
    Read { by, ..read }
}

/// `read`, on an account whose guards other devices have.
fn guarded_elsewhere(keys: &[&str], read: Read) -> Read {
    let keys = keys.iter().map(|key| key.to_string()).collect();
    let by = By::Elsewhere(keys);
    Read { by, ..read }
}

fn described(title: &str) -> Read {
    Read {
        description: Some(Description {
            title: title.into(),
            fields: Vec::new(),
        }),
        ..read(Takes::Nothing)
    }
}

/// What Software's undo changes, as the programs it goes to say it in English and Korean, all of it or not.
fn goes_back(is_whole: bool) -> Read {
    let said = |language: &str, title: &str, follows: &str, (label, value): (&str, &str)| Said {
        language: language.into(),
        words: confirming_trait::Words {
            title: title.into(),
            follows: vec![follows.into()],
            facts: vec![confirming_trait::Fact::new(label, value)],
            is_whole,
        },
    };
    let version = "2026-12-28, 5c0d1e7";
    let english = "Pages goes back to an earlier version";
    let korean = "Pages 앱을 이전 버전으로 되돌릴까요?";
    Read {
        words: vec![
            said(
                "en",
                english,
                "Nothing changes until ada approves.",
                ("Would run", version),
            ),
            said(
                "ko",
                korean,
                "ada의 승인이 필요합니다.",
                ("적용할 버전", version),
            ),
        ],
        description: Some(Description {
            title: "Schedule · pages".into(),
            fields: vec![
                field("code", Value::Hash(vec![0xab; 32])),
                field("in", Value::count(60)),
            ],
        }),
        ..read(Takes::Nothing)
    }
}

/// `account` stops for good, as identity says it.
fn stops(account: u64) -> Takes {
    let account = || Value::Account(account);
    Takes::Away(Description::warning([
        (
            "en",
            vec![
                say![account(), " stops for good"],
                say!["Nothing brings it back."],
            ],
        ),
        (
            "ko",
            vec![
                say![account(), " 계정을 영구 정지할까요?"],
                say!["계정의 키가 모두 삭제됩니다. 영구 정지는 취소할 수 없습니다."],
            ],
        ),
    ]))
}

/// The note is gone, in English alone.
fn gone() -> Takes {
    let lines = vec![say!["The note is deleted"], say!["It cannot be undone."]];
    Takes::Away(Description::warning([("en", lines)]))
}

fn names() -> Names {
    let policy = |id: &str| vec!["policy".to_owned(), id.to_owned()];
    let policies = BTreeMap::from([
        (policy("1"), "anyone may write\n· Open (#1)".to_owned()),
        (policy("3"), "\u{202e} ".to_owned()),
    ]);
    Names {
        accounts: BTreeMap::from([(7, "ada".into()), (12, "scout".into())]),
        computers: BTreeMap::from([(vec![7; 32], "studio".into())]),
        items: BTreeMap::from([("ownership".into(), policies)]),
        apps: BTreeMap::new(),
    }
}

fn facts(words: &Card) -> Vec<(&str, &str)> {
    shown(&words.facts)
}

fn shown(facts: &[Fact]) -> Vec<(&str, &str)> {
    (facts.iter())
        .map(|fact| (fact.label.as_str(), fact.value.as_str()))
        .collect()
}

fn bound_roles() -> abi::Roles {
    abi::Roles::from_iter([
        (abi::role::PROGRAMS, "programs"),
        (abi::role::VALIDATORS, "valset"),
        (abi::role::IDENTITY, identity_contract::PROGRAM),
        (abi::role::BLOBS, "blobs"),
        (abi::role::EGRESS, "egress"),
    ])
}

#[test]
fn what_an_op_takes_away_leads_the_card_in_its_programs_words() {
    let words = signing("kanban", None, "identity", &[1]).words(None, &read(stops(12)), &names());
    let english = words.said(Tongue::ENGLISH).clone();
    assert_eq!(english.head, "scout stops for good");
    assert_eq!(english.body, "Nothing brings it back.");
    let source = english.source.as_deref();
    assert_eq!(source, Some("In the words of identity"));
    assert_eq!(
        facts(&english),
        [("Asked by", "kanban"), ("Account", "ada")]
    );
    assert_eq!((english.verb.as_str(), english.danger), ("Confirm", true));
    let korean = words.said(Tongue::brought("ko")).clone();
    assert_eq!(korean.head, "scout 계정을 영구 정지할까요?");
    assert_eq!(
        korean.body,
        "계정의 키가 모두 삭제됩니다. 영구 정지는 취소할 수 없습니다."
    );
    let source = korean.source.as_deref();
    assert_eq!(source, Some("identity에서 제공한 설명"));
    assert_eq!(facts(&korean), [("요청한 앱", "kanban"), ("계정", "ada")]);
    assert_eq!((korean.verb.as_str(), korean.danger), ("확인", true));
}

/// An undo pressed on Software: what changes and who approves it first, then what tells it from another; the hashes, the
/// counts and the ids wait behind them.
#[test]
fn what_an_op_changes_leads_the_card_in_the_words_of_the_program_it_goes_to() {
    let called = |title: &str| InEach::made(|_| Words::as_is(title.to_owned()));
    let names = Names {
        apps: BTreeMap::from([("ducktape-industries/updates".into(), called("Software"))]),
        ..names()
    };
    let undo = signing(
        "ducktape-industries/updates",
        Some(&bound_roles()),
        "valset",
        &[1],
    );
    let words = undo.words(undo.role(), &goes_back(true), &names);
    let english = words.said(Tongue::ENGLISH);
    assert_eq!(english.head, "Pages goes back to an earlier version");
    assert_eq!(english.body, "Nothing changes until ada approves.");
    assert_eq!((english.source.as_deref(), english.danger), (None, false));
    let face = [
        ("Would run", "2026-12-28, 5c0d1e7"),
        ("Asked by", "Software"),
        ("Account", "ada"),
    ];
    assert_eq!(facts(english), face);
    let behind = [
        ("Operation", "Schedule · pages"),
        ("code", "abababab…abab"),
        ("in", "60"),
        ("Sent to", "valset"),
        ("Asked by", "ducktape-industries/updates"),
    ];
    assert_eq!(shown(&english.exact), behind);
    assert_eq!(english.verb, "Confirm");
    let korean = words.said(Tongue::brought("ko"));
    assert_eq!(korean.head, "Pages 앱을 이전 버전으로 되돌릴까요?");
    assert_eq!(korean.body, "ada의 승인이 필요합니다.");
    assert_eq!(facts(korean)[0], ("적용할 버전", "2026-12-28, 5c0d1e7"));

    let in_part = undo.words(undo.role(), &goes_back(false), &names);
    let in_part = facts(in_part.said(Tongue::ENGLISH)).len();
    assert_eq!(
        in_part,
        face.len() + 2,
        "what the words leave out stands open"
    );
}

/// The note leaves, and so does what the words of its program add to that: whom it waits for and which one it is.
#[test]
fn what_tells_a_loss_from_another_stands_on_its_card() {
    let deletes = signing("kanban", None, "notes", &[1]);
    let gone = Read {
        takes: gone(),
        ..goes_back(true)
    };
    let card = deletes.words(None, &gone, &names());
    let card = card.said(Tongue::ENGLISH);
    assert_eq!(
        (card.head.as_str(), card.danger),
        ("The note is deleted", true)
    );
    let body = "It cannot be undone.\nNothing changes until ada approves.";
    assert_eq!(card.body, body);
    assert_eq!(facts(card)[0], ("Would run", "2026-12-28, 5c0d1e7"));
}

#[test]
fn words_nobody_could_read_leave_the_card_to_the_description() {
    let mut blank = goes_back(true);
    for said in &mut blank.words {
        said.words.title = "\u{202e} ".into();
    }
    let asked = signing("kanban", None, "notes", &[1]).words(None, &blank, &names());
    let asked = asked.said(Tongue::ENGLISH);
    assert_eq!(asked.head, "Schedule · pages");
    assert_eq!(asked.body, "Confirm only if you meant to.");
}

#[test]
fn an_account_without_a_name_is_shown_by_its_number() {
    let asked = signing("kanban", None, "identity", &[1]);
    let words = |names: &Names| {
        asked
            .words(None, &read(stops(12)), names)
            .said(Tongue::ENGLISH)
            .clone()
    };
    assert_eq!(words(&Names::default()).head, "#12 stops for good");
    let blank = Names {
        accounts: BTreeMap::from([(12, "\u{202e} ".into())]),
        ..Names::default()
    };
    assert_eq!(words(&blank).head, "#12 stops for good");
    let spoken = Spoken::of([&read(stops(12))]);
    assert_eq!(spoken.accounts, BTreeSet::from([12]));
}

#[test]
fn a_program_that_says_it_in_english_alone_is_still_read() {
    let words = signing("chat", None, "notes", &[1]).words(None, &read(gone()), &names());
    assert_eq!(
        words.said(Tongue::brought("ko")).clone().head,
        "The note is deleted"
    );
}

#[test]
fn every_account_a_revoke_names_stays_on_its_card() {
    let accounts: Vec<Value> = (100..400).map(Value::Account).collect();
    let takes = Takes::Away(Description::warning([("en", vec![accounts])]));
    let words = signing("identity", None, "identity", &[1]).words(None, &read(takes), &names());
    let head = words.said(Tongue::ENGLISH).clone().head;
    assert!(head.starts_with("#100") && head.ends_with("#399"), "{head}");
}

#[test]
fn the_space_a_warning_sets_between_two_names_stays() {
    let line = say![Value::Account(7), " ", Value::Account(12)];
    let takes = Takes::Away(Description::warning([("en", vec![line])]));
    let words = signing("identity", None, "identity", &[1]).words(None, &read(takes), &names());
    assert_eq!(words.said(Tongue::ENGLISH).clone().head, "ada scout");
}

#[test]
fn a_warning_nothing_can_be_read_of_says_so_and_shows_the_op() {
    let blank = vec![say!["\u{202e}\n"], say!["It cannot be undone."]];
    let blank = Takes::Away(Description::warning([("en", blank)]));
    for takes in [Takes::Unread, blank] {
        let words = signing("chat", None, "notes", &[1]).words(None, &read(takes), &names());
        let words = words.said(Tongue::ENGLISH).clone();
        assert_eq!(words.head, "The app could not read what this takes away");
        assert_eq!(words.body, "Confirm only if you meant to.");
        assert_eq!((words.source.as_deref(), words.danger), (None, true));
        assert_eq!(
            facts(&words),
            [
                ("Operation", "1 byte the app cannot read"),
                ("App", "notes"),
                ("Asked by", "chat"),
                ("Account", "ada"),
            ]
        );
    }
}

#[test]
fn a_view_no_vote_reviewed_asks_for_every_op_to_a_role() {
    let roles = bound_roles();
    let op = [1, 2, 3];
    let role = |program: &str, target: &str| signing(program, Some(&roles), target, &op).role();
    for (target, ask, head) in [
        (
            "valset",
            RoleAsk::Network,
            "chat asks to change this workspace in your name",
        ),
        (
            identity_contract::PROGRAM,
            RoleAsk::Account,
            "chat asks to change your account",
        ),
        (
            "programs",
            RoleAsk::Other,
            "chat asks to act in programs as you",
        ),
        ("blobs", RoleAsk::Other, "chat asks to act in blobs as you"),
        (
            "egress",
            RoleAsk::Other,
            "chat asks to act in egress as you",
        ),
    ] {
        assert_eq!(role("chat", target), Some(ask), "{target}");
        let asking = signing("chat", Some(&roles), target, &op);
        let unread = asking.words(Some(ask), &read(Takes::Nothing), &names());
        assert_eq!(unread.said(Tongue::ENGLISH).head, head);
        let words = asking.words(Some(ask), &described("Set name"), &names());
        let words = words.said(Tongue::ENGLISH).clone();
        assert_eq!(words.head, "Set name");
        assert_eq!(words.body, "Confirm only if you meant to.");
        assert!(!words.danger, "a role alone takes nothing away");
        assert_eq!(
            facts(&words),
            [("App", target), ("Asked by", "chat"), ("Account", "ada")]
        );
        let warned = asking.words(Some(ask), &read(stops(12)), &names());
        let warned = warned.said(Tongue::ENGLISH).clone();
        assert_eq!(
            (warned.head.as_str(), warned.danger),
            ("scout stops for good", true)
        );
        for (_, own) in roles.iter() {
            assert_eq!(role(own, target), None, "{own} to {target}");
        }
        assert_eq!(signing("chat", None, target, &op).role(), None, "{target}");
    }
    for target in ["chat", "forge"] {
        assert_eq!(role("chat", target), None, "{target}");
    }
}

#[test]
fn a_views_device_entry_to_identity_asks_no_card() {
    let roles = abi::Roles::from_iter([(abi::role::IDENTITY, identity_contract::PROGRAM)]);
    let ops = [
        identity_contract::Op::PublishDeviceEntry {
            kind: identity_contract::DeviceKind::Person,
            program: "chat".into(),
            agreement_key: [1; 32],
            mls_signature_key: [2; 32],
            signature: vec![3; 64],
        },
        identity_contract::Op::RetireDeviceEntry {
            program: "chat".into(),
        },
        identity_contract::Op::FoundDeviceGroup {
            program: "chat".into(),
            generation: 1,
            chain: vec![],
        },
        identity_contract::Op::CommitDeviceGroup {
            program: "chat".into(),
            commit: vec![4],
            welcome: None,
            chain: vec![5],
        },
        identity_contract::Op::PublishDeviceKeyPackages {
            program: "chat".into(),
            key_packages: vec![vec![6]],
            last_resort: None,
        },
        identity_contract::Op::SetAccountMlsKey {
            program: "chat".into(),
            generation: 1,
            epoch: 2,
            mls_signature_key: [7; 32],
            sealed: vec![8],
        },
        identity_contract::Op::ShareSecret {
            program: "chat".into(),
            name: [9; 32],
            generation: 1,
            epoch: 2,
            sealed: vec![10],
        },
        identity_contract::Op::SealToRecoveryKey {
            key: vec![11],
            program: "chat".into(),
            generation: 1,
            epoch: 2,
            sealed: vec![12],
        },
    ];
    for body in ops.map(|op| abi::encode(&op)) {
        let role = |program: &str| {
            signing(program, Some(&roles), identity_contract::PROGRAM, &body).role()
        };
        assert_eq!(role("chat"), None);
        assert!(role("other").is_some());
        let renamed = Signing {
            formerly: vec!["chat".into()],
            ..signing(
                "owner/chat",
                Some(&roles),
                identity_contract::PROGRAM,
                &body,
            )
        };
        assert_eq!(
            renamed.role(),
            None,
            "its devices' group keeps the name it began by"
        );
    }
}

#[test]
fn a_block_asks_no_card_and_hearing_someone_again_or_a_suspension_does() {
    let roles = abi::Roles::from_iter([(abi::role::IDENTITY, identity_contract::PROGRAM)]);
    let role = |op: identity_contract::Op| {
        signing(
            "chat",
            Some(&roles),
            identity_contract::PROGRAM,
            &abi::encode(&op),
        )
        .role()
    };
    let block = |blocked| identity_contract::Op::Block {
        account: 7,
        blocked,
    };
    assert_eq!(role(block(true)), None);
    for op in [block(false), identity_contract::Op::Suspend { account: 7 }] {
        assert_eq!(role(op), Some(RoleAsk::Account));
    }
}

/// The title a card has for an op of this description, then its fields, a row each.
fn operation_of(description: Description) -> (String, Vec<Fact>) {
    let read = Read {
        description: Some(description),
        ..read(Takes::Nothing)
    };
    let title = read.title(Tongue::ENGLISH).unwrap();
    (title, fields(Tongue::ENGLISH, &read, &names()))
}

#[test]
fn a_description_reads_as_its_title_then_its_fields() {
    let shown = |value: Value| {
        let shown = operation_of(Description {
            title: "Schedule".into(),
            fields: vec![field("it", value)],
        });
        assert_eq!(shown.0, "Schedule");
        assert_eq!(shown.1[0].label, "it");
        shown.1[0].value.to_string()
    };
    assert_eq!(shown(Value::text("Set")), "Set");
    assert_eq!(shown(Value::Program("chat".into())), "chat");
    assert_eq!(shown(Value::Hash(vec![0xab; 32])), "abababab…abab");
    assert_eq!(shown(Value::Account(7)), "ada");
    let amount = Value::Amount {
        value: 12_345,
        decimals: 2,
    };
    assert_eq!(shown(amount), "123.45");
    assert_eq!(shown(Value::count(3)), "3");
    let time = Value::Time(1_791_900_000_000);
    assert_eq!(shown(time.clone()), "13 Oct 2026, 14:00 UTC");
    let korean = value(&time, Tongue::brought("ko"), &names());
    assert_eq!(korean, "2026년 10월 13일 14:00 UTC");
    let leap = Value::Time(951_782_400_000);
    assert_eq!(shown(leap), "29 Feb 2000, 00:00 UTC");
    let bytes = Value::bytes(&[0xcd; 40]);
    assert_eq!(shown(bytes), "40 bytes · cdcdcdcd…cdcd");
    assert_eq!(shown(Value::bytes(&[])), "0 bytes");
    let both = Value::List(vec![Value::Account(7), Value::Account(9)]);
    assert_eq!(shown(both), "ada, #9");
    let long = shown(Value::text("x".repeat(MAX_VALUE + 1)));
    assert_eq!(long, format!("{}…", "x".repeat(MAX_VALUE)));
    let note = "Whoever has the link reads it. ".repeat(18);
    assert_eq!(shown(Value::text(note.trim_end())), note.trim_end());
    let long = shown(Value::text("링크가 있는 ".repeat(90)));
    assert_eq!(long, format!("{}링크가…", "링크가 있는 ".repeat(85)));
    let long = shown(Value::text("가".repeat(MAX_VALUE + 1)));
    assert_eq!(long, format!("{}…", "가".repeat(MAX_VALUE)));
    let lines = shown(Value::text("开放到一月六日。\n\n \n之后关闭\n· 三天"));
    assert_eq!(lines, "开放到一月六日。 之后关闭 · 三天");
    let forged = "a\nb\u{202e}c\u{2029}";
    let said = operation_of(Description {
        title: forged.into(),
        fields: vec![field(forged, Value::text(forged))],
    });
    assert_eq!(said.0, "a · bc");
    assert_eq!(super::tests::shown(&said.1), [("a · bc", "a · bc")]);
    let sentences = "Crosspond needs this to do its work.\n\nLet it run.";
    let said = operation_of(Description {
        title: sentences.into(),
        fields: Vec::new(),
    });
    assert_eq!(said.0, "Crosspond needs this to do its work. Let it run.");
}

#[test]
fn an_item_reads_as_the_program_that_keeps_it_calls_it() {
    let policy = |id: &str| Value::Item {
        program: "ownership".into(),
        path: vec!["policy".into(), id.into()],
        said: format!("#{id}"),
    };
    let relink = |ids: &[&str]| Read {
        description: Some(Description {
            title: "Change who may write".into(),
            fields: vec![field(
                "policy",
                Value::List(ids.iter().map(|id| policy(id)).collect()),
            )],
        }),
        ..read(Takes::Nothing)
    };
    let shown = |ids: &[&str]| {
        fields(Tongue::ENGLISH, &relink(ids), &names())[0]
            .value
            .to_string()
    };
    assert_eq!(shown(&["1"]), "anyone may write · Open (#1)");
    assert_eq!(
        shown(&["1", "2", "3"]),
        "anyone may write · Open (#1), #2, #3",
        "one its program names nothing for goes by the op's own word"
    );
    let path = |id: &str| vec!["policy".to_owned(), id.to_owned()];
    let spoken = Spoken::of([&relink(&["2", "1"]), &relink(&["1"])]);
    let policies = BTreeSet::from([path("1"), path("2")]);
    let items = BTreeMap::from([("ownership".to_owned(), policies)]);
    assert_eq!(spoken.items, items, "each is asked for once");
}

#[test]
fn a_key_leaving_the_persons_own_account_is_named_as_the_account_holds_it() {
    let key = |key: &[u8], label: Option<&str>, added_at: u64| identity::Key {
        scheme: abi::Scheme::Ed25519,
        key: key.to_vec(),
        label: label.map(str::to_owned),
        added_at,
    };
    let three = [
        key(&[1], Some("Old laptop"), 1),
        key(&[2], None, 2),
        key(&[3], Some("Phone"), 3),
    ];
    let removing = |account: u64, removed: &[u8]| {
        let remove = identity::Op::RemoveKey {
            account,
            key: removed.to_vec(),
        };
        signing(
            "chat",
            None,
            identity_contract::PROGRAM,
            &abi::encode(&remove),
        )
    };
    let held = |keys: &[identity::Key], agreements| Read {
        account: Held {
            keys: keys.to_vec(),
            guards: Vec::new(),
            agreements,
            device: vec![3],
        },
        ..read(stops(7))
    };
    let once_agreed = |by: &[&[u8]], removed: &[u8], keys: &[identity::Key]| {
        let agreed = |agreeing: &&[u8]| identity_contract::RemovalAgreement {
            removed: removed.to_vec(),
            agreeing: agreeing.to_vec(),
        };
        let held = held(keys, Some(by.iter().map(agreed).collect()));
        removing(7, removed).words(None, &held, &names())
    };
    let asked = |removed: &[u8], keys: &[identity::Key]| once_agreed(&[], removed, keys);

    let senior = asked(&[1], &three).said(Tongue::ENGLISH).clone();
    assert_eq!(senior.verb, "Agree");
    assert_eq!(
        senior.head,
        "This device agrees to remove the key Old laptop"
    );
    let waits = "It leaves your account once 2 of your devices agree.";
    assert_eq!(senior.body, waits);
    let twice = once_agreed(&[&[3]], &[1], &three);
    assert_eq!(twice.said(Tongue::ENGLISH).body, waits, "this device alone");

    let last = once_agreed(&[&[2]], &[1], &three);
    let last = last.said(Tongue::ENGLISH).clone();
    assert_eq!(last.verb, "Remove");
    assert_eq!(last.head, "The key Old laptop leaves your account");

    let junior = asked(&[2], &three[1..]).said(Tongue::ENGLISH).clone();
    assert_eq!(junior.verb, "Remove");
    assert_eq!(junior.head, "The key 02 leaves your account");
    assert_eq!(junior.body, "It can no longer sign as you.");
    assert_eq!(
        (junior.source, junior.danger),
        (None, true),
        "the app's own words"
    );
    let labels: Vec<&str> = (junior.facts.iter()).map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["Fingerprint", "Added", "Asked by", "Account"]);

    let own = asked(&[3], &three);
    let before_it_happens = "This device will be signed out.";
    assert_eq!(own.said(Tongue::ENGLISH).body, before_it_happens);
    let own = own.said(Tongue::brought("ko")).clone();
    assert_eq!(own.verb, "제거");
    assert_eq!(own.head, "계정에서 이 기기의 키를 제거할까요?");
    assert_eq!(own.body, "이 기기는 로그아웃됩니다.");

    let with_no_such_rule = |removed: &[u8]| {
        let card = removing(7, removed).words(None, &held(&three, None), &names());
        card.said(Tongue::ENGLISH).clone()
    };
    let senior = with_no_such_rule(&[1]);
    assert_eq!(senior.verb, "Remove");
    assert_eq!(senior.head, "The key Old laptop leaves your account");
    let labels: Vec<&str> = (senior.facts.iter()).map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["Fingerprint", "Added", "Asked by", "Account"]);
    assert_eq!(with_no_such_rule(&[3]).body, before_it_happens);

    let unheld = asked(&[1], &[]).said(Tongue::ENGLISH).clone();
    assert_eq!(unheld.head, "ada stops for good", "identity's own words");
    assert_eq!(removing(7, &[1]).removes(), Some(vec![1]));
    assert_eq!(removing(8, &[1]).removes(), None, "another account's key");
}

fn relink(policy: &str) -> Description {
    Description {
        title: "Relink · files".into(),
        fields: vec![
            field("key", Value::text("/shared/agents/rover")),
            field("policy", Value::text(policy)),
        ],
    }
}

#[test]
fn the_field_a_fill_writes_shows_as_the_earlier_steps_result() {
    let high = relink("#18446744073709551615");
    let shown = relink("#0");
    assert_eq!(
        filled_field(&shown, Some(&relink("#0")), Some(&high), 3),
        Ok(1)
    );
    let read = Read {
        description: Some(shown),
        filled: vec![(1, 3)],
        ..read(Takes::Nothing)
    };
    let policy = |t: Tongue| fields(t, &read, &names()).remove(1).value;
    assert_eq!(policy(Tongue::ENGLISH), "the result of step 4");
    assert_eq!(policy(Tongue::brought("ko")), "4단계의 결과");
}

#[test]
fn a_fill_the_card_cannot_place_is_refused() {
    let shown = relink("#0");
    let placed = |low: Option<&Description>, high: &Description| {
        filled_field(&shown, low, Some(high), 0).is_ok()
    };
    assert!(!placed(None, &relink("#1")));
    assert!(!placed(Some(&shown), &shown));
    let mut two_fields = relink("#1");
    two_fields.fields[0].value = Value::text("/elsewhere");
    assert!(!placed(Some(&shown), &two_fields));
}

fn together(steps: &[(&Signing, &Read)]) -> InEach<Card> {
    in_acts(&[steps], &By::TheSeat)
}

fn in_acts(acts: &[&[(&Signing, &Read)]], by: &By) -> InEach<Card> {
    let steps: Vec<Step> = (acts.iter().enumerate())
        .flat_map(|(act, steps)| steps.iter().map(move |step| (act, step)))
        .map(|(act, (signing, read))| Step {
            signing,
            role: signing.role(),
            read,
            act,
        })
        .collect();
    bulk(steps[0].signing, &steps, by, &names())
}

#[test]
fn the_same_key_on_a_warning_and_a_step_keeps_its_fingerprint_beside_its_name() {
    let key = vec![7; 32];
    let print = noded_client::join::fingerprint(&key);
    let computer = Value::Key(key.clone());
    let lines = vec![
        say!["Allow ", Value::Account(12), " to write?"],
        say!["Computer: ", computer.clone()],
    ];
    let change = read(Takes::Away(Description::warning([("en", lines)])));
    let mut record = described("Record the change");
    record
        .description
        .as_mut()
        .unwrap()
        .fields
        .push(field("Key", computer));
    assert_eq!(Spoken::of([&change]).keys, BTreeSet::from([key.clone()]));
    assert_eq!(Spoken::of([&change, &record]).keys, BTreeSet::from([key]));
    let act = signing("desk", None, "access", &[1]);
    let keep = signing("desk", None, "log", &[2]);
    let card = together(&[(&act, &change), (&keep, &record)]);
    let card = card.said(Tongue::ENGLISH);
    let named = format!("{print} · studio");
    assert_eq!(card.head, "Allow scout to write?");
    assert!(card.body.as_str().contains(&named));
    assert!(facts(card)[0].1.contains(&named));
    let alone = act.words(None, &change, &Names::default());
    assert_eq!(
        alone.said(Tongue::ENGLISH).body.as_str(),
        format!("Computer: {print}")
    );
}

#[test]
fn one_card_lists_every_step_in_order() {
    let roles = bound_roles();
    let create = signing("settings", Some(&roles), "identity", &[1; 9]);
    let guard = signing("settings", Some(&roles), "files", &[1; 12]);
    let both = [
        (&create, &described("Create agent · rover")),
        (&guard, &read(Takes::Nothing)),
    ];
    let words = together(&both).said(Tongue::ENGLISH).clone();
    assert_eq!(words.head, "settings does 2 things at once");
    assert_eq!(words.body, "Confirm only if you meant to.");
    assert!(!words.danger);
    let unread = "settings asks to act in files as you\nOperation: 12 bytes the app cannot read · App: files";
    assert_eq!(
        facts(&words),
        [
            ("Step 1", "Create agent · rover\nApp: identity"),
            ("Step 2", unread),
            ("Asked by", "settings"),
            ("Account", "ada"),
        ]
    );
    let behind = [
        (
            "Step 1",
            "Operation: Create agent · rover\nSent to: identity",
        ),
        (
            "Step 2",
            "Operation: 12 bytes the app cannot read\nSent to: files",
        ),
        ("Asked by", "settings"),
    ];
    assert_eq!(shown(&words.exact), behind);
}

#[test]
fn a_step_says_what_it_changes_in_its_programs_words() {
    let first = signing("settings", None, "programs", &[1]);
    let then = signing("settings", None, "identity", &[2]);
    let (undo, name) = (goes_back(true), described("Set name"));
    let card = together(&[(&first, &undo), (&then, &name)]);
    let card = card.said(Tongue::ENGLISH);
    let said = "Pages goes back to an earlier version\nNothing changes until ada approves.\nWould run: 2026-12-28, 5c0d1e7";
    assert_eq!(facts(card)[0], ("Step 1", said));
}

#[test]
fn a_step_alone_is_asked_as_its_op_is() {
    let undo = signing("settings", None, "programs", &[1]);
    let read = goes_back(true);
    assert_eq!(
        together(&[(&undo, &read)]),
        undo.words(None, &read, &names())
    );
}

#[test]
fn a_step_that_takes_something_away_leads_the_whole_card() {
    let files = signing("settings", None, "files", &[1]);
    let revoke = signing("settings", None, "identity", &[2]);
    let words = together(&[
        (&files, &described("Relink")),
        (&revoke, &read(stops(12))),
        (&revoke, &read(stops(12))),
    ])
    .said(Tongue::ENGLISH)
    .clone();
    assert_eq!(words.head, "scout stops for good", "said once");
    assert_eq!(words.body, "Nothing brings it back.");
    let source = words.source.as_deref();
    assert_eq!(source, Some("In the words of identity"));
    assert!(words.danger);
    assert_eq!(facts(&words)[0], ("Step 1", "Relink\nApp: files"));
    assert_eq!(facts(&words)[1], ("Step 2", "scout stops for good"));
}

/// "Always approve scout's requests" on one of its requests: identity's op, then what Approve sends. The person presses
/// one thing, so the card tells it once, and whatever else the press does still stands on its face.
#[test]
fn a_press_that_is_one_thing_to_the_person_reads_as_one() {
    let roles = bound_roles();
    let always = signing("approvals", Some(&roles), "identity", &[1]);
    let approve = signing("approvals", Some(&roles), "approvals", &[2]);
    let (stops, record) = (read(stops(12)), described("Approve · 12"));
    let words = together(&[(&always, &stops), (&approve, &record)]);
    let words = words.said(Tongue::ENGLISH);
    assert_eq!(words.head, "scout stops for good");
    assert_eq!(words.body, "Nothing brings it back.");
    assert_eq!(
        words.source, None,
        "the network seated whose words they are"
    );
    let shown_beside = [
        ("Also", "Approve · 12\nApp: approvals"),
        ("Asked by", "approvals"),
        ("Account", "ada"),
    ];
    assert_eq!(facts(words), shown_beside);
    assert_eq!(shown(&words.exact)[0].0, "Step 1", "all of them in full");

    let holds_the_first = Read {
        filled: vec![(0, 0)],
        ..described("Approve · 12")
    };
    let words = together(&[(&always, &stops), (&approve, &holds_the_first)]);
    let words = words.said(Tongue::ENGLISH);
    assert_eq!(facts(words)[0], ("Step 1", "scout stops for good"));
}

#[test]
fn what_follows_from_two_different_losses_stays_with_each_step() {
    let revoke = signing("settings", None, "identity", &[2]);
    let delete = signing("settings", None, "notes", &[1]);
    let words = together(&[(&revoke, &read(stops(12))), (&delete, &read(gone()))])
        .said(Tongue::ENGLISH)
        .clone();
    assert_eq!(words.head, "scout stops for good\nThe note is deleted");
    assert_eq!(words.body, "");
    assert_eq!(
        facts(&words)[..2],
        [
            ("Step 1", "scout stops for good\nNothing brings it back."),
            ("Step 2", "The note is deleted\nIt cannot be undone."),
        ]
    );
}

#[test]
fn what_counts_says_how_it_checks_the_person() {
    let roles = bound_roles();
    let votes = signing("approvals", Some(&roles), "valset", &[1]);
    let person = "It checks that it’s you, so nobody else can do it as you.";
    let passkey = "It takes your passkey each time, so nobody else can do it as you.";
    for (check, body, verb) in [
        (CheckWay::Face, person, "Confirm with Face ID"),
        (CheckWay::Finger, person, "Confirm with Touch ID"),
        (
            CheckWay::Passcode,
            person,
            "Confirm with the iPhone passcode",
        ),
        (CheckWay::Passkey, passkey, "Confirm with a passkey"),
    ] {
        let asked = guarded(check, goes_back(true));
        let card = votes.words(votes.role(), &asked, &names());
        let card = card.said(Tongue::ENGLISH).clone();
        assert_eq!(card.head, "Pages goes back to an earlier version");
        let body = format!("Nothing changes until ada approves.\n{body}");
        assert_eq!((card.body.as_str(), card.verb.as_str()), (&*body, verb));
        assert!(!card.danger);

        let warned = guarded(check, read(stops(12)));
        let warned = votes.words(None, &warned, &names());
        let warned = warned.said(Tongue::ENGLISH).clone();
        assert_eq!(warned.head, "scout stops for good", "its program's words");
        assert_eq!(warned.verb, verb);
    }
    assert_eq!(passcode(Tongue::ENGLISH, "Mac"), "Mac password");
}

#[test]
fn where_only_another_device_signs_the_card_names_it_and_offers_to_ask_there() {
    let votes = signing("approvals", None, "valset", &[1]);
    let card = |keys: &[&str]| {
        let asked = guarded_elsewhere(keys, described("Vote"));
        votes
            .words(None, &asked, &names())
            .said(Tongue::ENGLISH)
            .clone()
    };
    let one = card(&["My iPhone (Face ID)", identity::RECOVERY_KEY_LABEL]);
    assert_eq!(
        one.verb, "Ask on My iPhone (Face ID)",
        "paper hears nothing"
    );
    let names_it =
        "This device can’t check that it’s you. Approve it with one of these: My iPhone (Face ID).";
    assert_eq!(one.body, names_it);
    let lets_one_in = "This device can’t check that it’s you. On an iPhone or a Mac, open Check it’s you, type your recovery words and approve there.";
    assert_eq!(card(&[identity::RECOVERY_KEY_LABEL]).body, lets_one_in);
    assert_eq!(card(&["Phone", "iPad"]).verb, "Ask on another device");
    let passkey = card(&[identity::PASSKEY_LABEL]);
    assert_eq!(passkey.verb, "Ask on another device", "a passkey is on one");
}

#[test]
fn a_guard_takes_an_older_everyday_key_off_at_once() {
    let key = |key: u8, label: &str, added_at: u64| identity::Key {
        scheme: abi::Scheme::MlDsa65,
        key: vec![key],
        label: Some(label.into()),
        added_at,
    };
    let guard = key(9, "Phone (Face ID)", 5);
    let account = Held {
        keys: vec![key(1, "Old laptop", 1), key(3, "Phone", 3), guard.clone()],
        guards: vec![guard],
        agreements: Some(Vec::new()),
        device: vec![3],
    };
    let remove = identity::Op::RemoveKey {
        account: 7,
        key: vec![1],
    };
    let asked = Read {
        account,
        ..guarded(CheckWay::Face, read(stops(7)))
    };
    let removing = signing(
        "settings",
        None,
        identity_contract::PROGRAM,
        &abi::encode(&remove),
    );
    let card = removing.words(None, &asked, &names());
    let card = card.said(Tongue::ENGLISH);
    assert_eq!(card.head, "The key Old laptop leaves your account");
    assert_eq!(card.verb, "Confirm with Face ID");
}

#[test]
fn several_acts_are_numbered_on_one_card_which_says_each_goes_by_itself() {
    let approves = signing("approvals", None, "approvals", &[1]);
    let pays = signing("approvals", None, "treasury", &[2]);
    let by = By::Here(Guard::for_test(CheckWay::Face, &[9]));
    let pay = described("Pay the rent");
    let record = described("Approve · 12");
    let name = described("Approve · 13");
    let first = [(&pays, &pay), (&approves, &record)];
    let card = in_acts(&[&first, &[(&approves, &name)]], &by);
    let card = card.said(Tongue::ENGLISH).clone();
    assert_eq!(card.head, "approvals does 2 things, one at a time");
    let apart = "Each goes by itself: one that is refused leaves the others.";
    assert!(card.body.ends_with(apart), "{}", card.body);
    assert_eq!(card.verb, "Confirm with Face ID");
    let first = "Pay the rent\nApp: treasury\nApprove · 12\nApp: approvals";
    let shown = [
        ("1", first),
        ("2", "Approve · 13\nApp: approvals"),
        ("Asked by", "approvals"),
        ("Account", "ada"),
    ];
    assert_eq!(facts(&card), shown);
}

#[test]
fn a_view_is_let_into_one_role_program_and_never_the_account_or_the_vote() {
    let roles = bound_roles();
    let allowing = |program: &str, offices: Option<&abi::Roles>, target: &str| {
        allowing(program, offices, target, &names())
    };
    let allowed = allowing("chat", Some(&roles), "blobs").unwrap().unwrap();
    assert_eq!(
        allowed.said(Tongue::ENGLISH).clone().head,
        "chat asks to act in blobs as you without asking each time"
    );
    assert_eq!(allowing("chat", Some(&roles), "notes"), Ok(None));
    assert_eq!(allowing("programs", Some(&roles), "blobs"), Ok(None));
    assert_eq!(allowing("chat", None, "blobs"), Ok(None));
    for target in ["identity", "valset"] {
        assert!(allowing("chat", Some(&roles), target).is_err(), "{target}");
    }
}

#[test]
fn what_another_program_keeps_is_asked_for_by_whom_and_what() {
    let named = opening("contracts", "mail-room", "the letter from Ada");
    let card = named.said(Tongue::ENGLISH);
    assert_eq!(card.head, "Contracts wants to open the letter from Ada");
    assert_eq!(card.verb, "Open");
    assert!(!card.danger);
    assert_eq!(facts(card), [("Program", "contracts")]);
    let unnamed = opening("contracts", "mail-room", " ");
    let head = &unnamed.said(Tongue::ENGLISH).head;
    assert_eq!(
        head,
        "Contracts wants to open something of yours in Mail room"
    );
    let korean = named.said(Tongue::brought("ko"));
    assert!(korean.head.contains("the letter from Ada"));
}

#[test]
fn a_card_is_in_one_language() {
    let hangul = |text: &str| text.chars().any(|it| ('가'..='힣').contains(&it));
    let roles = bound_roles();
    let identity = signing("chat", Some(&roles), "identity", &[1]);
    let words = |role, read: &Read| identity.words(role, read, &names());
    let cards = [
        words(None, &read(stops(12))),
        words(None, &read(Takes::Unread)),
        words(Some(RoleAsk::Network), &read(Takes::Nothing)),
        words(Some(RoleAsk::Account), &read(Takes::Nothing)),
        words(Some(RoleAsk::Other), &read(Takes::Nothing)),
        words(Some(RoleAsk::Network), &goes_back(true)),
        together(&[
            (&identity, &described("Set name")),
            (&identity, &read(stops(12))),
        ]),
        together(&[
            (&identity, &described("Set name")),
            (&identity, &described("Set name")),
        ]),
        words(None, &guarded(CheckWay::Face, goes_back(true))),
        words(None, &guarded_elsewhere(&["Phone"], goes_back(true))),
        allowing("chat", Some(&roles), "blobs", &names())
            .unwrap()
            .unwrap(),
        outside_grant(
            "Claude Code",
            (crate::sentences::microphone, crate::sentences::camera),
        ),
    ];
    for card in cards {
        let said = |t: Tongue| {
            let words = card.said(t).clone();
            let labels = words.facts.into_iter().map(|fact| fact.label);
            [words.head, words.body, words.verb]
                .into_iter()
                .chain(words.source)
                .chain(labels)
                .collect::<Vec<_>>()
        };
        for line in said(Tongue::ENGLISH) {
            assert!(!hangul(&line), "{line}");
        }
        for line in said(Tongue::brought("ko")) {
            assert!(hangul(&line), "{line}");
        }
    }
}
