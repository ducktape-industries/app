//! `key.mls` and `key.mls_turn`: this device's MLS member of each program's groups, kept in that
//! program's own store file and secrets for its view and the views it frames (mls-keys' `Kept`),
//! changed only in the asking view's turn and saved as that turn ends.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mls_keys::{Call, Kept, Names, Store, mls_member};
use rand::RngCore as _;

use super::View;
use super::kernel::{in_order, spawn_host_subscription, spawn_reply};
use super::store::{self, File, Whose};
use super::wire::{self, methods, methods::Capability, methods::refusal};

const NAMES: Names = Names {
    device_secret: "seal/device",
    state_key: "mls/key",
    state: "mls/state",
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    Call(String, Vec<u8>),
    Turn(String),
}

impl Ask {
    fn read(
        capability: Capability,
        operation: &str,
        payload: &[u8],
    ) -> Option<Result<Self, wire::Error>> {
        let read = match (capability, operation) {
            (Capability::Key, "mls") => methods::decode::<methods::KeysAsk>(payload)
                .map(|asked| Self::Call(asked.program, asked.call)),
            (Capability::Key, "mls_turn") => methods::decode::<String>(payload).map(Self::Turn),
            _ => return None,
        };
        Some(read.map_err(|error| wire::Error::new(refusal::MALFORMED_REQUEST, error.to_string())))
    }

    fn program(&self) -> &str {
        match self {
            Self::Call(program, _) | Self::Turn(program) => program,
        }
    }
}

#[derive(Default)]
struct Member {
    kept: Option<Kept>,
    holder: Option<usize>,
    turns: Arc<tokio::sync::Mutex<()>>,
}

type Members = HashMap<PathBuf, Arc<Mutex<Member>>>;

fn members() -> MutexGuard<'static, Members> {
    static MEMBERS: OnceLock<Mutex<Members>> = OnceLock::new();
    MEMBERS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock(member: &Mutex<Member>) -> MutexGuard<'_, Member> {
    member
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Debug)]
struct Disk {
    file: File,
    chain: String,
    signer: String,
    device: Vec<String>,
    program: &'static str,
    was: Vec<String>,
    account: u64,
}

impl Disk {
    fn member(&self) -> Arc<Mutex<Member>> {
        members()
            .entry(self.file.path().to_owned())
            .or_default()
            .clone()
    }

    fn queue(&self) -> String {
        format!("{}.mls", self.file.path().to_string_lossy())
    }

    fn owner(&self) -> crate::secrets::Owner<'_> {
        crate::secrets::Owner {
            chain: &self.chain,
            signer: &self.signer,
            program: self.program,
        }
    }
}

impl Store for Disk {
    type Turn = Box<dyn Send>;

    async fn time(&self) -> Result<u64, wire::Error> {
        Ok(super::notify::now_ms())
    }

    async fn random32(&self) -> Result<[u8; 32], wire::Error> {
        random32()
    }

    async fn secret(&self, name: &str) -> Result<[u8; 32], wire::Error> {
        let owner = self.owner();
        let named = owner.named(name);
        let was = owner.named_before(name, &self.device, &self.was);
        crate::secrets::carry(&named, &was).map_err(super::secret::refused)?;
        let kept = crate::secrets::read(&named).map_err(super::secret::refused)?;
        if let Some(kept) = kept {
            return methods::decode::<[u8; 32]>(&kept)
                .map_err(|_| fault("a kept device secret is not 32 bytes"));
        }
        let made = random32()?;
        crate::secrets::keep(&named, Some(&methods::encode(&made)))
            .map_err(super::secret::refused)?;
        Ok(made)
    }

    async fn kept(&self, name: &str) -> Result<Option<Vec<u8>>, wire::Error> {
        let value = store::value(&self.file, name)?;
        let decoded = value
            .map(|bytes| methods::decode::<Vec<u8>>(&bytes))
            .transpose();
        decoded.map_err(|_| fault("the kept MLS state is not bytes"))
    }

    async fn keep(&self, name: &str, value: Vec<u8>) -> Result<(), wire::Error> {
        store::put(&self.file, name, methods::encode(&value))
    }

    async fn shares_turns(&self) -> bool {
        store::SHARED_ACROSS_INSTANCES
    }

    async fn turn(&self, name: &str) -> Result<Box<dyn Send>, wire::Error> {
        let held = store::turn_hold(&self.file, name)?;
        held.ok_or_else(|| fault("this device's store holds no turn across its instances"))
    }

    fn log(&self, line: &str) {
        tracing::warn!(target: "ducktape::app", reason = "mls_member", program = self.program, "{line}");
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
    let Some(read) = Ask::read(capability, operation, payload) else {
        return false;
    };
    let asked = read.and_then(|ask| Ok((located(view, props, ask.program())?, ask)));
    match asked {
        Ok((disk, Ask::Call(_, call))) => call_on(view, id, disk, call),
        Ok((disk, Ask::Turn(_))) => turn(view, id, disk),
        Err(refused) => view.reply(id, Err(refused)),
    }
    true
}

fn its_own(view: &View, asked: &str) -> Option<&'static str> {
    (view.program == asked).then_some(view.program)
}

fn located(view: &View, props: &Option<Vec<u8>>, asked: &str) -> Result<Disk, wire::Error> {
    let program = its_own(view, asked).ok_or_else(|| {
        let why = format!("{asked}'s member is kept for its own view alone");
        wire::Error::new("unauthorized", why)
    })?;
    let file = match store::file_of(view, props, program)? {
        Whose::Ready(file) => file,
        Whose::Waiting(_) => return Err(locked()),
    };
    let session = props
        .as_deref()
        .and_then(store::session_of)
        .unwrap_or_default();
    let (Some(account), false) = (session.account, session.signer.is_empty()) else {
        return Err(locked());
    };
    Ok(Disk {
        file,
        chain: view.connection.chain.clone(),
        device: store::carried_keys(view, &session.signer),
        signer: session.signer,
        program,
        was: view.connection.on.roster().renamed_from(program),
        account,
    })
}

fn admitted(holder: Option<usize>, asker: usize, call: &Call) -> Result<(), wire::Error> {
    let outside_its_turn = call.changes() && holder != Some(asker);
    match outside_its_turn {
        true => Err(wire::Error::new(
            "wrong_state",
            "a change to the member is made in its turn",
        )),
        false => Ok(()),
    }
}

fn call_on(view: &mut View, id: u64, disk: Disk, call: Vec<u8>) {
    let asker = store::instance(view);
    let (tell, answer) = tokio::sync::oneshot::channel();
    spawn_reply(view, id, async move {
        answer
            .await
            .unwrap_or_else(|_| Err(fault("the member's job died")))
    });
    let member = disk.member();
    in_order(&disk.queue(), move || {
        let answered = called(&member, &disk, asker, &call);
        let _ = tell.send(answered.map(|answer| methods::encode(&answer)));
    });
}

fn called(
    member: &Mutex<Member>,
    disk: &Disk,
    asker: usize,
    call: &[u8],
) -> Result<Vec<u8>, wire::Error> {
    let call = mls_keys::read(call)?;
    prepared()?;
    let mut member = lock(member);
    admitted(member.holder, asker, &call)?;
    let kept = opened(&mut member, disk)?;
    futures::executor::block_on(mls_keys::answer(&kept.at(disk), call))
}

fn opened<'a>(member: &'a mut Member, disk: &Disk) -> Result<&'a Kept, wire::Error> {
    let kept = match member.kept.take() {
        Some(kept) => kept,
        None => {
            let chain = mls_view::network(&disk.chain).into_bytes();
            let open = Kept::open(disk, NAMES, chain, disk.account, mls_keys::group_id);
            futures::executor::block_on(open)?
        }
    };
    Ok(member.kept.insert(kept))
}

fn turn(view: &mut View, id: u64, disk: Disk) {
    let holder = store::instance(view);
    spawn_host_subscription(view, id, move |mut items| async move {
        let member = disk.member();
        let turns = lock(&member).turns.clone();
        let alone = turns.lock_owned().await;
        let (tell, entered) = tokio::sync::oneshot::channel();
        let (entering, at) = (member.clone(), disk.clone());
        in_order(&disk.queue(), move || {
            let _ = tell.send(enter(&entering, &at, holder));
        });
        let device = match entered.await {
            Ok(Ok(device)) => device,
            Ok(Err(refused)) => {
                let _ = items.send(Err(refused)).await;
                return;
            }
            Err(_) => {
                let _ = items.send(Err(fault("the member's job died"))).await;
                return;
            }
        };
        let _held = Held {
            member,
            disk,
            device: Some(device),
            alone: Some(alone),
        };
        if items.send(Ok(methods::encode(&()))).await {
            std::future::pending::<()>().await;
        }
    });
}

fn enter(
    member: &Mutex<Member>,
    disk: &Disk,
    holder: usize,
) -> Result<Option<Box<dyn Send>>, wire::Error> {
    prepared()?;
    let mut member = lock(member);
    let device = futures::executor::block_on(opened(&mut member, disk)?.enter(disk))?;
    member.holder = Some(holder);
    Ok(device)
}

fn left(member: &Mutex<Member>, disk: &Disk) {
    let mut member = lock(member);
    member.holder = None;
    let Some(kept) = &member.kept else {
        return;
    };
    let saved = prepared().and_then(|()| futures::executor::block_on(kept.leave(disk)));
    if let Err(refused) = saved {
        tracing::warn!(
            target: "ducktape::app",
            reason = "mls_member_unsaved",
            program = disk.program,
            error = %refused.message,
            "the member's turn ended unsaved"
        );
    }
}

struct Held {
    member: Arc<Mutex<Member>>,
    disk: Disk,
    device: Option<Option<Box<dyn Send>>>,
    alone: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        let (member, disk) = (self.member.clone(), self.disk.clone());
        let (device, alone) = (self.device.take(), self.alone.take());
        in_order(&self.disk.queue(), move || {
            left(&member, &disk);
            drop(device);
            drop(alone);
        });
    }
}

fn prepared() -> Result<(), wire::Error> {
    if !mls_member::random::seeded() {
        mls_member::random::seed(random32()?);
    }
    mls_member::set_time(super::notify::now_ms());
    Ok(())
}

fn random32() -> Result<[u8; 32], wire::Error> {
    let mut drawn = [0; 32];
    rand::rngs::OsRng
        .try_fill_bytes(&mut drawn)
        .map_err(|error| wire::Error::new(refusal::HOST_FAULT, error.to_string()))?;
    Ok(drawn)
}

fn locked() -> wire::Error {
    wire::Error::new(
        refusal::SESSION_LOCKED,
        "no account is seated, and a member is kept only for one",
    )
}

fn fault(what: &str) -> wire::Error {
    wire::Error::new(refusal::HOST_FAULT, what.to_owned())
}

#[cfg(test)]
mod tests;
