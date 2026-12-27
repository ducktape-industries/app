//! What a network's programs call what they keep, for a card that names it: the question every program answers for its
//! own links (`store::labels`), written and read by the interface its code carries, so the app holds no program's shapes.
use std::collections::{BTreeMap, BTreeSet};

use borsh_json::Interface;
use serde_json::Value;
use store::labels::{Answered, QUERY, page, query};

use super::node::Node;
use super::*;
use crate::backend::views::Component;

type Path = Vec<String>;

/// What the program an item's address names calls what it keeps at `paths`, as far as it answers. One it names nothing
/// for is left out. A page answers one path at the least, so it is asked no more often than there are paths.
pub(super) async fn labels(
    node: &Node,
    program: &str,
    paths: BTreeSet<Path>,
) -> BTreeMap<Path, String> {
    let program = node.roster().named(program);
    let mut called = BTreeMap::new();
    let Some(interface) = interface(node, &program).await else {
        return called;
    };
    let paths = Vec::from_iter(paths);
    let mut after = Value::Null;
    for _ in &paths {
        let ask = query(QUERY, &paths, &after, paths.len() as u64);
        let Some((items, next)) = asked(node, &program, &interface, &ask).await else {
            break;
        };
        let named = (items.into_iter()).filter_map(|(path, label)| Some((path, label?)));
        called.extend(named);
        if next.is_null() {
            break;
        }
        after = next;
    }
    called
}

/// How `program` is asked and how it answers, as the code that runs now carries it.
async fn interface(node: &Node, program: &str) -> Option<Interface> {
    let Some((code, false)) = node.roster().code(program) else {
        return None;
    };
    let components = node.on.get()?.components()?;
    (components
        .indexed(&code, &node.network, &*node.signer())
        .await)
        .ok()?;
    let read = components.one(code, false, Component::Schema, |_| {}).await;
    let (section, _) = read.ok()??;
    let read = rt::task::blocking(move || Interface::read(section.code().bytes).ok());
    read.await.ok()?
}

async fn asked(
    node: &Node,
    program: &str,
    interface: &Interface,
    ask: &Value,
) -> Option<(Answered<String>, Value)> {
    let signer = node.signer();
    let answer = backend::signed_query(
        &node.client,
        backend::Layer::Confirmed,
        &*signer,
        &node.network,
        program,
        interface.encode_query(ask).ok()?,
    );
    let reply = interface.decode_reply(&answer.await.ok()?).ok()?;
    page(QUERY, &reply)
}
