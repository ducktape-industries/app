//! This device's secrets: one store at the top of the host, kept through the shell's `contract::Secrets`, each
//! named under its network, the key seated there and the program whose view keeps it, and carried (`carry`) to
//! that name from the ones this device's other signing key and the program's former ids gave it.

use crate::contract::{KeyRefusal, Secrets};

const NO_STORE: &str = "This device has no key store, so it keeps no secret.";

/// Whose a secret is: the network, the key seated there and the program whose view keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner<'a> {
    pub chain: &'a str,
    pub signer: &'a str,
    pub program: &'a str,
}

impl Owner<'_> {
    pub fn named(&self, key: &str) -> String {
        let escaped = crate::runtime::escaped;
        format!(
            "view-secret:{}:{}:{}:{}",
            escaped(self.chain),
            escaped(self.signer),
            escaped(self.program),
            escaped(key)
        )
    }

    pub fn named_before(&self, key: &str, signers: &[String], renamed: &[String]) -> Vec<String> {
        let others = signers.iter().map(String::as_str);
        let others = others.filter(|signer| *signer != self.signer);
        let mut named = Vec::new();
        for signer in std::iter::once(self.signer).chain(others) {
            for program in std::iter::once(self.program).chain(renamed.iter().map(String::as_str)) {
                let owner = Owner {
                    chain: self.chain,
                    signer,
                    program,
                };
                named.push(owner.named(key));
            }
        }
        named.split_off(1)
    }
}

pub fn carry(name: &str, was: &[String]) -> Result<(), KeyRefusal> {
    if was.is_empty() || read(name)?.is_some() {
        return Ok(());
    }
    for former in was {
        if let Some(value) = read(former)? {
            keep(name, Some(&value))?;
            return keep(former, None);
        }
    }
    Ok(())
}

pub fn read(name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    read_in(crate::contract::os().secrets(), name)
}

pub fn keep(name: &str, value: Option<&[u8]>) -> Result<(), KeyRefusal> {
    keep_in(crate::contract::os().secrets(), name, value)
}

fn read_in(store: Option<&dyn Secrets>, name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    held(store)?.get(name)
}

fn keep_in(
    store: Option<&dyn Secrets>,
    name: &str,
    value: Option<&[u8]>,
) -> Result<(), KeyRefusal> {
    held(store)?.set(name, value)
}

fn held(store: Option<&dyn Secrets>) -> Result<&dyn Secrets, KeyRefusal> {
    store.ok_or_else(|| KeyRefusal::NoStore(NO_STORE.into()))
}

#[cfg(test)]
mod tests;
