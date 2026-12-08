//! This device's secrets: one store at the top of the host for every account (a network and the key seated
//! there), kept through the shell's `contract::Secrets`, each named under the program whose view keeps it.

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
