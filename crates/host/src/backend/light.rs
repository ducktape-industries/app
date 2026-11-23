//! Light mode: a host given a validator set to trust believes no node about the roster it runs
//! views from. It reads the programs role and each roster entry's row of it at the newest finalized
//! epoch close, proven under that close's roots, and runs that roster; anything unproven refuses it.
use std::sync::{Mutex, OnceLock};

use abi::Roles;
use abi::kernel::programs::{Entry, View};
pub use light::Trust;
use light::{Asked, Found, Prove, Proved, Proven};

use super::RpcClient;
use super::views::{Fetch, Program};

enum Mode {
    Trusting(Mutex<Trust>),
    Unusable(String),
}

static MODE: OnceLock<Mode> = OnceLock::new();

const NETWORK: &str = "$network";
const ROLES: &[u8] = b"roles";
const ENTRIES: &[u8] = b"p/";
const VIEWS: &[u8] = b"v/";

pub fn trust(trust: Trust) {
    let _ = MODE.set(Mode::Trusting(Mutex::new(trust)));
}

pub fn unusable(why: String) {
    let _ = MODE.set(Mode::Unusable(why));
}

pub(crate) async fn proven(
    client: &RpcClient,
    roster: Vec<Program>,
) -> Result<Vec<Program>, Fetch> {
    let held = match MODE.get() {
        None => return Ok(roster),
        Some(Mode::Unusable(why)) => return Err(Fetch::Refused(why.clone())),
        Some(Mode::Trusting(held)) => held,
    };
    let program = programs_role(client, held).await?;
    let mut asked: Vec<Asked> = roster
        .iter()
        .map(|entry| Asked {
            key: key_of(entry),
            value: None,
            before: None,
        })
        .collect();
    let mut proven = Vec::with_capacity(roster.len());
    while !asked.is_empty() {
        let answer = read(client, held, &program, asked.clone()).await?;
        let Sorted { programs, again } = sorted(asked, &answer.rows)?;
        proven.extend(programs);
        asked = again;
    }
    Ok(proven)
}

async fn programs_role(client: &RpcClient, held: &Mutex<Trust>) -> Result<String, Fetch> {
    let mut before = None;
    loop {
        let asked = Asked {
            key: ROLES.to_vec(),
            value: None,
            before,
        };
        let answer = read(client, held, NETWORK, vec![asked.clone()]).await?;
        match found(&answer.rows, &asked.key) {
            Some(Found::Written { value, .. }) => {
                let roles: Roles = abi::decode(value).map_err(unread)?;
                return roles.get(abi::role::PROGRAMS).cloned().ok_or_else(|| {
                    Fetch::Refused("the proven roles bind no programs role".into())
                });
            }
            Some(Found::Before(end)) => before = Some(moved_on(&asked, *end)?),
            Some(Found::Absent | Found::Unheld) | None => {
                return Err(Fetch::Refused(
                    "the node proved no roles at the newest close".into(),
                ));
            }
        }
    }
}

async fn read(
    client: &RpcClient,
    held: &Mutex<Trust>,
    program: &str,
    rows: Vec<Asked>,
) -> Result<Proved, Fetch> {
    let prove = Prove {
        program: program.to_owned(),
        rows,
    };
    let answer: Proved = client
        .prove(&prove)
        .await
        .map_err(|error| Fetch::Unreachable(error.to_string()))?;
    let mut trust = held
        .lock()
        .map_err(|_| Fetch::Refused("the light trust is poisoned".into()))?;
    let (moved, _) = trust.read(program, &answer).map_err(|refused| {
        Fetch::Refused(format!(
            "the node's proof of {program} is refused: {refused}"
        ))
    })?;
    *trust = moved;
    Ok(answer)
}

struct Sorted {
    programs: Vec<Program>,
    again: Vec<Asked>,
}

fn sorted(asked: Vec<Asked>, rows: &[Proven]) -> Result<Sorted, Fetch> {
    let mut programs = Vec::new();
    let mut again = Vec::new();
    for ask in asked {
        match found(rows, &ask.key) {
            Some(Found::Written { value, .. }) => programs.push(program_of(&ask.key, value)?),
            Some(Found::Before(end)) => {
                let before = Some(moved_on(&ask, *end)?);
                again.push(Asked { before, ..ask });
            }
            Some(Found::Absent | Found::Unheld) | None => {}
        }
    }
    Ok(Sorted { programs, again })
}

fn found<'a>(rows: &'a [Proven], key: &[u8]) -> Option<&'a Found> {
    rows.iter().find(|row| row.key == key).map(|row| &row.found)
}

fn moved_on(asked: &Asked, end: u64) -> Result<u64, Fetch> {
    let goes_back = asked.before.is_none_or(|before| end < before);
    match goes_back {
        true => Ok(end),
        false => Err(Fetch::Refused(format!(
            "the node sent the read of a row back to {end}, no earlier than it asked"
        ))),
    }
}

fn unread(refusal: abi::Refusal) -> Fetch {
    Fetch::Unreadable(refusal.sentence)
}

fn key_of(entry: &Program) -> Vec<u8> {
    let table = match entry.bare {
        true => VIEWS,
        false => ENTRIES,
    };
    let mut key = table.to_vec();
    for &byte in entry.name.as_bytes() {
        key.push(byte);
        if byte == 0 {
            key.push(0xFF);
        }
    }
    key.extend_from_slice(&[0, 0]);
    key
}

fn program_of(key: &[u8], value: &[u8]) -> Result<Program, Fetch> {
    let read = match key.starts_with(VIEWS) {
        true => {
            let view: View = abi::decode(value).map_err(unread)?;
            Program {
                name: view.name,
                code: view.view,
                bare: true,
            }
        }
        false => {
            let entry: Entry = abi::decode(value).map_err(unread)?;
            Program {
                name: entry.program,
                code: entry.code,
                bare: false,
            }
        }
    };
    let its_own_row = key_of(&read) == key;
    if !its_own_row {
        return Err(Fetch::Refused(format!(
            "the node proved {} under another program's row",
            read.name
        )));
    }
    Ok(read)
}

#[cfg(test)]
mod tests;
