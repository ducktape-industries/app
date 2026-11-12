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
    assert_eq!(asked("code_challenge"), Some(challenge(&kept.verifier)));
    assert_eq!(asked("state"), Some(kept.state.clone()));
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
fn a_new_sign_in_of_a_plan_replaces_the_one_before() {
    let first = begin(ModelPlan::Claude).unwrap();
    let second = begin(ModelPlan::Claude).unwrap();
    let held = waiting();
    let logins: Vec<&str> = held
        .iter()
        .filter(|kept| kept.plan == ModelPlan::Claude)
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

#[test]
fn the_sealed_value_names_the_model_program() {
    let account = Account {
        name: "local".to_owned(),
        service: "openai".to_owned(),
        base: "http://127.0.0.1:8080".to_owned(),
        auth: Auth::None,
        headers: Vec::new(),
    };
    let (program, json): (String, Vec<u8>) = abi::decode(&plain(&account).unwrap()).unwrap();
    assert_eq!(program, "model");
    let read: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(read["auth"], serde_json::json!("none"));
    let short = sealed(vec![1; 31], account, model::Kind::None);
    assert!(matches!(short, Err(Failed::Asked(_))));
}

#[test]
fn a_providers_wire_is_its_name_before_the_member() {
    assert_eq!(Wire::of("anthropic.21"), Some(Wire::Anthropic));
    assert_eq!(Wire::of("openai"), Some(Wire::OpenAi));
    assert_eq!(Wire::of("speech"), None);
}

#[test]
fn an_account_goes_to_a_node_of_its_own_before_one_whose_owner_lets_members_add() {
    let holder = |node: u8, owner: u64, members: bool| Holder {
        node: vec![node; 32],
        owner,
        members,
    };
    let holders = [
        holder(1, 148, true),
        holder(2, 39, false),
        holder(3, 15, false),
    ];
    assert_eq!(receiving(&holders, 15), Some(vec![3; 32]));
    assert_eq!(receiving(&holders, 18), Some(vec![1; 32]));
    assert_eq!(receiving(&holders[1..], 18), None);
}

#[test]
fn a_node_halo_no_longer_lists_is_left_out_and_any_other_refusal_stops_the_add() {
    let node = vec![7; 32];
    let members = json!({"members": {"owner": 148, "members": true}});
    let refused = |reason: &str| Err(abi::Refusal::new(reason, "refused"));
    assert_eq!(
        holder(node.clone(), Ok(members)),
        Ok(Some(Holder {
            node: node.clone(),
            owner: 148,
            members: true,
        }))
    );
    assert_eq!(
        holder(node.clone(), refused(abi::reason::WRONG_STATE)),
        Ok(None)
    );
    assert_eq!(
        holder(node.clone(), refused(abi::reason::INVALID_INPUT)),
        Err(Failed::Unreached("refused".to_owned()))
    );
    assert!(holder(node, Ok(json!({"members": {}}))).is_err());
}
