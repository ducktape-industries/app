//! JSON and a program's bytes by the schema its code carries: the code the roster lists for a
//! program, and an op encoded as the program's own bytes, for `ducktape-app send`.
use std::fmt;

use borsh_json::{Fault, Interface, SECTION, Unreadable};
use serde_json::Value;

use super::RpcClient;
use super::blobs::{Blob, Fetch};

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
    let (code, _) = super::blobs::kept_bytes(client, &listed.code)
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

#[cfg(test)]
mod tests;
