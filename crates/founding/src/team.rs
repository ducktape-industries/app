//! The team a new network starts with: its agents, each one's configuration and tools, the policy
//! its chief writes them under, and the room the chief greets the founder in.

use harness::config::{Config, Pin};
use serde_json::{Value, json};

use crate::onboarding::{Onboarding, Seeded};
use crate::{Node, ask, bound, hex, sent, unhex};

const OWNERSHIP: &str = "ownership";
const TEAM_POLICY: &str = "Team";
const PAGE: u64 = 100;
const CHUNK: usize = 1 << 20;

/// One agent of the team: its name, its account and the account that manages it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub account: u64,
    pub manager: u64,
}

pub async fn team_accounts(
    node: &Node<'_>,
    founder: u64,
    onboarding: &Onboarding,
) -> Result<Vec<Member>, String> {
    let identity = bound(node, abi::role::IDENTITY).await?;
    let names = onboarding.names();
    let Some((root, rest)) = names.split_first() else {
        return Ok(Vec::new());
    };
    let held = managed(node, &identity, founder).await?;
    let (root_account, root_manager) = match named(&held, root) {
        Some(account) => (account, founder),
        None => match self_rooted(node, &identity, founder, root).await? {
            Some(account) => (account, account),
            None => (created(node, &identity, root).await?, founder),
        },
    };
    let rooted = managed(node, &identity, root_account).await?;
    let mut team = vec![Member {
        name: (*root).to_owned(),
        account: root_account,
        manager: root_manager,
    }];
    for name in rest {
        let (account, manager) = match (named(&held, name), named(&rooted, name)) {
            (Some(account), _) => (account, founder),
            (None, Some(account)) => (account, root_account),
            (None, None) => (created(node, &identity, name).await?, founder),
        };
        let name = (*name).to_owned();
        team.push(Member {
            name,
            account,
            manager,
        });
    }
    Ok(team)
}

pub(crate) async fn agent(
    node: &Node<'_>,
    identity: &str,
    founder: u64,
    name: &str,
) -> Result<u64, String> {
    let held = managed(node, identity, founder).await?;
    match named(&held, name) {
        Some(account) => Ok(account),
        None => created(node, identity, name).await,
    }
}

async fn managed(node: &Node<'_>, identity: &str, by: u64) -> Result<Vec<(String, u64)>, String> {
    let mut held = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"after": after, "limit": PAGE});
        let query = json!({"managed": {"by": by, "page": page}});
        let reply = ask(node, identity, query).await?;
        held.extend(live_agents(&reply));
        match reply.pointer("/accounts/next") {
            Some(next) if !next.is_null() => after = next.clone(),
            _ => return Ok(held),
        }
    }
}

async fn self_rooted(
    node: &Node<'_>,
    identity: &str,
    founder: u64,
    root: &str,
) -> Result<Option<u64>, String> {
    let policies = policies_of(node, founder).await?;
    for account in listed_roots(&policies) {
        let rooted = managed(node, identity, account).await?;
        if named(&rooted, root) == Some(account) {
            return Ok(Some(account));
        }
    }
    Ok(None)
}

fn named(agents: &[(String, u64)], name: &str) -> Option<u64> {
    (agents.iter())
        .find(|(held, _)| held == name)
        .map(|(_, account)| *account)
}

async fn created(node: &Node<'_>, identity: &str, name: &str) -> Result<u64, String> {
    let op = json!({"create_agent": {"name": name}});
    let output = node
        .host
        .send(identity, op)
        .await
        .map_err(|refusal| refusal.sentence)?;
    abi::decode::<u64>(&output).map_err(|refusal| refusal.sentence)
}

fn live_agents(managed: &Value) -> Vec<(String, u64)> {
    let items = managed.pointer("/accounts/items").and_then(Value::as_array);
    let live = |account: &Value| {
        let life = account.pointer("/control/program/life")?;
        if *life == "revoked" {
            return None;
        }
        let name = account.pointer("/card/name")?.as_str()?.to_owned();
        Some((name, account.get("number")?.as_u64()?))
    };
    items.into_iter().flatten().filter_map(live).collect()
}

pub struct Where<'a> {
    pub network: &'a str,
    pub node: &'a [u8],
    pub reached: &'a str,
    pub read: &'a [String],
}

pub fn team_files(
    onboarding: &Onboarding,
    members: &[Member],
    (provider, model): (&str, &str),
    at: &Where<'_>,
) -> Vec<(String, Vec<u8>)> {
    let mut wanted = Vec::new();
    for Member { name, .. } in members {
        let seeded = onboarding
            .members
            .iter()
            .find(|seeded| seeded.name == *name);
        let Some(seeded) = seeded else {
            continue;
        };
        let configuration = configuration(onboarding, seeded, provider, model);
        wanted.push((configuration_path(name), configuration.into_bytes()));
    }
    for (tool, text) in &onboarding.tools {
        wanted.push((template_path(tool), text.as_bytes().to_vec()));
    }
    wanted.push((WHERE.to_owned(), where_things_run(at).into_bytes()));
    wanted
}

const WHERE: &str = "/shared/network/where.md";

fn where_things_run(at: &Where<'_>) -> String {
    let read = match at.read {
        [] => "none".to_owned(),
        read => read.join(", "),
    };
    format!(
        "# Where things run on {}\n\n- Node {}, reached at {}: the founder halo and model. Folders it reads: {read}.\n\nNo node runs compute or the agents' workspace yet.\n",
        at.network,
        hex(at.node),
        at.reached,
    )
}

fn configuration(onboarding: &Onboarding, seeded: &Seeded, provider: &str, model: &str) -> String {
    let config = Config {
        model: model.to_owned(),
        max_tokens: onboarding.max_tokens,
        wait: None,
        thinking: None,
        server_tools: Vec::new(),
        listen: seeded.listen.clone(),
        compact_at: None,
        system: seeded.prompt.trim().to_owned(),
        single_conversation: false,
    };
    let pin = Pin {
        provider: Some(provider.to_owned()),
        ..Pin::default()
    };
    config.write(&pin)
}

fn configuration_path(name: &str) -> String {
    format!("/shared/agents/{name}/agent.md")
}

fn template_path(tool: &str) -> String {
    format!("/shared/agents/workspace-tools/{tool}.toml")
}

fn put_change(path: &str, size: usize, chunks: &[[u8; 32]]) -> Value {
    let chunks: Vec<Value> = (chunks.iter())
        .map(|id| json!({"sha256": hex(id)}))
        .collect();
    let content = json!({"chunks": {"size": size, "chunks": chunks}});
    json!({"put": {"path": path, "exec": false, "meta": [], "content": content}})
}

fn live(policies: &[Value]) -> impl Iterator<Item = &Value> + '_ {
    policies.iter().filter(|policy| {
        let is_retired = policy.get("retired") != Some(&json!(false));
        let is_switched = policy.get("switched_to").is_some_and(|to| !to.is_null());
        !(is_retired || is_switched)
    })
}

fn listing(policies: &[Value], root: u64) -> Option<u64> {
    let write = json!({"listed": [{"account": root}]});
    let lists_root = |policy: &&Value| policy.get("write") == Some(&write);
    live(policies).find(lists_root)?.get("id")?.as_u64()
}

fn listed_roots(policies: &[Value]) -> Vec<u64> {
    let named_team = |policy: &&Value| policy.get("name") == Some(&json!(TEAM_POLICY));
    let alone = |policy: &Value| match policy.pointer("/write/listed")?.as_array()?.as_slice() {
        [party] => party.get("account")?.as_u64(),
        _ => None,
    };
    live(policies)
        .filter(named_team)
        .filter_map(alone)
        .collect()
}

pub async fn start_team(
    node: &Node<'_>,
    founder: u64,
    onboarding: &Onboarding,
    model: (&str, &str),
    at: &Where<'_>,
) -> Result<String, String> {
    let team = team_accounts(node, founder, onboarding).await?;
    let chief = team.first().ok_or("the team has no members")?;
    let wanted = team_files(onboarding, &team, model, at);
    configure_team(node, founder, &team, &wanted).await?;
    open_rooms(node, &onboarding.rooms).await?;
    greet(node, founder, chief, &onboarding.room).await
}

pub async fn open_rooms(node: &Node<'_>, rooms: &[String]) -> Result<(), String> {
    for room in rooms {
        once(node.host.send(chat::PROGRAM, open_room(room)).await)?;
    }
    Ok(())
}

pub async fn configure_team(
    node: &Node<'_>,
    founder: u64,
    members: &[Member],
    wanted: &[(String, Vec<u8>)],
) -> Result<(), String> {
    let Some(root) = members.first().map(|member| member.account) else {
        return Ok(());
    };
    write_files(node, wanted).await?;
    let identity = bound(node, abi::role::IDENTITY).await?;
    let roles = node
        .client
        .status()
        .await
        .map_err(|error| error.to_string())?
        .roles;
    let access = roles.bound(abi::role::ACCESS).ok().cloned();
    let policy = team_policy(node, founder, root).await?;
    let mut guarded: Vec<String> = (members.iter())
        .map(|member| configuration_path(&member.name))
        .collect();
    for (path, _) in wanted {
        if !guarded.contains(path) {
            guarded.push(path.clone());
        }
    }
    for path in guarded {
        if let Some(access) = &access {
            let list = json!({"listed": [{"account": root}]});
            let list = json!({"set": {"program": files::PROGRAM, "key": path, "list": list}});
            sent(node, access, list).await?;
        }
        let guarded = json!({"guarded": {"path": path}});
        let guarded = ask(node, files::PROGRAM, guarded).await?;
        if guarded.get("guarded").and_then(Value::as_str) != Some(path.as_str()) {
            let guard = json!({"guard": {"path": path}});
            sent(node, files::PROGRAM, guard).await?;
        }
        let key = hex(&files::guard_key(&path));
        let relink = json!({"relink": {"program": files::PROGRAM, "key": key, "policy": policy}});
        sent(node, OWNERSHIP, relink).await?;
    }
    for member in members.iter().filter(|member| member.manager == founder) {
        let config = configuration_path(&member.name);
        let script = json!({"calls": harness::PROGRAM, "config": config});
        let script = json!({"set_script": {"account": member.account, "script": script}});
        sent(node, &identity, script).await?;
    }
    for op in handed_over(members, founder) {
        sent(node, &identity, op).await?;
    }
    Ok(())
}

fn handed_over(members: &[Member], founder: u64) -> Vec<Value> {
    let Some(root) = members.first() else {
        return Vec::new();
    };
    (members.iter().rev())
        .filter(|member| member.manager == founder)
        .map(|member| json!({"set_manager": {"account": member.account, "manager": root.account}}))
        .collect()
}

pub async fn greet(
    node: &Node<'_>,
    founder: u64,
    chief: &Member,
    room: &str,
) -> Result<String, String> {
    once(node.host.send(chat::PROGRAM, open_room(room)).await)?;
    let place = json!({"channel": {"channel": room}});
    let bind = json!({"open_thread": {"agent": chief.account, "place": place}});
    once(node.host.send(harness::PROGRAM, bind).await)?;
    let told = founded(founder, chief.account, room);
    once(node.host.send(conversations::PROGRAM, told).await)?;
    Ok(room.to_owned())
}

fn open_room(room: &str) -> Value {
    json!({"create_channel": {"channel_id": room, "name": room, "post_policy": "open"}})
}

fn once(sent: Result<Vec<u8>, abi::Refusal>) -> Result<(), String> {
    match sent {
        Err(refusal) if refusal.reason != abi::reason::ALREADY_EXISTS => Err(refusal.sentence),
        _ => Ok(()),
    }
}

fn founded(founder: u64, chief: u64, room: &str) -> Value {
    let detail = "Nobody has asked for anything yet.";
    let notice = json!({
        "kind": "network",
        "group": "founded",
        "subject": "This network was just founded",
        "detail": detail,
        "link": null,
        "status": "note",
        "concerns": [chief],
    });
    let id = format!("founded-{founder}");
    let at = json!({"resource": {"program": chat::PROGRAM, "kind": chat::ROOM, "id": room}, "anchor": []});
    json!({"notify": {"at": at, "message_id": id, "notice": notice, "by": null, "text": null}})
}

async fn write_files(node: &Node<'_>, wanted: &[(String, Vec<u8>)]) -> Result<(), String> {
    let (mut first, mut base, mut writes) = (None, None, Vec::new());
    for (path, bytes) in wanted {
        let stat = json!({"stat": {"at": null, "path": path}});
        let stat = ask(node, files::PROGRAM, stat).await?;
        first = first.or_else(|| stat.pointer("/stat/snapshot").cloned());
        if stat.pointer("/stat/entry").is_none_or(Value::is_null) {
            writes.push((path, bytes));
            continue;
        }
        let len = bytes.len() as u64 + 1;
        let read = json!({"read": {"at": null, "path": path, "offset": 0, "len": len}});
        let read = ask(node, files::PROGRAM, read).await?;
        let held = (read.pointer("/contents/bytes"))
            .and_then(Value::as_str)
            .and_then(unhex);
        if held.as_deref() != Some(bytes.as_slice()) {
            base = first.clone();
            writes.push((path, bytes));
        }
    }
    if writes.is_empty() {
        return Ok(());
    }
    let (mut blobs, mut spans) = (Vec::new(), Vec::new());
    for (_, bytes) in &writes {
        let start = blobs.len();
        blobs.extend((bytes.chunks(CHUNK)).map(|chunk| ("chunk".to_owned(), chunk.to_vec())));
        spans.push(start..blobs.len());
    }
    let ids = node.host.put(blobs).await?;
    let mut changes = Vec::new();
    for ((path, bytes), span) in writes.iter().zip(spans) {
        let chunks = (ids.get(span)).ok_or("the upload answered fewer blobs than it was given")?;
        changes.push(put_change(path, bytes.len(), chunks));
    }
    let commit =
        json!({"commit": {"base": base, "message": "Set up the team", "changes": changes}});
    sent(node, files::PROGRAM, commit).await
}

async fn policies_of(node: &Node<'_>, owner: u64) -> Result<Vec<Value>, String> {
    let mut policies = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"after": after, "limit": PAGE});
        let query = json!({"policies": {"owner": {"account": owner}, "page": page}});
        let reply = ask(node, OWNERSHIP, query).await?;
        let items = reply.pointer("/policies/items").and_then(Value::as_array);
        policies.extend(items.into_iter().flatten().cloned());
        match reply.pointer("/policies/next") {
            Some(next) if !next.is_null() => after = next.clone(),
            _ => return Ok(policies),
        }
    }
}

async fn team_policy(node: &Node<'_>, founder: u64, root: u64) -> Result<u64, String> {
    let policies = policies_of(node, founder).await?;
    if let Some(policy) = listing(&policies, root) {
        return Ok(policy);
    }
    let write = json!({"listed": [{"account": root}]});
    let create = json!({"create": {"name": TEAM_POLICY, "write": write}});
    let output = node
        .host
        .send(OWNERSHIP, create)
        .await
        .map_err(|refusal| refusal.sentence)?;
    abi::decode::<u64>(&output).map_err(|refusal| refusal.sentence)
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::fake::{Fake, node, unreached};

    #[test]
    fn the_team_reuses_the_managers_live_agents_by_name() {
        let agent = |number: u64, name: &str, life: Value| {
            let control = json!({"program": {"category": "agent", "life": life, "manager": 20, "script": null}});
            json!({"number": number, "card": {"name": name, "bio": null, "avatar": null, "updated_at": 0}, "control": control})
        };
        let items = [
            agent(21, "chief", json!({"active": {"keys": []}})),
            agent(22, "tech", json!("revoked")),
            agent(23, "reviewer", json!({"suspended": {"keys": []}})),
        ];
        let managed = json!({"accounts": {"height": 9, "next": null, "items": items}});
        assert_eq!(
            live_agents(&managed),
            [("chief".to_owned(), 21), ("reviewer".to_owned(), 23)]
        );
    }

    #[test]
    fn each_member_gets_its_configuration_and_the_network_its_tool_templates_and_where_it_runs() {
        let onboarding = crate::onboarding::seeded();
        let members = vec![
            member("chief", 21, 20),
            member("tech", 22, 20),
            member("stranger", 30, 20),
        ];
        let model = ("anthropic", "claude-opus-5");
        let read = vec!["/Users/eddy".to_owned()];
        let at = Where {
            network: "dachshund",
            node: &[0x0a, 0xff],
            reached: "mini.local:7000",
            read: &read,
        };
        let away = team_files(&onboarding, &members, model, &at);
        let paths: Vec<&str> = away.iter().map(|(path, _)| path.as_str()).collect();
        let templates = onboarding.tools.iter().map(|(tool, _)| template_path(tool));
        let mut expected = vec![
            "/shared/agents/chief/agent.md".to_owned(),
            "/shared/agents/tech/agent.md".to_owned(),
        ];
        expected.extend(templates);
        expected.push(WHERE.to_owned());
        assert_eq!(paths, expected);
        assert!(
            paths.iter().all(|path| !path.starts_with("/home/")),
            "{paths:?}"
        );
        let template = &away[2];
        assert_eq!(template.1, onboarding.tools[0].1.as_bytes());
        let where_md = String::from_utf8(away.last().unwrap().1.clone()).unwrap();
        assert!(
            where_md.contains("Node 0aff, reached at mini.local:7000"),
            "{where_md}"
        );
        assert!(
            where_md.contains("Folders it reads: /Users/eddy."),
            "{where_md}"
        );
        let (config, pin) = Config::parse_pinned(&away[0].1).unwrap();
        assert_eq!(config.system, "You are chief.");
        assert_eq!(config.listen, ["founders"]);
        assert_eq!(config.max_tokens, 32000);
        assert_eq!(config.model, "claude-opus-5");
        assert_eq!(pin.provider.as_deref(), Some("anthropic"));
        let (tech, _) = Config::parse_pinned(&away[1].1).unwrap();
        assert!(tech.listen.is_empty());
    }

    fn member(name: &str, account: u64, manager: u64) -> Member {
        let name = name.to_owned();
        Member {
            name,
            account,
            manager,
        }
    }

    #[test]
    fn the_founder_hands_the_team_to_its_chief_and_the_chief_to_itself_last() {
        let team = [
            member("chief", 21, 20),
            member("tech", 22, 21),
            member("reviewer", 23, 20),
        ];
        let moves = [
            json!({"set_manager": {"account": 23, "manager": 21}}),
            json!({"set_manager": {"account": 21, "manager": 21}}),
        ];
        assert_eq!(handed_over(&team, 20), moves);
        let rooted = [
            member("chief", 21, 21),
            member("tech", 22, 21),
            member("reviewer", 23, 21),
        ];
        assert!(handed_over(&rooted, 20).is_empty());
        assert!(handed_over(&[], 20).is_empty());
    }

    #[test]
    fn the_room_it_greets_in_is_open_to_every_poster() {
        let room = open_room("founders");
        assert_eq!(
            room.pointer("/create_channel/channel_id"),
            Some(&json!("founders"))
        );
        assert_eq!(
            room.pointer("/create_channel/post_policy"),
            Some(&json!("open"))
        );
    }

    #[test]
    fn the_founded_notice_is_posted_once_in_its_room_and_concerns_the_chief() {
        let told = founded(12, 30, "founders");
        assert_eq!(
            told.pointer("/notify/at/resource/id"),
            Some(&json!("founders"))
        );
        assert_eq!(
            told.pointer("/notify/at/resource/program"),
            Some(&json!(chat::PROGRAM))
        );
        assert_eq!(
            told.pointer("/notify/message_id"),
            Some(&json!("founded-12"))
        );
        assert_eq!(told.pointer("/notify/notice/concerns"), Some(&json!([30])));
    }

    #[test]
    fn a_retried_greeting_goes_on_past_what_already_landed() {
        let refused = |reason| Err(abi::Refusal::new(reason, "refused".to_owned()));
        assert_eq!(once(Ok(Vec::new())), Ok(()));
        assert_eq!(once(refused(abi::reason::ALREADY_EXISTS)), Ok(()));
        assert_eq!(
            once(refused(abi::reason::UNAUTHORIZED)),
            Err("refused".to_owned())
        );
    }

    #[test]
    fn start_opens_each_onboarding_room_and_goes_on_past_one_already_open() {
        let exists = abi::Refusal::new(abi::reason::ALREADY_EXISTS, "the room is open".to_owned());
        let opened = format!("{} create_channel", chat::PROGRAM);
        let (client, host) = (unreached(), Fake::default().refusing(&opened, exists));
        let rooms = ["qa".to_owned(), "bugs".to_owned()];
        block_on(open_rooms(&node(&client, &host), &rooms)).unwrap();
        let ids: Vec<Value> = (host.sent().into_iter())
            .filter(|(program, _)| program == chat::PROGRAM)
            .filter_map(|(_, op)| op.pointer("/create_channel/channel_id").cloned())
            .collect();
        assert_eq!(ids, [json!("qa"), json!("bugs")]);
    }

    #[test]
    fn a_greeting_opens_its_room_binds_the_chief_there_and_tells_it_once() {
        let exists = abi::Refusal::new(abi::reason::ALREADY_EXISTS, "the room is open".to_owned());
        let opened = format!("{} create_channel", chat::PROGRAM);
        let (client, host) = (unreached(), Fake::default().refusing(&opened, exists));
        let chief = member("chief", 21, 20);
        let room = block_on(greet(&node(&client, &host), 20, &chief, "founders")).unwrap();
        assert_eq!(room, "founders");
        let programs: Vec<String> = host
            .sent()
            .into_iter()
            .map(|(program, _)| program)
            .collect();
        assert_eq!(
            programs,
            [chat::PROGRAM, harness::PROGRAM, conversations::PROGRAM]
        );
        let bound = &host.sent()[1].1;
        assert_eq!(bound.pointer("/open_thread/agent"), Some(&json!(21)));
    }

    #[test]
    fn a_file_is_put_as_its_chunks_and_the_live_team_policy_names_its_chief() {
        let put = put_change("/shared/agents/chief/agent.md", 5, &[[0xab; 32]]);
        let chunks = json!({"size": 5, "chunks": [{"sha256": "ab".repeat(32)}]});
        let expected = json!({"put": {"path": "/shared/agents/chief/agent.md", "exec": false, "meta": [], "content": {"chunks": chunks}}});
        assert_eq!(put, expected);
        let policy = |id: u64,
                      name: &str,
                      retired: bool,
                      switched_to: Option<u64>,
                      write: Value| json!({"id": id, "name": name, "owner": {"account": 20}, "retired": retired, "switched_to": switched_to, "write": write});
        let chief = json!({"listed": [{"account": 21}]});
        let two = json!({"listed": [{"account": 17}, {"account": 18}]});
        let policies = [
            policy(1, "Team", true, None, chief.clone()),
            policy(2, "Team", false, Some(4), chief.clone()),
            policy(3, "Only me", false, None, json!("owner")),
            policy(4, "Team", false, None, chief),
            policy(5, "Team", false, None, two),
        ];
        assert_eq!(listing(&policies, 21), Some(4));
        assert_eq!(listing(&policies, 22), None);
        assert_eq!(listed_roots(&policies), [21]);
        assert!(listed_roots(&[]).is_empty());
    }
}
