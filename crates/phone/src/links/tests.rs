use super::*;

#[test]
fn https_preserves_the_canonical_network_program_and_target() {
    for path in [
        "duckpond-725bcad1/chat/general/42",
        "duckpond-725bcad1/chat/general/43",
        "duckpond-725bcad1/@owner/chat/a%20room/43",
        "other-00112233/files/home/name%23one",
    ] {
        let link = format!("{HTTPS_LINK}{path}");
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
        assert_eq!(incoming(format!("{HTTPS_LINK}{path}")), None, "{path}");
    }
}

#[test]
fn existing_links_and_unrelated_web_pages_keep_their_meaning() {
    for link in [
        "duck://duckpond-725bcad1/chat/general/42",
        "duck://chat/general/42",
        "https://example.com/link/something",
        "https://ducktape.industries/",
        "https://ducktape.industries/about",
        "https://ducktape.industries.evil.test/link/duckpond-725bcad1/chat/general/42",
    ] {
        assert_eq!(incoming(link.into()), Some(link.into()));
    }
    assert_eq!(
        incoming("ducktape://duckpond-725bcad1/chat/general/42".into()),
        Some("duck://duckpond-725bcad1/chat/general/42".into())
    );
}
