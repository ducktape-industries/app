use super::*;

#[test]
fn https_preserves_the_canonical_network_program_and_target() {
    for path in [
        "duckpond-725bcad1/chat/general/42",
        "duckpond-725bcad1/chat/general/43",
        "duckpond-725bcad1/@owner/chat/a%20room/43",
        "other-00112233/files/home/name%23one",
    ] {
        let link = format!("{LINKS}{path}");
        assert_eq!(incoming(link), Some(format!("duck://{path}")));
    }
}

#[test]
fn malformed_https_targets_do_not_reopen_the_browser() {
    for path in [
        "",
        "duckpond/chat/general/42",
        "duckpond-725bcad1",
        "duckpond-725bcad1/chat/../42",
        "duckpond-725bcad1/chat/a%2Fb/42",
        "duckpond-725bcad1/chat/general/42?x=1",
        "duckpond-725bcad1/chat/general/42#x",
        "duckpond-725bcad1/chat/general/%34%32",
    ] {
        assert_eq!(incoming(format!("{LINKS}{path}")), None, "{path}");
    }
}

#[test]
fn existing_links_and_unrelated_web_pages_keep_their_meaning() {
    let site = LINKS.strip_suffix("/link/").unwrap();
    for link in [
        "duck://duckpond-725bcad1/chat/general/42".to_owned(),
        "duck://chat/general/42".to_owned(),
        "https://example.com/link/something".to_owned(),
        format!("{site}/"),
        format!("{site}/about"),
        format!("{site}.evil.test/link/duckpond-725bcad1/chat/general/42"),
    ] {
        assert_eq!(incoming(link.clone()), Some(link));
    }
    assert_eq!(
        incoming("ducktape://duckpond-725bcad1/chat/general/42".into()),
        Some("duck://duckpond-725bcad1/chat/general/42".into())
    );
}
