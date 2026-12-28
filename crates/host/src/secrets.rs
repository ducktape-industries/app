//! This device's secrets, in the one store its shell gives (`contract::Secrets`). A view's is named by its `Owner`,
//! the host's own `host-secret:` and what it is for. One instance of the app at a time carries a secret to the name
//! it has now (`carry`) or changes one from what it holds (`change`).

use ducktape_locale::Both;
use noded_client::words::{because, why};

use crate::contract::{KeyRefusal, Secrets};

const NO_STORE: Both<&str> = Both::new(
    "This device has no key store, so it keeps no secret.",
    "이 기기에는 키 저장소가 없어 비밀 값을 보관하지 못합니다.",
);
const TURN: &str = "secrets.turn";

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

pub async fn carry(name: &str, was: &[String]) -> Result<(), KeyRefusal> {
    carry_in(crate::contract::os().secrets(), name, was).await
}

async fn carry_in(
    store: Option<&dyn Secrets>,
    name: &str,
    was: &[String],
) -> Result<(), KeyRefusal> {
    if was.is_empty() || read_in(store, name).await?.is_some() {
        return Ok(());
    }
    let _turn = turn().await?;
    if read_in(store, name).await?.is_some() {
        return Ok(());
    }
    for former in was {
        if let Some(value) = read_in(store, former).await? {
            keep_in(store, name, Some(value)).await?;
            return keep_in(store, former, None).await;
        }
    }
    Ok(())
}

pub async fn read(name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    read_in(crate::contract::os().secrets(), name).await
}

pub async fn keep(name: &str, value: Option<Vec<u8>>) -> Result<(), KeyRefusal> {
    keep_in(crate::contract::os().secrets(), name, value).await
}

pub async fn change(
    name: &str,
    change: impl FnOnce(Option<Vec<u8>>) -> Option<Vec<u8>>,
) -> Result<(), KeyRefusal> {
    change_in(crate::contract::os().secrets(), name, change).await
}

async fn change_in(
    store: Option<&dyn Secrets>,
    name: &str,
    change: impl FnOnce(Option<Vec<u8>>) -> Option<Vec<u8>>,
) -> Result<(), KeyRefusal> {
    held(store)?;
    let _turn = turn().await?;
    let kept = read_in(store, name).await?;
    let next = change(kept.clone());
    match next == kept {
        true => Ok(()),
        false => keep_in(store, name, next).await,
    }
}

async fn turn() -> Result<Box<dyn Send>, KeyRefusal> {
    let os = crate::contract::os();
    let turn = os.disk().hold(&os.dirs().config.join(TURN)).await;
    turn.map_err(|error| {
        KeyRefusal::Denied(because(
            "This device could not change a secret",
            "이 기기에서 비밀 값을 바꾸지 못했습니다",
            &why(&error),
        ))
    })
}

async fn read_in(store: Option<&dyn Secrets>, name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    held(store)?.get(name).await
}

async fn keep_in(
    store: Option<&dyn Secrets>,
    name: &str,
    value: Option<Vec<u8>>,
) -> Result<(), KeyRefusal> {
    held(store)?.set(name, value).await
}

fn held(store: Option<&dyn Secrets>) -> Result<&dyn Secrets, KeyRefusal> {
    store.ok_or_else(|| KeyRefusal::NoStore(NO_STORE.into()))
}

#[cfg(test)]
mod tests;
