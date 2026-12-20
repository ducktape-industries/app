use super::*;
use ducktape_host::session::LoginId;
use gpui_kit::component::select::SelectDelegate;
use serde_json::json;

fn offered(provider: &str, id: &str, name: &str) -> Offered {
    Offered {
        provider: provider.into(),
        id: id.into(),
        name: name.into(),
    }
}

#[test]
fn both_catalogues_put_only_the_newest_requested_families_first() {
    let models = [
        offered("anthropic", "claude-opus-5-9", "Opus"),
        offered("anthropic", "claude-haiku-4-5-20251001", "Haiku"),
        offered("anthropic", "claude-opus-5-10", "Opus"),
        offered("anthropic", "claude-opus-5", "Opus"),
        offered("anthropic", "opaque", "Claude Fable 5.2"),
        offered("anthropic", "claude-sonnet-5", "Claude Sonnet 5"),
        offered("openai", "gpt-6.3-astra", "GPT-6.3-Astra"),
        offered("openai", "gpt-6.2-astra", "GPT-6.2-Astra"),
        offered("openai", "gpt-6-sol", "GPT-6-Sol"),
        offered("openai", "gpt-6.10-sol", "Sol"),
        offered("openai", "gpt-6.9-sol", "GPT-6.9-Sol"),
        offered("openai", "other", "GPT-6.1 Terra"),
        offered("openai", "gpt-6-luna", "GPT-6-Luna"),
        offered("openai", "gpt-6-luna-mini", "Luna Mini"),
        offered("openai", "unversioned", "Sol"),
    ];
    for (provider, expected) in [
        ("anthropic", vec!["Opus 5.10", "Fable 5.2", "Haiku 4.5"]),
        (
            "openai",
            vec!["Astra 6.3", "Sol 6.10", "Terra 6.1", "Luna 6"],
        ),
    ] {
        let (latest, others) = on_node(&models, provider);
        assert_eq!(
            latest.iter().map(|m| m.label.as_str()).collect::<Vec<_>>(),
            expected
        );
        let mut ids: Vec<_> = latest.iter().chain(&others).map(|m| m.id).collect();
        let mut all: Vec<_> = models
            .iter()
            .filter(|m| m.provider == provider)
            .map(|m| m.id.as_str())
            .collect();
        ids.sort();
        all.sort();
        assert_eq!(ids, all);
        let row = login(provider, "home", &models);
        let (menu, toggle) = choices(&[row], false, None, ducktape_host::locale::Tongue::English);
        assert_eq!(toggle, Some(false));
        assert_eq!(menu.items_count(0), expected.len());
        for model in latest.iter().chain(&others) {
            let key = team(provider, "home", model.id);
            assert_eq!(
                menu.position(&key).is_some(),
                expected.contains(&model.label.as_str())
            );
        }
    }
}

fn team(provider: &str, name: &str, id: &str) -> TeamModel {
    TeamModel {
        login: LoginId {
            provider: provider.into(),
            name: name.into(),
        },
        id: id.into(),
    }
}

fn login(provider: &str, name: &str, models: &[Offered]) -> LoginRow {
    let offered: Vec<_> = models
        .iter()
        .filter(|m| m.provider == provider)
        .map(|m| json!({"id":m.id,"name":m.name}))
        .collect();
    LoginRow {
        login: LoginId {
            provider: provider.into(),
            name: name.into(),
        },
        status: String::new(),
        models: serde_json::from_value(json!(offered)).unwrap(),
    }
}

#[test]
fn a_pick_from_others_keeps_the_exact_login_and_id_until_removed() {
    let provider = "anthropic";
    let old = offered(provider, "claude-opus-5", "Opus");
    let new = offered(provider, "claude-opus-5-5", "Opus");
    let rows = [
        login(provider, "home", std::slice::from_ref(&old)),
        login(provider, "work", &[old, new]),
    ];
    let key = team(provider, "home", "claude-opus-5");
    let duplicate = team(provider, "work", "claude-opus-5");
    let (menu, toggle) = choices(&rows, true, None, ducktape_host::locale::Tongue::English);
    assert_eq!(toggle, Some(true));
    let choice = menu.item(menu.position(&key).unwrap()).unwrap();
    assert_eq!(choice.title().as_ref(), "Opus 5 · via home (anthropic)");
    assert_eq!(choice.value(), &key);
    assert!(rows[0].offers(choice.value()));
    assert!(menu.position(&duplicate).is_some());
    let (collapsed, _) = choices(
        &rows,
        false,
        Some(&key),
        ducktape_host::locale::Tongue::English,
    );
    assert!(collapsed.position(&key).is_some());
    assert!(collapsed.position(&duplicate).is_none());
    let (removed, _) = choices(
        &rows[1..],
        true,
        Some(&key),
        ducktape_host::locale::Tongue::English,
    );
    assert!(removed.position(&key).is_none());
    assert!(removed.position(&duplicate).is_some());
}

#[test]
fn accounts_without_a_featured_family_can_still_supply_the_team_model() {
    let row = login("openai", "work", &[offered("openai", "unfamiliar", "")]);
    let (menu, toggle) = choices(&[row], false, None, ducktape_host::locale::Tongue::English);
    assert_eq!(toggle, None);
    assert!(
        menu.position(&team("openai", "work", "unfamiliar"))
            .is_some()
    );
    let (empty, toggle) = choices(&[], true, None, ducktape_host::locale::Tongue::English);
    assert_eq!(toggle, None);
    assert_eq!(empty.items_count(0), 0);
}
