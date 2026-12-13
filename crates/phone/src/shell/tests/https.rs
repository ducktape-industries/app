use super::*;

#[gpui_kit::test]
fn https_targets_use_the_existing_phone_route_after_roster_arrival(cx: &mut TestAppContext) {
    const PROGRAM: &str = "https-link-target";
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let chain = ducklink::ChainId::of("testkit", &[0; 32])
        .unwrap()
        .to_string();
    shared.session.update(cx, |session, cx| {
        session.seed(
            ducktape_host::session::SessionState {
                chain: chain.clone(),
                ..Default::default()
            },
            cx,
        );
    });
    run_out(cx);
    let canonical = ducklink::mint(&chain, PROGRAM, &["room", "42"]).unwrap();
    let https = canonical.replacen("duck://", "https://ducktape.industries/link/", 1);
    root.update(cx, |root, cx| root.take_link(https, cx));
    let waits = root.read_with(cx, |root, _| {
        root.links_waiting_for_the_views
            .iter()
            .any(|(link, _)| *link == canonical)
    });
    assert!(waits);
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&[PROGRAM]), cx)
    });
    run_out(cx);
    assert_eq!(top(&stack, cx), Some(PROGRAM));
    let instance = stack
        .read_with(cx, |stack, _| stack.instance(PROGRAM))
        .unwrap();
    assert_eq!(
        ducktape_host::runtime::take_route(&shared.net.network, PROGRAM, instance).as_deref(),
        Some("room/42")
    );
    let next = format!(
        "https://ducktape.industries/link/{}/chat/room/43",
        chain.replace('#', "-")
    );
    let malformed = next.replace("/chat/", "/../");
    root.update(cx, |root, cx| root.take_link(malformed, cx));
    assert_eq!(top(&stack, cx), Some(PROGRAM));
    assert!(root.read_with(cx, |root, _| root.links_waiting_for_the_views.is_empty()));
}
