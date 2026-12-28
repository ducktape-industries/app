//! What a network's programs call what they keep, for a card that names it: the question every program answers for its
//! own links (`store::labels`), written and read by the interface its code carries, so the app holds no program's shapes.
use std::collections::{BTreeMap, BTreeSet};

use borsh_json::Interface;
use serde_json::Value;
use store::labels::{Answered, QUERY, page, query};

use super::node::Node;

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
    let Ok(Some(interface)) = node.interface(&program).await else {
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

async fn asked(
    node: &Node,
    program: &str,
    interface: &Interface,
    ask: &Value,
) -> Option<(Answered<String>, Value)> {
    let reply = node.asked(program, interface, ask).await.ok()??;
    page(QUERY, &reply)
}
