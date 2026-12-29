//! The notices the notifier of the program in a network's `sidebar` role files, and what the words of one
//! from before `notify.filed` come to.
use super::*;
use crate::runtime::notify::{Entry, HOST, center, wall};
use methods::{
    Delivery, FiledNotice, NoticeNews, NoticeTold, Notification, SealedNotice, UnfiledNotices,
    UnsealedNotice,
};

const SIDEBAR: &str = "filing-tests-sidebar";
const READER: u64 = 7;

fn bound(chain: &str) -> (AclRoles, std::sync::MutexGuard<'static, ()>) {
    let serial = roles_serial();
    let network = own_network();
    let roles = acl_roles(&network);
    let bound = abi::Roles::from_iter([(slot::ROLE, SIDEBAR)]);
    network.roster.bind(Some(bound));
    network
        .roster
        .list_for_test(crate::backend::views::Program {
            name: SIDEBAR.into(),
            code: abi::BlobId::Sha256([0x52; 32]),
            bare: false,
        });
    network.bind_for_test(chain);
    let session = crate::runtime::props(true, chain, "key", Some(Some(READER)), "");
    network.props.send_replace(Some(session));
    (roles, serial)
}

fn notifier(program: &'static str, chain: &str) -> View {
    let mut view = view();
    view.program = program;
    view.instance = crate::runtime::notifier::INSTANCE;
    view.connection.chain = chain.into();
    view
}

fn sends(view: &mut View, kind: &str, payload: Vec<u8>) -> Option<String> {
    let request = wire::Request {
        id: 1,
        kind: kind.into(),
        payload,
    };
    view.answer(request, &None);
    refusal_code(view)
}

fn rows(chain: &str) -> Vec<Entry> {
    let center = center().lock();
    let of_the_network = |row: &&std::sync::Arc<Entry>| row.program != HOST;
    let rows = center.entries(chain).filter(of_the_network);
    rows.map(|row| Entry::clone(row)).collect()
}

fn words() -> Notification {
    Notification {
        title: "kevin asked you".into(),
        body: "is it out?".into(),
        tag: "message/m1".into(),
        link: "duck://filing-0a1b2c3d/somebody/rooms/r1/7".into(),
        ..Notification::default()
    }
}

fn about(account: u64, news: NoticeNews) -> Vec<u8> {
    made_at(account, news, None)
}

fn made_at(account: u64, news: NoticeNews, at: Option<u64>) -> Vec<u8> {
    methods::NotifyFiled::encode_request(&FiledNotice {
        account,
        seq: 42,
        news,
        program: "somebody/rooms".into(),
        notice: words(),
        item: "r1".into(),
        title: "general".into(),
        thread: Some(3),
        at,
    })
}

#[test]
fn the_sidebars_notifier_files_a_notice_as_it_words_it_and_takes_it_back() {
    let chain = "filing#0a1b2c3d";
    let _bound = bound(chain);
    let mut other = notifier("filing-tests-other", chain);
    let filed = about(READER, NoticeNews::New);
    assert_eq!(
        sends(&mut other, "notify.filed", filed.clone()).as_deref(),
        Some(refusal::UNKNOWN_REQUEST),
        "it could file under any program's name"
    );
    let mut sidebar = notifier(SIDEBAR, chain);
    assert_eq!(
        sends(&mut sidebar, "notify.filed", about(8, NoticeNews::New)).as_deref(),
        Some(refusal::NO_READER),
        "it was told of another account's"
    );
    assert!(rows(chain).is_empty());

    assert_eq!(sends(&mut sidebar, "notify.filed", filed), None);
    let [row] = &rows(chain)[..] else {
        panic!("one row");
    };
    assert_eq!(
        (row.program.as_str(), row.item.as_str()),
        ("somebody/rooms", "r1")
    );
    assert_eq!((row.item_title.as_str(), row.thread), ("general", Some(3)));
    assert_eq!((&row.link, row.change), (&words().link, Some(42)));
    assert!(!row.read);

    let taken_back = |account| {
        let tag = words().tag;
        methods::NotifyUnfiled::encode_request(&UnfiledNotices { account, tag })
    };
    let anothers = sends(&mut sidebar, "notify.unfiled", taken_back(8));
    assert_eq!(anothers.as_deref(), Some(refusal::NO_READER));
    assert!(!rows(chain)[0].read);
    assert_eq!(
        sends(&mut sidebar, "notify.unfiled", taken_back(READER)),
        None
    );
    assert!(rows(chain)[0].read);
}

#[test]
fn what_a_notice_says_sealed_is_opened_for_the_sidebars_notifier_and_its_own_reader_alone() {
    let chain = "filing#4a1b2c3d";
    let _bound = bound(chain);
    let asks = |account, message: &[u8]| {
        methods::NotifyUnseal::encode_request(&SealedNotice {
            account,
            form: "Mina Park".into(),
            message: message.to_vec(),
            by: None,
            item: "42".into(),
        })
    };
    let mut other = notifier("filing-tests-other", chain);
    let to_another = sends(&mut other, "notify.unseal", asks(READER, b"Invoice"));
    assert_eq!(to_another.as_deref(), Some(refusal::UNKNOWN_REQUEST));
    let mut sidebar = notifier(SIDEBAR, chain);
    let of_another = sends(&mut sidebar, "notify.unseal", asks(8, b"Invoice"));
    assert_eq!(of_another.as_deref(), Some(refusal::NO_READER));

    let mut opened = |message| {
        assert_eq!(
            sends(&mut sidebar, "notify.unseal", asks(READER, message)),
            None
        );
        match awaited(&mut sidebar) {
            Some(wire::Event::Response {
                result: Ok(answer), ..
            }) => methods::NotifyUnseal::decode_reply(&answer).unwrap(),
            other => panic!("no answer: {other:?}"),
        }
    };
    let words = UnsealedNotice {
        by: Some("Mina Park".into()),
        text: "Invoice".into(),
    };
    assert_eq!(opened(b"Invoice"), Some(words));
    assert_eq!(opened(&[0xff]), None);
}

#[test]
fn a_notice_filed_late_says_when_it_happened_and_not_when_it_came() {
    let chain = "filing#3a1b2c3d";
    let _bound = bound(chain);
    let mut sidebar = notifier(SIDEBAR, chain);
    let mut files = |at| {
        let filed = made_at(READER, NoticeNews::New, at);
        assert_eq!(sends(&mut sidebar, "notify.filed", filed), None);
        let [row] = &rows(chain)[..] else {
            panic!("one row");
        };
        (row.at, row.count)
    };
    let last_evening = wall() - 40_000;
    let made = |after: i64| u64::try_from(last_evening + after).ok();
    assert_eq!(files(made(0)), (last_evening, 1));
    assert_eq!(files(made(60)), (last_evening + 60, 2), "the newer one's");
    let asked = wall();
    let (came, count) = files(None);
    assert!(came >= asked, "of one nobody dates, when it came");
    assert_eq!(count, 3);
}

#[test]
fn one_the_reader_was_done_with_before_it_came_is_filed_read() {
    let chain = "filing#1a1b2c3d";
    let _bound = bound(chain);
    let mut sidebar = notifier(SIDEBAR, chain);
    let past = about(READER, NoticeNews::Past);
    assert_eq!(sends(&mut sidebar, "notify.filed", past), None);
    assert!(rows(chain)[0].read);
}

#[test]
fn an_older_sidebars_words_stand_under_its_own_name_and_one_taken_back_goes_unsaid() {
    let chain = "filing#2a1b2c3d";
    let _bound = bound(chain);
    let mut sidebar = notifier(SIDEBAR, chain);
    let told = |notice: Notification| {
        methods::NotifyTold::encode_request(&NoticeTold {
            seq: 42,
            news: NoticeNews::New,
            notice,
            item: String::new(),
            title: String::new(),
        })
    };
    let changed = methods::NotifyChange::encode_request(&methods::NoticeOfChange {
        seq: u64::MAX,
        fresh: true,
        notice: words(),
        item: String::new(),
        title: String::new(),
    });
    let mut other = notifier("filing-tests-other", chain);
    for (kind, payload) in [("notify.told", told(words())), ("notify.change", changed)] {
        let refused = sends(&mut other, kind, payload);
        assert_eq!(
            refused.as_deref(),
            Some(refusal::UNKNOWN_REQUEST),
            "{kind}: how far the person has read would go by its number"
        );
    }
    assert!(rows(chain).is_empty());
    assert_eq!(sends(&mut sidebar, "notify.told", told(words())), None);
    let [row] = &rows(chain)[..] else {
        panic!("one row");
    };
    assert_eq!(
        (row.program.as_str(), row.title.as_str()),
        (SIDEBAR, "kevin asked you")
    );
    assert_eq!((row.tag.as_str(), row.link.as_str()), ("", ""));
    let taken_back = wire::Request {
        id: 2,
        kind: "notify.told".into(),
        payload: told(Notification::default()),
    };
    sidebar.answer(taken_back, &None);
    assert_eq!(answered::<Delivery>(&mut sidebar), Delivery::Logged);
    assert_eq!(rows(chain).len(), 1);
}
