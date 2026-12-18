use super::*;

fn token(claims: serde_json::Value) -> String {
    let body = URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("e30.{body}.sig")
}

#[test]
fn a_pasted_code_reads_as_the_code_the_state_or_the_whole_address() {
    assert_eq!(
        pasted_parts(" abc#xyz "),
        ("abc".to_owned(), Some("xyz".to_owned()))
    );
    assert_eq!(pasted_parts("abc"), ("abc".to_owned(), None));
    let address = "http://localhost:1455/auth/callback?code=c0de&state=s7";
    assert_eq!(
        pasted_parts(address),
        ("c0de".to_owned(), Some("s7".to_owned()))
    );
}

#[test]
fn a_claim_is_read_from_the_id_tokens_payload_by_its_pointer() {
    let id =
        token(serde_json::json!({"https://api.openai.com/auth": {"chatgpt_account_id": "acct-9"}}));
    let pointer = CHATGPT.claims[0].1;
    assert_eq!(claim(&id, pointer), Some("acct-9".to_owned()));
    assert_eq!(claim(&id, "/missing"), None);
}

#[test]
fn a_begun_sign_in_asks_for_the_challenge_of_the_verifier_it_keeps() {
    let begun = begin(ModelPlan::ChatGpt).unwrap();
    let url = url::Url::parse(&begun.url).unwrap();
    let asked = |name: &str| {
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        pairs
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    let held = waiting();
    let kept = held.iter().find(|kept| kept.login == begun.login).unwrap();
    assert_eq!(
        asked("code_challenge"),
        Some(challenge(&kept.pending.verifier))
    );
    assert_eq!(asked("state"), Some(kept.pending.state.clone()));
    assert_eq!(asked("originator").as_deref(), Some("codex_cli_rs"));
}

#[test]
fn a_claude_sign_in_comes_back_on_the_page_that_shows_its_code() {
    let asked_for = authorize(&CLAUDE, "ch4l", "st8").unwrap();
    let url = url::Url::parse(&asked_for).unwrap();
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let asked = |name: &str| {
        let found = pairs.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    };
    let page = "https://platform.claude.com/oauth/code/callback";
    assert_eq!(asked("redirect_uri"), Some(page));
    assert_eq!(asked("code"), Some("true"));
    assert_eq!(asked("code_challenge"), Some("ch4l"));
    assert_eq!(asked("state"), Some("st8"));
    let shown = format!("{page}?code=c0de&state=st8");
    assert_eq!(
        pasted_parts(&shown),
        ("c0de".to_owned(), Some("st8".to_owned()))
    );
}

#[test]
fn a_started_sign_in_hands_back_the_verifier_its_address_asks_the_challenge_of() {
    let (url, pending) = start(ModelPlan::Claude).unwrap();
    let url = url::Url::parse(&url).unwrap();
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let asked = |name: &str| {
        let found = pairs.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.clone())
    };
    assert_eq!(asked("code_challenge"), Some(challenge(&pending.verifier)));
    assert_eq!(asked("state"), Some(pending.state.clone()));
    let held = waiting();
    assert!(!held.iter().any(|kept| kept.pending == pending));
}

#[test]
fn a_new_sign_in_of_a_plan_replaces_the_one_before() {
    let first = begin(ModelPlan::Claude).unwrap();
    let second = begin(ModelPlan::Claude).unwrap();
    let held = waiting();
    let logins: Vec<&str> = held
        .iter()
        .filter(|kept| kept.pending.plan == ModelPlan::Claude)
        .map(|kept| kept.login.as_str())
        .collect();
    assert_eq!(logins, [second.login.as_str()]);
    assert_ne!(first.login, second.login);
}

#[test]
fn the_account_is_the_json_the_model_guest_reads() {
    let account = Account {
        name: "mine".to_owned(),
        service: "anthropic.21".to_owned(),
        base: "https://api.anthropic.com".to_owned(),
        auth: Wire::Anthropic.auth("sk-1"),
        headers: vec![("anthropic-version".to_owned(), "2023-06-01".to_owned())],
    };
    let json = serde_json::to_value(&account).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "name": "mine",
            "service": "anthropic.21",
            "base": "https://api.anthropic.com",
            "auth": {"key": {"header": "x-api-key", "value": "sk-1"}},
            "headers": [["anthropic-version", "2023-06-01"]],
        })
    );
    let keyless = serde_json::to_value(Wire::OpenAi.auth("")).unwrap();
    assert_eq!(keyless, serde_json::json!("none"));
    let bearer = serde_json::to_value(Wire::OpenAi.auth("sk-2")).unwrap();
    assert_eq!(
        bearer,
        serde_json::json!({"key": {"header": "authorization", "value": "Bearer sk-2"}})
    );
}

const ASKED: &str = "pond/model-of-this-network";

#[test]
fn the_sealed_value_names_the_program_the_asker_named() {
    let account = Account {
        name: "local".to_owned(),
        service: "openai".to_owned(),
        base: "http://127.0.0.1:8080".to_owned(),
        auth: Auth::None,
        headers: Vec::new(),
    };
    let plaintext = plain(ASKED, &account).unwrap();
    let (program, json): (String, Vec<u8>) = abi::decode(&plaintext).unwrap();
    assert_eq!(program, ASKED);
    let read: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(read["auth"], serde_json::json!("none"));
    let short = sealed(vec![1; 31], ASKED, &account, model::Kind::None);
    assert!(matches!(short, Err(Failed::Asked(_))));
}

#[test]
fn a_providers_wire_is_its_name_before_the_member() {
    assert_eq!(Wire::of("anthropic.21"), Some(Wire::Anthropic));
    assert_eq!(Wire::of("openai"), Some(Wire::OpenAi));
    assert_eq!(Wire::of("google"), Some(Wire::Google));
    let gemini = serde_json::to_value(Wire::Google.auth("AIza-1")).unwrap();
    assert_eq!(
        gemini,
        serde_json::json!({"key": {"header": "x-goog-api-key", "value": "AIza-1"}})
    );
    assert_eq!(
        Wire::Google.base(),
        "https://generativelanguage.googleapis.com/v1beta"
    );
    assert_eq!(Wire::of("speech"), None);
}

#[test]
fn a_key_is_sealed_for_the_node_it_names() {
    let keyed = Keyed {
        wire: Wire::Anthropic,
        base: "https://api.anthropic.com".to_owned(),
        key: "sk-ant".to_owned(),
    };
    let seed = [7; delivery::KEY];
    let node = {
        use commonware_codec::DecodeExt as _;
        use commonware_cryptography::{Signer as _, ed25519};
        ed25519::PrivateKey::decode(seed.as_slice())
            .unwrap()
            .public_key()
            .as_ref()
            .to_vec()
    };
    let to = ModelTo {
        provider: "anthropic".to_owned(),
        name: "anthropic-key-15-1".to_owned(),
        node: node.clone(),
        program: ASKED.to_owned(),
    };
    let account = Account {
        name: "anthropic-key-15-1".to_owned(),
        service: "anthropic".to_owned(),
        base: "https://api.anthropic.com".to_owned(),
        auth: Wire::Anthropic.auth("sk-ant"),
        headers: Vec::new(),
    };
    let made = key(keyed, to).unwrap();
    assert_eq!(made.node, node);
    assert_eq!(made.kind, model::Kind::Key);
    let opened = delivery::open_as_node(&seed, &made.sealed).unwrap();
    assert_eq!(opened, plain(ASKED, &account).unwrap());
    let (program, _): (String, Vec<u8>) = abi::decode(&opened).unwrap();
    assert_eq!(
        program, ASKED,
        "sealed for the program the asker named, not model's own id"
    );
    let other = delivery::open_as_node(&[8; delivery::KEY], &made.sealed);
    assert!(other.is_err(), "another node's key opens it");
}
