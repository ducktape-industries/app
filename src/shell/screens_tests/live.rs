//! Live regions (docs/ax.md §4 gap 3): every shell Status is announced
//! politely and every Alert at once, each carrying its words as its name
//! and its value: every platform speaks the name, and a `Label`-role node
//! takes its name from its value (accesskit_macos 0.27). These
//! read the AccessKit nodes the window built, as the platform adapters do;
//! the gate reads the same through the door (AX-102).
use super::*;
use gpui_kit::Role;
use gpui_kit::accesskit::Live;

pub(super) fn announced(window: &Window) -> Vec<(Role, String, Option<String>, Option<Live>)> {
    window
        .a11y_tree()
        .map(|update| {
            update
                .nodes
                .iter()
                .map(|(_, node)| node)
                .filter(|node| {
                    matches!(node.role(), Role::Status | Role::Alert) || node.live().is_some()
                })
                .map(|node| {
                    (
                        node.role(),
                        node.label().unwrap_or_default().to_owned(),
                        node.value().map(str::to_owned),
                        node.live(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[gpui_kit::test]
fn every_shell_status_and_alert_is_live_with_its_words_as_name_and_value(cx: &mut TestAppContext) {
    let expected = [
        (
            "connect-connecting",
            Role::Status,
            "Reaching 127.0.0.1:9000…",
        ),
        ("connect-error-and-recent", Role::Alert, "no route to host"),
        ("sign-in-old-password-error", Role::Alert, "wrong password"),
        (
            "link-waiting",
            Role::Status,
            "On a device already signed in",
        ),
        ("desk-toast", Role::Status, "Copied"),
        ("desk-disconnected", Role::Status, "testkit is disconnected"),
        ("desk-asking", Role::Group, "gate-asking wants to show"),
    ];
    let mut failures = Vec::new();
    let mut found = vec![false; expected.len()];
    for (screen, _, build) in gate::matrix() {
        let (_view, mut native) = open(build(), cx);
        let nodes = native.update(|window, cx| {
            draw(window, cx);
            announced(window)
        });
        for (role, name, value, live) in nodes {
            let polite = match role {
                Role::Alert => Some(Live::Assertive),
                _ => Some(Live::Polite),
            };
            if name.trim().is_empty() || value.as_deref() != Some(name.as_str()) || live != polite {
                failures.push(format!(
                    "{screen}: {role:?} {name:?} value {value:?} live {live:?}, want {polite:?}"
                ));
            }
            for (at, (want_screen, want_role, words)) in expected.iter().enumerate() {
                if *want_screen == screen && *want_role == role && name.starts_with(words) {
                    found[at] = true;
                }
            }
        }
    }
    for (at, (screen, role, words)) in expected.iter().enumerate() {
        if !found[at] {
            failures.push(format!("{screen}: no live {role:?} {words:?}"));
        }
    }
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

#[gpui_kit::test]
fn a_reconnecting_node_says_so_on_its_button_and_announces_nothing(cx: &mut TestAppContext) {
    let (_, _, build) = gate::matrix()
        .into_iter()
        .find(|(screen, _, _)| *screen == "desk-reconnecting")
        .expect("the gate draws a reconnecting desk");
    let (_view, mut native) = open(build(), cx);
    let (nodes, said) = native.update(|window, cx| (draw(window, cx), announced(window)));
    assert!(said.is_empty(), "a reconnecting node announced {said:?}");
    let breath = nodes
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "shell:rail-connection")
        .map(|node| node["name"].clone());
    assert_eq!(breath, Some("Node: reconnecting".into()));
}
