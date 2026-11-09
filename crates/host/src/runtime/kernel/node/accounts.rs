//! The connected node's model accounts as the seated person asks them (`op.model_accounts`): each
//! ask signed by their key, a secret sealed to the one-time recipient the node hands them, and a
//! browser login's facts made from the plan picked for the service named. Every change waits for
//! the person's yes in the host's own card (`consent::model_accounts`), and the same yes keeps the
//! service on the network: `<provider>.<owner>` registered, kept for the owner's agents, served by
//! this node and preferred by them; an operator's `<provider>` registered and routed if it is not.
use super::*;
use crate::backend::founding::{Plan, login_facts, sealed};
use noded::{AccountsAnswer, AccountsAsk, Asker, MODEL_ACCOUNTS};

async fn asked(node: &Node, ask: AccountsAsk) -> Result<AccountsAnswer, wire::Error> {
    let frame = backend::seated_frame(
        &node.client,
        &node.network,
        MODEL_ACCOUNTS,
        abi::encode(&ask),
    )
    .await?;
    node.client
        .model_accounts(frame.encode())
        .await
        .map_err(refused)
}

async fn sealed_for(node: &Node, secret: &str) -> Result<noded::Sealed, wire::Error> {
    let AccountsAnswer::Recipient { recipient } = asked(node, AccountsAsk::Recipient).await? else {
        return Err(unexpected("a recipient"));
    };
    sealed(recipient, secret).map_err(|sentence| wire::Error::new(refusal::HOST_FAULT, sentence))
}

fn unexpected(what: &str) -> wire::Error {
    wire::Error::new(
        wire::code::UNEXPECTED_REPLY,
        format!("the node answered {what} with something else"),
    )
}

fn keyed(service: &str) -> (&'static str, &'static str, &'static str) {
    match service.split('.').next() {
        Some("openai") => ("https://api.openai.com/v1", "authorization", "Bearer "),
        _ => ("https://api.anthropic.com", "x-api-key", ""),
    }
}

fn facts(plan: methods::ModelPlan, name: &str, service: &str) -> Result<String, wire::Error> {
    let plan = match plan {
        methods::ModelPlan::Claude => Plan::Claude,
        methods::ModelPlan::ChatGpt => Plan::ChatGpt,
    };
    let mut facts: serde_json::Value = serde_json::from_str(&login_facts(plan, name))
        .map_err(|error| wire::Error::new(refusal::HOST_FAULT, error.to_string()))?;
    facts["service"] = serde_json::Value::from(service);
    Ok(facts.to_string())
}

fn account(held: noded::HeldAccount) -> methods::ModelAccount {
    methods::ModelAccount {
        name: held.name,
        service: held.service,
        kind: held.kind,
        owner: held.owner,
        needs_login: held.needs_login,
    }
}

async fn answered(
    node: &Node,
    ask: methods::ModelAccountsAsk,
) -> Result<methods::ModelAccountsAnswer, wire::Error> {
    use methods::{ModelAccountsAnswer as Answer, ModelAccountsAsk as Ask};
    let ask = match ask {
        Ask::Held { after, limit } => AccountsAsk::Held { after, limit },
        Ask::BeginLogin {
            plan,
            name,
            service,
        } => AccountsAsk::BeginLogin {
            facts: facts(plan, &name, &service)?,
        },
        Ask::FinishLogin { login, pasted } => AccountsAsk::FinishLogin {
            login,
            pasted: sealed_for(node, &pasted).await?,
        },
        Ask::AddKey { name, service, key } => {
            let (base, header, prefix) = keyed(&service);
            AccountsAsk::AddKey {
                name,
                base: base.to_owned(),
                header: header.to_owned(),
                key: sealed_for(node, &format!("{prefix}{key}")).await?,
                service,
                headers: Vec::new(),
            }
        }
        Ask::Remove { name } => AccountsAsk::Remove { name },
        Ask::MembersAdd { add } => AccountsAsk::MembersAdd { add },
    };
    Ok(match asked(node, ask).await? {
        AccountsAnswer::Held {
            accounts,
            next,
            asker,
            members_add,
        } => Answer::Held {
            accounts: accounts.into_iter().map(account).collect(),
            next,
            member: match asker {
                Asker::Operator => None,
                Asker::Member(account) => Some(account),
            },
            members_add,
        },
        AccountsAnswer::Begun { login, url } => Answer::Begun { login, url },
        AccountsAnswer::Added { name } => Answer::Added { name },
        AccountsAnswer::Removed { name } => Answer::Removed { name },
        AccountsAnswer::MembersAdd { add } => Answer::MembersAdd { add },
        AccountsAnswer::Accounts { .. }
        | AccountsAnswer::LocalTools { .. }
        | AccountsAnswer::Recipient { .. } => return Err(unexpected("a model accounts ask")),
    })
}

async fn applied(node: &Node, target: &str, op: Vec<u8>) -> Result<(), wire::Error> {
    let frame = backend::seated_frame(&node.client, &node.network, target, op).await?;
    let receipt = node
        .client
        .preconfirm(frame.encode())
        .await
        .map_err(refused)?;
    match receipt.outcome {
        abi::Outcome::Applied { .. } => Ok(()),
        abi::Outcome::Rejected(refusal) => Err(wire::Error::new(refusal.reason, refusal.sentence)),
    }
}

async fn registered(node: &Node, role: &str, service: &str) -> Result<(), wire::Error> {
    let register = abi::role::egress::Op::Register {
        service: service.to_owned(),
    };
    match applied(node, role, abi::encode(&register)).await {
        Err(refusal) if refusal.code != abi::reason::WRONG_STATE => Err(refusal),
        _ => Ok(()),
    }
}

async fn read_egress(
    node: &Node,
    role: &str,
    query: &::egress::Query,
) -> Result<::egress::Reply, wire::Error> {
    let answer = backend::signed_query(
        &node.client,
        backend::Layer::Preconfirmed,
        &*node.signer(),
        &node.network,
        role,
        abi::encode(query),
    )
    .await?;
    abi::decode(&answer).map_err(|_| unexpected("its egress service"))
}

fn widened(
    servers: Option<::egress::Servers>,
    mut nodes: Vec<Vec<u8>>,
    identity: Vec<u8>,
) -> Option<Vec<Vec<u8>>> {
    let chosen = matches!(
        servers,
        Some(::egress::Servers::Anyone | ::egress::Servers::Policy(_))
    );
    if chosen || nodes.contains(&identity) {
        return None;
    }
    nodes.push(identity);
    Some(nodes)
}

async fn admitted(node: &Node, role: &str, service: &str) -> Result<(), wire::Error> {
    let servers = ::egress::Query::Servers {
        service: service.to_owned(),
    };
    let ::egress::Reply::Servers(servers) = read_egress(node, role, &servers).await? else {
        return Err(unexpected("its servers"));
    };
    let row = ::egress::Query::Service {
        name: service.to_owned(),
    };
    let ::egress::Reply::Service(row) = read_egress(node, role, &row).await? else {
        return Err(unexpected("its service"));
    };
    let nodes = row.map(|row| row.nodes).unwrap_or_default();
    let identity = node.client.status().await.map_err(refused)?.identity;
    let Some(nodes) = widened(servers, nodes, identity) else {
        return Ok(());
    };
    let assign = abi::role::egress::Op::Assign {
        service: service.to_owned(),
        nodes,
    };
    applied(node, role, abi::encode(&assign)).await
}

async fn routed(node: &Node, provider: &str) -> Result<bool, wire::Error> {
    let ask = harness::Query::ProviderRoute {
        provider: provider.to_owned(),
    };
    let answer = backend::signed_query(
        &node.client,
        backend::Layer::Preconfirmed,
        &*node.signer(),
        &node.network,
        harness::PROGRAM,
        abi::encode(&ask),
    )
    .await?;
    match abi::decode::<harness::Reply>(&answer) {
        Ok(harness::Reply::ProviderRoute(route)) => Ok(route.is_some()),
        _ => Err(unexpected("its route")),
    }
}

async fn served(node: &Node, service: &str, member: bool) -> Result<(), wire::Error> {
    let (provider, owned) = match service.split_once('.') {
        Some((provider, _)) => (provider, true),
        None => (service, false),
    };
    if member && !owned {
        return Ok(());
    }
    let role = node
        .client
        .bound(abi::role::EGRESS)
        .await
        .map_err(refused)?;
    registered(node, &role, service).await?;
    if owned {
        let managed = harness::Op::ServeManaged {
            service: service.to_owned(),
            managed_only: true,
        };
        applied(node, harness::PROGRAM, abi::encode(&managed)).await?;
    }
    admitted(node, &role, service).await?;
    let reached = vec![harness::RouteService {
        service: service.to_owned(),
        wire: harness::Wire::Harness,
    }];
    let provider = provider.to_owned();
    let op = match owned {
        true => harness::Op::PreferServices {
            provider,
            services: reached,
        },
        false if routed(node, &provider).await? => return Ok(()),
        false => harness::Op::SetRoute {
            provider,
            services: reached,
        },
    };
    applied(node, harness::PROGRAM, abi::encode(&op)).await
}

async fn member(node: &Node) -> Result<bool, wire::Error> {
    let held = AccountsAsk::Held {
        after: None,
        limit: Some(0),
    };
    let AccountsAnswer::Held { asker, .. } = asked(node, held).await? else {
        return Err(unexpected("its accounts"));
    };
    Ok(matches!(asker, Asker::Member(_)))
}

struct AskedBy {
    waiting: &'static consent::Queue,
    program: &'static str,
    instance: u64,
    own: Option<u64>,
}

fn consented(node: Node, ask: Vec<u8>, by: AskedBy) -> Answered {
    Box::pin(async move {
        let ask = methods::OpModelAccounts::decode_request(&ask).map_err(malformed)?;
        let member = member(&node).await?;
        if let Some(words) = consent::model_accounts(by.program, &ask, member, by.own) {
            let asking = Asking {
                waiting: by.waiting,
                program: by.program,
                instance: by.instance,
                words,
                call: None,
            };
            asking.yes(&node).await?;
        }
        let added = match &ask {
            methods::ModelAccountsAsk::AddKey { service, .. }
            | methods::ModelAccountsAsk::BeginLogin { service, .. } => Some(service.clone()),
            _ => None,
        };
        if let Some(service) = added {
            served(&node, &service, member).await?;
        }
        let answer = answered(&node, ask).await?;
        Ok(methods::OpModelAccounts::encode_reply(&answer))
    })
}

pub(in crate::runtime::kernel) fn spawn_model_accounts(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    const STAGE: &str = "host_call.op.model_accounts";
    let changes = methods::OpModelAccounts::decode_request(payload)
        .is_ok_and(|ask| consent::model_accounts(view.program, &ask, false, own).is_some());
    if !changes {
        spawn_asked(view, id, payload, model_accounts, STAGE);
        return;
    }
    if !may_ask(view, id) {
        return;
    }
    let by = AskedBy {
        waiting: consent::waiting(),
        program: view.program,
        instance: view.instance,
        own,
    };
    spawn_method(
        view,
        id,
        payload,
        move |node, ask, _| consented(node, ask, by),
        STAGE,
        None,
    );
}

fn model_accounts(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::OpModelAccounts::decode_request(&ask).map_err(malformed)?;
        let answer = answered(&node, ask).await?;
        Ok(methods::OpModelAccounts::encode_reply(&answer))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_login_for_a_members_own_service_names_that_service() {
        let facts = super::facts(
            view_wire::methods::ModelPlan::Claude,
            "claude-31-1",
            "anthropic.31",
        );
        let facts: serde_json::Value = serde_json::from_str(&facts.unwrap()).unwrap();
        assert_eq!(facts["service"], "anthropic.31");
        assert_eq!(facts["name"], "claude-31-1");
    }

    #[test]
    fn a_change_waits_for_the_hosts_card_which_tells_a_member_the_operator_reads_it() {
        use view_wire::methods::ModelAccountsAsk as Ask;
        let add = Ask::AddKey {
            name: "key-31-1".into(),
            service: "anthropic.31".into(),
            key: "sk".into(),
        };
        let member = super::consent::model_accounts("harness", &add, true, Some(31)).unwrap();
        let said = member.said;
        assert!(said.contains("operator can read"), "{said}");
        assert!(said.contains("your agents"), "{said}");
        assert!(member.card.warning.contains("operator can read"));
        assert_eq!(member.shown.as_deref(), Some("key-31-1 · anthropic.31"));
        let operator = super::consent::model_accounts("harness", &add, false, Some(31)).unwrap();
        assert!(!operator.said.contains("operator can read"));
        let held = Ask::Held {
            after: None,
            limit: None,
        };
        assert!(super::consent::model_accounts("harness", &held, true, Some(31)).is_none());
        let remove = Ask::Remove {
            name: "key-31-1".into(),
        };
        let removing = super::consent::model_accounts("harness", &remove, false, None).unwrap();
        assert!(removing.card.danger);
    }

    #[test]
    fn this_node_joins_the_assigned_nodes_once_and_never_overrides_a_chosen_servers() {
        let (me, other) = (vec![1u8], vec![2u8]);
        let fresh = Some(::egress::Servers::Nobody);
        assert_eq!(
            super::widened(fresh.clone(), vec![], me.clone()),
            Some(vec![me.clone()])
        );
        assert_eq!(
            super::widened(None, vec![other.clone()], me.clone()),
            Some(vec![other.clone(), me.clone()])
        );
        assert_eq!(super::widened(None, vec![me.clone()], me.clone()), None);
        let anyone = Some(::egress::Servers::Anyone);
        assert_eq!(super::widened(anyone, vec![], me), None);
    }

    #[test]
    fn a_key_goes_to_its_providers_api_in_its_header() {
        assert_eq!(super::keyed("openai.31").0, "https://api.openai.com/v1");
        assert_eq!(super::keyed("anthropic").1, "x-api-key");
    }
}
