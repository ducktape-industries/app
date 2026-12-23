//! Where a view comes from: the connected node's roster. The programs
//! role names every program and the code blob it runs; a program that ships a
//! view carries it inside that blob, as the custom section
//! [`VIEW_SECTION`] — one artifact, one blob id. The app reads the section
//! out and mounts it. A program without the section has no view, which is
//! the network's fact, not a failure. The programs role also lists view-only
//! entries: a name and a blob that is the view itself, with no program
//! behind it (Explorer); they follow the programs.
//!
//! A program's NOTIFIER, the headless half that decides its notices, rides
//! in its view's module (the view's `ducktape.notify.manifest` section), or,
//! in code packed before that, in a module of its own, the custom section
//! [`NOTIFY_SECTION`] of the same blob (`runtime::notifier` reads both).
//!
//! The packer lifts the view's manifests beside it in that blob
//! ([`Lifted`]): a program never opened on this device is listed from its
//! manifest alone, and its view's code is read once a pane claims it, or
//! for the notifier inside it.
//!
//! Nothing here knows a program by name: the roster's order (programs by
//! name, then view-only entries by name, as the programs role answers them) is the
//! rail's order where the views' manifests name no `order` or `group`
//! (`Roster::rail`), the manifest inside the view names the tab.

mod components;
mod kept;
pub use components::{Component, Components, Lifted};
pub use kept::Kept;

use abi::BlobId;

use super::RpcClient;
use super::blobs::{Blob, Fetch, fetch_error, kept_on_disk, read_kept};
use noded_client::wire::Layer;

pub const VIEW_SECTION: &str = "ducktape.view";
pub const NOTIFY_SECTION: &str = "ducktape.notify";

/// One roster entry, as the rail lists it.
#[derive(Clone, Debug, PartialEq, Eq, borsh::BorshSerialize, borsh::BorshDeserialize)]
pub struct Program {
    pub name: String,
    pub code: BlobId,
    /// `code` is the view itself, with no program behind it.
    pub bare: bool,
}

pub async fn programs(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
) -> Result<Vec<Program>, Fetch> {
    listed(client, network, signer)
        .await
        .map(|(_, programs)| programs)
}

pub async fn listed(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
) -> Result<(u64, Vec<Program>), Fetch> {
    use ::programs::{Query, Reply};
    let Reply::Roster {
        height,
        programs,
        views,
    } = ask(client, network, signer, Query::Roster).await?
    else {
        return Err(Fetch::Unreadable(
            "the programs role answered no roster".into(),
        ));
    };
    let programs = programs.into_iter().map(|entry| Program {
        name: entry.program,
        code: entry.code,
        bare: false,
    });
    let views = views.into_iter().map(|view| Program {
        name: view.name,
        code: view.view,
        bare: true,
    });
    let (roster, misspelled): (Vec<Program>, Vec<Program>) = programs
        .chain(views)
        .partition(|program| program::is_id(&program.name));
    misspelled_said(
        network,
        misspelled.into_iter().map(|program| program.name).collect(),
    );
    Ok((height, roster))
}

fn misspelled_said(network: &str, ids: Vec<String>) {
    static LAST: std::sync::Mutex<std::collections::BTreeMap<String, Vec<String>>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let last = last.entry(network.to_owned()).or_default();
    if *last != ids {
        if !ids.is_empty() {
            tracing::warn!(
                target: "ducktape::app",
                reason = "program_id_misspelled",
                ids = ?ids,
                "the node lists program ids that are neither a name nor owner/name of 1..=64 of [a-z0-9_-] each; they are left off the roster"
            );
        }
        *last = ids;
    }
}

/// Which programs fill the roles the kernel calls, as genesis bound them
/// and the programs role answers them.
pub async fn roles(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
) -> Result<abi::Roles, Fetch> {
    use ::programs::{Query, Reply};
    match ask(client, network, signer, Query::Roles).await? {
        Reply::Roles(roles) => Ok(roles),
        _ => Err(Fetch::Unreadable(
            "the programs role answered the roles question with another reply".into(),
        )),
    }
}

pub async fn renames(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
    height: u64,
) -> Result<Vec<(String, String)>, Fetch> {
    use ::programs::{Query, Reply};
    let answer = match asked(client, network, signer, Query::Renames(height)).await {
        Err(noded_client::Asked::Node(noded_client::Error::Refused(refusal)))
            if refusal.reason == abi::reason::INVALID_INPUT =>
        {
            return Ok(Vec::new());
        }
        answer => answer.map_err(asked_error)?,
    };
    match decoded(&answer)? {
        Reply::Renames(renames) => Ok(renames),
        _ => Err(Fetch::Unreadable(
            "the programs role answered the renames question with another reply".into(),
        )),
    }
}

pub async fn next_scheduled(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
) -> Result<Option<u64>, Fetch> {
    use ::programs::{PageRequest, Query, Reply};
    let mut page = PageRequest::default();
    let mut soonest_ahead: Option<u64> = None;
    loop {
        let pending = match ask(client, network, signer, Query::Scheduled { page }).await? {
            Reply::Scheduled(pending) => pending,
            _ => {
                return Err(Fetch::Unreadable(
                    "the programs role answered the schedule question with another reply".into(),
                ));
            }
        };
        let ahead_on_this_page = pending
            .items
            .iter()
            .map(|change| change.height)
            .filter(|at| *at > pending.height)
            .min();
        soonest_ahead = soonest_ahead.into_iter().chain(ahead_on_this_page).min();
        let Some(after) = pending.next else {
            return Ok(soonest_ahead);
        };
        page = PageRequest {
            after: Some(after),
            ..PageRequest::default()
        };
    }
}

async fn ask(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
    query: ::programs::Query,
) -> Result<::programs::Reply, Fetch> {
    let answer = asked(client, network, signer, query)
        .await
        .map_err(asked_error)?;
    decoded(&answer)
}

async fn asked(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
    query: ::programs::Query,
) -> Result<Vec<u8>, noded_client::Asked> {
    let payload = abi::encode(&query);
    client
        .role_query(
            Layer::Preconfirmed,
            signer,
            network.as_bytes(),
            abi::role::PROGRAMS,
            payload,
        )
        .await
}

fn asked_error(asked: noded_client::Asked) -> Fetch {
    match asked {
        noded_client::Asked::Unsigned(refusal) => Fetch::Unsigned(refusal.0),
        noded_client::Asked::Node(error) => fetch_error(error),
    }
}

fn decoded(answer: &[u8]) -> Result<::programs::Reply, Fetch> {
    abi::decode(answer).map_err(|refusal| Fetch::Unreadable(refusal.sentence))
}

/// The view inside `code`'s blob, or `None` when the program ships none; a
/// `bare` blob is the view itself. A blob read once is kept in the cache
/// directory under its id; the word beside the bytes says where they came
/// from, `disk` or `node`.
pub async fn view_of(
    client: &RpcClient,
    code: &BlobId,
    bare: bool,
    asking: impl FnOnce(),
) -> Result<Option<(Blob, &'static str)>, Fetch> {
    let (blob, source) = read_kept(client, code, asking).await?;
    Ok(view_in(blob, bare).map(|view| (view, source)))
}

pub fn view_in(blob: Blob, bare: bool) -> Option<Blob> {
    match bare {
        true => Some(blob),
        false => blob.part(|body| section(body, VIEW_SECTION)),
    }
}

/// The notifier inside `code`'s blob, or `None` when the program ships
/// none (a view-only entry's blob is its view, and carries it the same
/// way). Every listed program's blob is
/// asked, to find the few that carry one, and a blob is megabytes, most of
/// it the view: it is mapped from the cache ([`cached`]) and the notifier
/// alone handed on, as a part of the map. A cache that cannot keep it (a
/// full disk) fails the read: a notifier is not worth a whole blob held.
pub async fn notifier_of(client: &RpcClient, code: &BlobId) -> Result<Option<Blob>, Fetch> {
    let (blob, _) = kept_on_disk(client, code, || {}).await.map_err(|error| {
        Fetch::Unreadable(format!("the program's code could not be kept: {error}"))
    })??;
    Ok(blob.part(|body| section(body, NOTIFY_SECTION)))
}

/// The bytes of the custom section `name`, out of a core module or a
/// component (where the section may sit on a nested core module).
pub fn section<'a>(bytes: &'a [u8], name: &str) -> Option<&'a [u8]> {
    wasmparser::Parser::new(0)
        .parse_all(bytes)
        .find_map(|payload| match payload {
            Ok(wasmparser::Payload::CustomSection(section)) if section.name() == name => {
                Some(section.data())
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_section_is_read_out_of_a_core_module() {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        let name = VIEW_SECTION.as_bytes();
        let body = b"view bytes";
        let mut section = vec![name.len() as u8];
        section.extend_from_slice(name);
        section.extend_from_slice(body);
        module.push(0);
        module.push(section.len() as u8);
        module.extend_from_slice(&section);
        assert_eq!(super::section(&module, VIEW_SECTION), Some(&body[..]));
        assert_eq!(super::section(b"\0asm\x01\0\0\0", VIEW_SECTION), None);
    }
}
