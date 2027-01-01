//! A notice nobody said has its network's logo, as the app shows it, by whichever way the notice is told.
use super::*;

const FAR: &str = "net#00000002";

fn worn(logos: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
    let owned =
        |(chain, logo): &(&str, Option<&str>)| ((*chain).to_owned(), logo.map(str::to_owned));
    logos.iter().map(owned).collect()
}

fn told_by(by: Option<u64>) -> Drawn {
    Drawn {
        by,
        room: None,
        text: "is this ready?".into(),
        picture: None,
        answer: None,
        sealed: Grown(None),
    }
}

/// This device as the app left it: enrolled at `url`, with the logo of each of two networks.
async fn with_two_logos(url: &str) -> Kept {
    let items = enrolled_at(url).await;
    let logos = worn(&[(CHAIN, Some("a duck")), (FAR, Some("a dog"))]);
    wears(&items, &logos).await.unwrap();
    items
}

#[tokio::test]
async fn a_notice_nobody_said_has_its_networks_logo_whichever_way_it_is_told() {
    let node = Node::started().await;
    let folder = tempfile::tempdir().unwrap();
    node.knows(5, "ada", identity::Control::User { keys: Vec::new() });
    let of_no_account = told_by(None);
    let cases = [
        (None, "a duck"),
        (Some(told_by(Some(5))), ""),
        (Some(of_no_account), ""),
    ];
    for (said, logo) in cases {
        let by = said.as_ref().map(|said| said.by);
        let notice = message(true, Some(words()), said);
        let push = saying(&notice, None);
        node.says(43, notice);
        let items = with_two_logos(&node.url).await;
        let ours = told_here(&items, "net#00000001/43", folder.path()).await;
        assert_eq!(ours.unwrap().logo, logo, "the app's own, by {by:?}");
        arrived(&items, CHAIN, 43).await.unwrap();
        let mut read = read_again(&items, &row(&node.url), Tongue::ENGLISH).await;
        let again = told_again(&items, read.pop().unwrap(), folder.path()).await;
        assert_eq!(again.logo, logo, "read again, by {by:?}");
        for push in [push, carried(43, What::Notice)] {
            let messages = stood(&items, &push, folder.path()).await;
            assert!(!messages.is_empty());
            for stands in messages {
                assert_eq!(stands.logo, logo, "a push, by {by:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_sender_the_letter_alone_names_never_gets_a_network_logo() {
    let items = with_two_logos("http://127.0.0.1:9").await;
    let folder = tempfile::tempdir().unwrap();
    let ada = SaidBy {
        name: "ada".into(),
        face: None,
        agent: false,
    };
    let push = saying(&told(true, Some(words())), Some(ada));
    let drawn = stood(&items, &push, folder.path()).await.pop().unwrap();
    assert_eq!(drawn.who.unwrap().name, "ada");
    assert!(drawn.logo.is_empty());
}

#[tokio::test]
async fn what_this_device_says_for_a_network_has_its_logo_and_a_ring_has_none() {
    let items = with_two_logos("http://127.0.0.1:9").await;
    let folder = tempfile::tempdir().unwrap();
    let ring = What::Ring {
        by: Some("ada".into()),
    };
    let pushes = [
        (carried(43, What::Notice), Kind::Unread, "a duck"),
        (carried(44, What::Over { added: 42 }), Kind::Over, "a duck"),
        (carried(45, ring), Kind::Ring, ""),
        (carried(46, What::Ring { by: None }), Kind::Ring, ""),
        ("not a letter".to_owned(), Kind::Unread, ""),
    ];
    for (push, kind, logo) in pushes {
        let stood = stood(&items, &push, folder.path()).await.pop().unwrap();
        assert_eq!((stood.said.kind, stood.logo.as_str()), (kind, logo));
    }
}

#[tokio::test]
async fn a_logo_stands_until_the_app_shows_another_or_none() {
    let items = Kept::default();
    let logo = async |chain: &str| kept::worn(&items, chain).await;
    assert_eq!(logo(CHAIN).await, None);
    let moves = [
        (
            worn(&[(CHAIN, Some("a duck")), (FAR, Some("a dog"))]),
            Some("a duck"),
            Some("a dog"),
        ),
        (
            worn(&[(CHAIN, None), (FAR, Some("a fox"))]),
            Some("a duck"),
            Some("a fox"),
        ),
        (
            worn(&[(CHAIN, Some("a swan")), (FAR, None)]),
            Some("a swan"),
            Some("a fox"),
        ),
        (worn(&[(CHAIN, Some("a swan"))]), Some("a swan"), None),
        (
            worn(&[(CHAIN, Some("a swan")), (FAR, None)]),
            Some("a swan"),
            None,
        ),
    ];
    for (logos, ours, far) in moves {
        wears(&items, &logos).await.unwrap();
        assert_eq!(logo(CHAIN).await.as_deref(), ours, "{logos:?}");
        assert_eq!(logo(FAR).await.as_deref(), far, "{logos:?}");
    }
}
