//! `store.secret_get` / `store.secret_set`: a view's window onto the host's secrets (`crate::secrets`),
//! reaching only the names of its own network, seated key and program.

use super::View;
use super::kernel::{Answer, in_turn, spawn_reply};
use super::wire::{self, methods::Capability, methods::refusal};
use crate::contract::KeyRefusal;
use crate::secrets::Owner;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Request {
    Get(String),
    Set(String, Option<Vec<u8>>),
}

impl Request {
    fn read(
        capability: Capability,
        operation: &str,
        payload: &[u8],
    ) -> Option<Result<Self, wire::Error>> {
        let read = match (capability, operation) {
            (Capability::Store, "secret_get") => wire::decode_asked(payload).map(Self::Get),
            (Capability::Store, "secret_set") => wire::decode_asked(payload)
                .map(|(key, value): (String, Option<Vec<u8>>)| Self::Set(key, value)),
            _ => return None,
        };
        Some(read.map_err(malformed).and_then(Self::named))
    }

    fn key(&self) -> &str {
        match self {
            Self::Get(key) | Self::Set(key, _) => key,
        }
    }

    fn named(self) -> Result<Self, wire::Error> {
        match self.key().is_empty() {
            true => Err(malformed("a secret's key is not empty")),
            false => Ok(self),
        }
    }
}

pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
    props: &Option<Vec<u8>>,
) -> bool {
    let Some(read) = Request::read(capability, operation, payload) else {
        return false;
    };
    let asked = read.and_then(|request| Ok((name_of(view, props, request.key())?, request)));
    match asked {
        Ok(((name, was), request)) => ask(view, id, name, was, request),
        Err(refused) => view.reply(id, Err(refused)),
    }
    true
}

fn name_of(
    view: &View,
    props: &Option<Vec<u8>>,
    key: &str,
) -> Result<(String, Vec<String>), wire::Error> {
    let connection = &view.connection;
    if connection.stale() {
        return Err(wire::Error::new(
            refusal::STALE_CONNECTION,
            "view belongs to a previous network connection",
        ));
    }
    if connection.chain.is_empty() {
        return Err(wire::Error::new(
            refusal::NOT_CONNECTED,
            "not connected to a network",
        ));
    }
    let signer = props
        .as_deref()
        .and_then(super::store::signer_of)
        .unwrap_or_default();
    if signer.is_empty() {
        return Err(wire::Error::new(
            refusal::SESSION_LOCKED,
            "no key is unlocked, and a secret is kept only for one",
        ));
    }
    let owner = Owner {
        chain: &connection.chain,
        signer: &signer,
        program: view.program,
    };
    let device = super::store::carried_keys(view, &signer);
    let renamed = connection.on.roster().renamed_from(view.program);
    let was = owner.named_before(key, &device, &renamed);
    Ok((owner.named(key), was))
}

fn ask(view: &mut View, id: u64, name: String, was: Vec<String>, request: Request) {
    let (tell, answer) = tokio::sync::oneshot::channel();
    spawn_reply(view, id, async move {
        answer.await.unwrap_or_else(|_| {
            Err(wire::Error::new(
                refusal::HOST_FAULT,
                "the key store job died",
            ))
        })
    });
    let queue = name.clone();
    in_turn(&queue, move || async move {
        let _ = tell.send(kept(&name, &was, request).await);
    });
}

async fn kept(name: &str, was: &[String], request: Request) -> Answer {
    crate::secrets::carry(name, was).await.map_err(refused)?;
    let answered = match request {
        Request::Get(_) => {
            let value = crate::secrets::read(name).await;
            value.map(|value| wire::encode(&value))
        }
        Request::Set(_, value) => {
            let kept = crate::secrets::keep(name, value).await;
            kept.map(|()| wire::encode(&()))
        }
    };
    answered.map_err(refused)
}

pub(super) fn refused(why: KeyRefusal) -> wire::Error {
    let code = match why {
        KeyRefusal::NoStore(_) => refusal::NO_SECRET_STORE,
        KeyRefusal::Denied(_) | KeyRefusal::Broken(_) => refusal::SECRET_STORE_REFUSED,
    };
    let said = why
        .sentence()
        .of(ducktape_locale::Tongue::English)
        .to_string();
    wire::Error::new(code, said)
}

fn malformed(error: impl std::fmt::Display) -> wire::Error {
    wire::Error::new(refusal::MALFORMED_REQUEST, error.to_string())
}

#[cfg(test)]
mod tests;
