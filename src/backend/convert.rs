//! JSON and a program's bytes, both ways, by the schema its code carries: the code the roster
//! lists for a program, its ops and queries encoded, its replies decoded, and what
//! network_schema tells of it. `ducktape-app send` and the gateway both convert here.
use std::fmt;

use borsh_json::discover::{self, Ask, Refusal, Side};
use borsh_json::tools::Described;
use borsh_json::{Fault, Interface, SECTION, Unreadable};
use serde_json::Value;

use super::RpcClient;
use super::views::{Blob, Fetch};

const TOOLS_SECTION: &str = "ducktape.tools";
const GUIDE_SECTION: &str = "ducktape.guide";

/// Why JSON and a program's bytes did not convert.
#[derive(Debug)]
pub(crate) enum Unconverted {
    /// The programs role's roster did not read.
    Unrostered(Fetch),
    /// The network runs no program by this name.
    Unlisted(String),
    /// The program's code did not read.
    Uncoded { program: String, fetch: Fetch },
    /// The code carries no schema section.
    Schemaless(String),
    /// The schema section does not read.
    Unreadable { program: String, why: Unreadable },
    /// The JSON does not fit the schema.
    Unencoded { program: String, fault: Fault },
    /// The bytes do not read as the schema's reply.
    Undecoded { program: String, fault: Fault },
    /// What the schema ask names does not exist, or the ask is no ask.
    Unasked(String),
    /// The code's sections do not read together.
    Corrupt { program: String, why: String },
}

impl fmt::Display for Unconverted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unconverted::Unrostered(fetch) => {
                write!(f, "the programs role's roster could not be read: {fetch}")
            }
            Unconverted::Unlisted(program) => {
                write!(f, "the network runs no program called {program}")
            }
            Unconverted::Uncoded { program, fetch } => {
                write!(f, "the code of {program} could not be read: {fetch}")
            }
            Unconverted::Schemaless(program) => write!(
                f,
                "the code of {program} carries no {SECTION} section, so no JSON encodes for it"
            ),
            Unconverted::Unreadable { program, why } => {
                write!(f, "the {SECTION} section of {program}'s code {why}")
            }
            Unconverted::Unencoded { program, fault } => {
                write!(f, "the op does not fit {program}'s schema: {fault}")
            }
            Unconverted::Undecoded { program, fault } => {
                write!(
                    f,
                    "the reply does not read as {program}'s schema says: {fault}"
                )
            }
            Unconverted::Unasked(sentence) => f.write_str(sentence),
            Unconverted::Corrupt { program, why } => {
                write!(f, "the sections of {program}'s code do not read: {why}")
            }
        }
    }
}

pub(crate) async fn code_of(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
    program: &str,
) -> Result<Blob, Unconverted> {
    let roster = super::views::programs(client, network, signer)
        .await
        .map_err(Unconverted::Unrostered)?;
    let listed = roster
        .iter()
        .find(|entry| (entry.name == program) & !entry.bare)
        .ok_or_else(|| Unconverted::Unlisted(program.to_owned()))?;
    let (code, _) = super::views::program_bytes(client, &listed.code)
        .await
        .map_err(|fetch| Unconverted::Uncoded {
            program: program.to_owned(),
            fetch,
        })?;
    Ok(code)
}

pub(crate) fn interface_of(program: &str, code: &[u8]) -> Result<Interface, Unconverted> {
    let section = super::views::section(code, SECTION)
        .ok_or_else(|| Unconverted::Schemaless(program.to_owned()))?;
    Interface::read(section).map_err(|why| Unconverted::Unreadable {
        program: program.to_owned(),
        why,
    })
}

pub(crate) fn op_bytes(
    program: &str,
    interface: &Interface,
    op: &Value,
) -> Result<Vec<u8>, Unconverted> {
    interface
        .encode_op(op)
        .map_err(|fault| Unconverted::Unencoded {
            program: program.to_owned(),
            fault,
        })
}

pub(crate) fn query_bytes(
    program: &str,
    interface: &Interface,
    query: &Value,
) -> Result<Vec<u8>, Unconverted> {
    interface
        .encode_query(query)
        .map_err(|fault| Unconverted::Unencoded {
            program: program.to_owned(),
            fault,
        })
}

pub(crate) fn reply_json(
    program: &str,
    interface: &Interface,
    reply: &[u8],
) -> Result<Value, Unconverted> {
    interface
        .decode_reply(reply)
        .map_err(|fault| Unconverted::Undecoded {
            program: program.to_owned(),
            fault,
        })
}

pub(crate) fn output_json(
    program: &str,
    interface: &Interface,
    payload: &[u8],
    output: &[u8],
) -> Value {
    interface.returned(program, payload, output)
}

pub(crate) fn schema(program: &str, code: &[u8], ask: Ask) -> Result<Value, Unconverted> {
    let interface = interface_of(program, code)?;
    let described = match super::views::section(code, TOOLS_SECTION) {
        Some(section) => borsh_json::tools::read(section).map_err(|why| Unconverted::Corrupt {
            program: program.to_owned(),
            why,
        })?,
        None => Described::default(),
    };
    let guide = super::views::section(code, GUIDE_SECTION);
    let answered = match ask {
        Ask::Roster | Ask::Index(_) => Ok(discover::index(program, &interface, &described)),
        Ask::Whole(_) => discover::whole(program, &interface),
        Ask::Op(_, name) => discover::unfold(program, &interface, &described, Side::Op, &name),
        Ask::Query(_, name) => {
            discover::unfold(program, &interface, &described, Side::Query, &name)
        }
        Ask::Guide(_) => discover::guide_headings(program, guide),
        Ask::Heading(_, heading) => discover::guide_section(program, guide, &heading),
    };
    answered.map_err(|refusal| match refusal {
        Refusal::Asked(sentence) => Unconverted::Unasked(sentence),
        Refusal::Corrupt(why) => Unconverted::Corrupt {
            program: program.to_owned(),
            why,
        },
    })
}

#[cfg(test)]
mod tests;
