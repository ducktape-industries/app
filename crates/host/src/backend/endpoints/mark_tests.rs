use super::*;

#[test]
fn the_last_mark_is_per_genesis_until_cleared_or_the_last_node_is_forgotten() {
    let node = |url: &str, genesis| RecentEndpoint {
        url: url.to_owned(),
        network: "shared".into(),
        genesis: Some(genesis),
        ..Default::default()
    };
    let a = [1; 32];
    let mut b = a;
    b[31] = 2;
    let mut prefs = serde_json::json!({});
    edit_known(&mut prefs, |recent| {
        recent.extend([node("one", a), node("two", a), node("three", b)]);
    });
    put_mark(&mut prefs, &a, Some([3; 32]));
    put_mark(&mut prefs, &b, Some([4; 32]));
    edit_known(&mut prefs, |recent| note(recent, node("one", b)));
    assert_eq!(marks_in(&prefs)[&a], [3; 32]);
    assert_eq!(marks_in(&prefs)[&b], [4; 32]);
    edit_known(&mut prefs, |recent| recent.retain(|node| node.url != "two"));
    assert!(!marks_in(&prefs).contains_key(&a));
    assert_eq!(marks_in(&prefs)[&b], [4; 32]);
    put_mark(&mut prefs, &b, None);
    assert!(marks_in(&prefs).is_empty());
}
