//! The person's native yes before the device key signs an op a view asks
//! for, in two cases. An identity op that removes or suspends a key or an
//! agent, or stops a program running an agent: `RemoveKey`, `Revoke`,
//! `Suspend`, `SetScript` with no script, and any `identity` op this app
//! cannot read (the deployed program may know one this build does not).
//! And every op to a program bound to a role (the programs role, the
//! validators, identity) from a view whose own program is not: an account
//! with a grant may change that view's code (no vote reviews it), and the
//! card says what the op does in the target program's own words
//! (`program.describe`). Two ops ask no card: a view's own device entry (identity's
//! `PublishDeviceEntry`, `RetireDeviceEntry` naming the requesting view's program; any
//! other program's entry is carded), and `op.put`: the host builds
//! that blobs-role `Put` itself (`kernel::node::put`) from the bytes the
//! view hands it, so the view never writes the op and no card asks. The
//! app is a blind host, but it already names
//! `identity` (`backend/identity.rs`, `passkey.rs`, `join.rs`): this is the
//! one more place, and the one place these ops are named; every other
//! program it knows only by its role (`roles`).
//!
//! The ask waits here, as a notice waits in `notify::center`: the
//! request's `op.submit` task queues an [`Ask`] once its words are whole
//! (the target's description read), parks on its answer, and wakes the
//! shell ([`changes_channel`]), which shows the front of the queue in its
//! Approve-style dialog (`shell/layers/overlays/consent.rs`; under touch
//! the confirm sheet, [`sheet`]), answering
//! [`answer`] with the person's Approve or Cancel. Cancel, the dialog
//! closed any other way, or a window to ask in missing, refuses the view
//! `consent_refused`; nothing is signed. One ask waits per view at a time:
//! a second while one waits is refused as it would be queued.
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "ui")]
mod sheet;
#[cfg(feature = "ui")]
pub use sheet::{counts, sheet};

/// The card's title for an op to the person's account (identity's).
pub const ACCOUNT: &str = "Confirm a change to your account";
pub const NETWORK: &str = "Confirm a change to the network";
pub const CONNECT: &str = "Allow a connection from this device";
pub const SIGN_IN: &str = "Confirm where your sign-in goes";
pub const OUTSIDE: &str = "Allow a session outside the app";

/// What the dialog says for one op: its title ([`ACCOUNT`] or
/// [`NETWORK`]), the sentence, the asking program's id in it (its bytes,
/// which the card sets in mono; `None` when System asks), and what it
/// shows on its own: the thing the op names (a key's fingerprint, an
/// agent's number), or, `described`, the target program's own description
/// of the op ([`shown`]), which the request's task reads in before it
/// queues the ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub title: &'static str,
    pub said: String,
    pub id: Option<Range<usize>>,
    pub shown: Option<String>,
    pub described: bool,
    /// The same ask as a touch-first device draws it.
    pub card: Card,
    pub removal: Option<KeyRemoval>,
}

/// A key of the person's own account an op removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRemoval {
    pub account: u64,
    pub key: Vec<u8>,
}

const MOST_KEYS_AGREEING_TO_REMOVE_A_SENIOR_KEY: usize = 2;

/// The ask as the phone's confirm sheet words it (mobile
/// `src/kit/Confirm.tsx`, its `Ask`, and `src/network/consent.ts`): under
/// [`Words::title`] as its eyebrow, "<verb>: <target>", the op's facts
/// (its program, what it names, who signs), the line on what it takes
/// away, and its verb on the button beside Cancel, in danger for one that
/// takes something away. The host knows the op, its target's description
/// and the seated account's number, nothing more: where the phone names an
/// agent by its name, this names it by its number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub facts: Vec<Fact>,
    pub warning: String,
    pub verb: &'static str,
    pub danger: bool,
}

/// One row of the card: a label, its value, the value in mono or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub mono: bool,
}

impl Fact {
    fn new(label: &str, value: impl Into<String>, mono: bool) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            mono,
        }
    }
}

const APPROVE: &str = "Approve";

impl Words {
    /// The target's description of the op read in (`described`): the
    /// desktop's box ([`shown`]), and the card's title and its Operation
    /// row and fields, before who signs; the op's size where it describes
    /// nothing.
    pub fn describe(&mut self, description: Option<&describe::Description>, len: usize) {
        self.shown = Some(shown(description, len));
        let (operation, fields) = match description {
            Some(described) => (
                clip(&described.title),
                described
                    .fields
                    .iter()
                    .map(|field| Fact::new(&clip(&field.label), clip(&value(&field.value)), false))
                    .collect(),
            ),
            None => (format!("{len} bytes this app cannot read"), Vec::new()),
        };
        self.card.title = ask_title(
            self.card.verb,
            match description {
                Some(_) => &operation,
                None => "an operation this app cannot read",
            },
        );
        let at = self.card.facts.len().min(1);
        let rows = std::iter::once(Fact::new("Operation", operation, false)).chain(fields);
        self.card.facts.splice(at..at, rows);
    }

    pub fn held_by(&mut self, owner: Option<u64>) {
        let owner = owner.map_or_else(
            || "unclaimed".to_owned(),
            |owner| format!("account {owner}"),
        );
        self.said = self
            .said
            .replacen("Its owner", &format!("Its owner ({owner})"), 1);
        self.card.facts.push(Fact::new("Node owner", owner, false));
    }

    pub fn removing(&mut self, keys: &[identity::Key], signer: &[u8]) {
        let Some(removal) = &self.removal else {
            return;
        };
        let held = |wanted: &[u8]| keys.iter().find(|held| held.key == wanted);
        let (Some(removed), Some(remover)) = (held(&removal.key), held(signer)) else {
            return;
        };
        let label = removed
            .label
            .as_deref()
            .map_or_else(|| "Unlabelled key".to_owned(), clip);
        let hex = design::short_hex(&abi::hex(&removed.key));
        let added = date(removed.added_at);
        let own = removed.key == remover.key;
        let named = match own {
            true => format!(
                "this device's own key, {label} ({hex}, added {added}), from your account. Removing it signs this device out."
            ),
            false => format!("the key {label} ({hex}, added {added}) from your account."),
        };
        self.said = self.said.replacen("a key from your account.", &named, 1);
        self.shown = Some(hex.clone());
        self.card.title = format!("Remove key: {label} · {hex}");
        let at = self
            .card
            .facts
            .iter()
            .position(|fact| fact.label == "Key")
            .map_or(self.card.facts.len(), |at| at + 1);
        let named = [
            Fact::new("Label", label, false),
            Fact::new("Added", added, false),
        ];
        self.card.facts.splice(at..at, named);
        if own {
            self.card.title = self
                .card
                .title
                .replacen("Remove key", "Remove this device's key", 1);
            self.card.warning = "This is the key this device signs with. Removing it signs this device out of your account.".into();
            return;
        }
        let needed = keys
            .len()
            .saturating_sub(1)
            .min(MOST_KEYS_AGREEING_TO_REMOVE_A_SENIOR_KEY);
        let removes_a_senior_key = removed.added_at < remover.added_at;
        let waits_for_another_device = needed > 1;
        let records_an_agreement = removes_a_senior_key && waits_for_another_device;
        if !records_an_agreement {
            return;
        }
        self.said = self
            .said
            .replacen("asks to remove", "asks this device to agree to remove", 1);
        self.card.title = self
            .card
            .title
            .replacen("Remove key", "Agree to remove key", 1);
        self.card.verb = "Agree";
        self.card.warning = format!(
            "This records this device's agreement. The key stops signing for your account once {needed} of your devices have agreed: now, if another already has."
        );
    }
}

fn ask_title(verb: &str, what: &str) -> String {
    let said = what
        .split_once(" · ")
        .filter(|(head, _)| verb.to_lowercase().ends_with(&head.to_lowercase()));
    match said {
        Some((_, rest)) => format!("{verb}: {rest}"),
        None => format!("{verb}: {what}"),
    }
}

fn signs(own: Option<u64>) -> Fact {
    Fact::new(
        "Signs",
        own.map_or_else(|| "this phone".to_owned(), |own| format!("account {own}")),
        false,
    )
}

/// The request's end of its ask: what its task waits on for the person's
/// yes. An ask lives only as long as its request: this dropped unanswered
/// (the request refused after it was queued, its task aborted with its
/// view torn down), the ask is withdrawn, and the shell told to sync the
/// card (`changes_channel`), so no card stays up whose Approve goes
/// nowhere.
pub struct Told(tokio::sync::oneshot::Receiver<bool>);

impl Told {
    /// The person's answer; `None` when nobody can answer any more.
    pub async fn answer(&mut self) -> Option<bool> {
        (&mut self.0).await.ok()
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        moved();
    }
}

/// The shell's wake: one message each time a request queued its ask or
/// let go of it, from whichever thread did. Installing it replaces the one before; the
/// app installs one (`launch`); a test syncs by hand.
pub fn changes_channel() -> futures::channel::mpsc::UnboundedReceiver<()> {
    let (send, receive) = futures::channel::mpsc::unbounded();
    *changes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(send);
    receive
}

fn changes() -> &'static Mutex<Option<futures::channel::mpsc::UnboundedSender<()>>> {
    static CHANGES: OnceLock<Mutex<Option<futures::channel::mpsc::UnboundedSender<()>>>> =
        OnceLock::new();
    CHANGES.get_or_init(Mutex::default)
}

pub(super) fn moved() {
    if let Some(send) = &*changes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
    {
        let _ = send.unbounded_send(());
    }
}

/// One confirmation a view waits on.
pub struct Ask {
    pub id: u64,
    pub program: &'static str,
    pub instance: u64,
    pub words: Words,
    tell: tokio::sync::oneshot::Sender<bool>,
}

#[derive(Default)]
pub struct Queue {
    asks: Mutex<VecDeque<Ask>>,
    #[cfg(any(test, feature = "test-support"))]
    queued: std::sync::Condvar,
}

/// The asks waiting for the person, oldest first; the shell shows the front.
/// One queue for the process, as there is one person. On the test services
/// (`contract::testing`), one per test thread: the tests share the process,
/// and a card one test asks for would open in another test's window as its
/// dialog closed.
pub fn waiting() -> &'static Queue {
    #[cfg(any(test, feature = "test-support"))]
    {
        crate::contract::os();
        if crate::contract::testing::active() {
            thread_local! {
                static WAITING: &'static Queue = Box::leak(Box::default());
            }
            return WAITING.with(|waiting| *waiting);
        }
    }
    static WAITING: OnceLock<Queue> = OnceLock::new();
    WAITING.get_or_init(Queue::default)
}

fn lock() -> std::sync::MutexGuard<'static, VecDeque<Ask>> {
    lock_in(waiting())
}

fn lock_in(waiting: &'static Queue) -> std::sync::MutexGuard<'static, VecDeque<Ask>> {
    let mut asks = waiting
        .asks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    asks.retain(|ask| !ask.tell.is_closed());
    asks
}

#[cfg(any(test, feature = "test-support"))]
pub fn queued_front() -> (u64, Words) {
    let queue = waiting();
    let mut asks = lock_in(queue);
    loop {
        if let Some(ask) = asks.front() {
            return (ask.id, ask.words.clone());
        }
        asks = queue
            .queued
            .wait(asks)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        asks.retain(|ask| !ask.tell.is_closed());
    }
}

/// The front ask, as the dialog draws it: its id and its words. `None`
/// while nothing waits.
pub fn front() -> Option<(u64, Words)> {
    lock().front().map(|ask| (ask.id, ask.words.clone()))
}

pub fn front_asker() -> Option<(u64, u64)> {
    lock().front().map(|ask| (ask.id, ask.instance))
}

/// The person's answer to ask `id`: Approve (`true`) lets the op's task go
/// on to sign, anything else refuses it. An id that is not the front's is
/// one already answered, and nothing happens. Answers whether another
/// ask waits behind it.
pub fn answer(id: u64, yes: bool) -> bool {
    let mut waiting = lock();
    if waiting.front().is_some_and(|ask| ask.id == id)
        && let Some(ask) = waiting.pop_front()
    {
        let _ = ask.tell.send(yes);
    }
    !waiting.is_empty()
}

/// Every ask refused: the person had nowhere to answer (no console).
pub fn refuse_all() {
    for ask in lock().drain(..) {
        let _ = ask.tell.send(false);
    }
}

/// Whether an `op.submit` to `target` carrying `body` needs the person's
/// yes, and the words to ask it with. `program` is the requesting view's
/// program id, the roster's name for it: a view's manifest name is the
/// view's own word, and a hostile one would pick a name that reads as
/// someone else's (or carries a bidi override). The card names the asker
/// in one of two phrasings: "System" when genesis bound that program to a
/// role the kernel calls (`roles`, as the node's programs role answers them;
/// `None` when it does not), "Program <id>" for any other, the id as the
/// chain lists it and set in mono. No id reads as the first: a program
/// named `system` asks as "Program system". `own` is the account the seated key holds as the app
/// resolved it, `None` until it has: a `RemoveKey` names the account it
/// strips, which a manager may make an agent's, and the card says which.
///
/// The identity ops that remove, suspend or stop running are asked in
/// this app's own words, whoever asks. Any other op to a role's program is asked when the
/// requesting program is bound to no role, in a sentence that names the
/// role and the target's own description of the op (`described`, read by
/// the request's task).
pub fn needed(
    program: &str,
    roles: Option<&abi::Roles>,
    target: &str,
    body: &[u8],
    own: Option<u64>,
) -> Option<Words> {
    let bound = |name: &str| bound(name, roles);
    let (by, id) = asker(program, roles);
    let words = |said: String, shown: Option<String>, card: Card| Words {
        title: ACCOUNT,
        said,
        id: id.clone(),
        shown,
        described: false,
        card,
        removal: None,
    };
    let target_row = Fact::new("Program", target, true);
    let agent = |verb: &'static str, account: u64, warning: String, named: Vec<Fact>| Card {
        title: format!("{verb}: agent #{account}"),
        facts: [vec![target_row.clone()], named, vec![signs(own)]].concat(),
        warning,
        verb,
        danger: true,
    };
    let described = |warning: String| Card {
        title: String::new(),
        facts: vec![target_row.clone(), signs(own)],
        warning,
        verb: APPROVE,
        danger: false,
    };
    let identity_role = roles
        .and_then(|roles| roles.bound(abi::role::IDENTITY).ok())
        .map_or(identity::PROGRAM, String::as_str);
    if target == identity_role {
        let Ok(op) = abi::decode::<identity::Op>(body) else {
            return Some(Words {
                described: true,
                ..words(
                    format!(
                        "{by} asks your key to sign an identity operation this app cannot read."
                    ),
                    None,
                    described(
                        "This phone's key signs an identity operation this app cannot read. \
                         Approve only if you meant to."
                            .into(),
                    ),
                )
            });
        };
        let asked = match op {
            identity::Op::PublishDeviceEntry {
                program: ref entry, ..
            }
            | identity::Op::FoundDeviceGroup {
                program: ref entry, ..
            }
            | identity::Op::CommitDeviceGroup {
                program: ref entry, ..
            }
            | identity::Op::PublishDeviceKeyPackages {
                program: ref entry, ..
            }
            | identity::Op::SetAccountMlsKey {
                program: ref entry, ..
            }
            | identity::Op::ShareSecret {
                program: ref entry, ..
            }
            | identity::Op::RetireDeviceEntry { program: ref entry }
                if entry == program =>
            {
                return None;
            }
            identity::Op::RemoveKey { account, key } if own == Some(account) => {
                let fingerprint = noded_client::join::fingerprint(&key);
                Some(Words {
                    removal: Some(KeyRemoval { account, key }),
                    ..words(
                        format!(
                            "{by} asks to remove a key from your account. Approve only if you meant to."
                        ),
                        Some(fingerprint.clone()),
                        Card {
                            title: format!("Remove key: {fingerprint}"),
                            facts: vec![
                                target_row.clone(),
                                Fact::new("Key", fingerprint, true),
                                signs(own),
                            ],
                            warning: "This key stops signing for your account.".into(),
                            verb: "Remove",
                            danger: true,
                        },
                    )
                })
            }
            identity::Op::RemoveKey { account, key } => {
                let fingerprint = noded_client::join::fingerprint(&key);
                Some(words(
                    format!(
                        "{by} asks to remove a key from agent #{account}. Approve only if you meant to."
                    ),
                    Some(format!("#{account} · {fingerprint}")),
                    Card {
                        title: format!("Remove key: {fingerprint}"),
                        facts: vec![
                            target_row.clone(),
                            Fact::new("Agent", format!("#{account}"), false),
                            Fact::new("Key", fingerprint, true),
                            signs(own),
                        ],
                        warning: format!("This key stops signing for agent #{account}."),
                        verb: "Remove",
                        danger: true,
                    },
                ))
            }
            identity::Op::Revoke { account } => Some(words(
                format!("{by} asks to revoke agent #{account}. Its keys stop working for good."),
                Some(format!("#{account}")),
                agent(
                    "Revoke",
                    account,
                    format!("Revoking agent #{account} is final: its keys stop working for good."),
                    vec![Fact::new("Agent", format!("#{account}"), false)],
                ),
            )),
            identity::Op::Suspend { account } => Some(words(
                format!(
                    "{by} asks to suspend agent #{account}. It stops acting until it is resumed."
                ),
                Some(format!("#{account}")),
                agent(
                    "Suspend",
                    account,
                    format!("Agent #{account} stops acting until it is resumed."),
                    vec![Fact::new("Agent", format!("#{account}"), false)],
                ),
            )),
            identity::Op::SetScript {
                account,
                script: None,
            } => Some(words(
                format!(
                    "{by} asks to stop the program running agent #{account}. It acts for no program until it is given a script again."
                ),
                Some(format!("#{account}")),
                agent(
                    "Stop",
                    account,
                    format!(
                        "Agent #{account} acts for no program until it is given a script again."
                    ),
                    vec![Fact::new("Agent", format!("#{account}"), false)],
                ),
            )),
            identity::Op::Migrate { .. }
            | identity::Op::Index { .. }
            | identity::Op::Create { .. }
            | identity::Op::CreateAgent { .. }
            | identity::Op::AddKey { .. }
            | identity::Op::SetName { .. }
            | identity::Op::SetProfile { .. }
            | identity::Op::SetStatus { .. }
            | identity::Op::Resume { .. }
            | identity::Op::SetOwnership { .. }
            | identity::Op::SetManager { .. }
            | identity::Op::RevokeMany { .. }
            | identity::Op::AddReaderKey { .. }
            | identity::Op::Foreign { .. }
            | identity::Op::ForeignCard { .. }
            | identity::Op::PublishDeviceEntry { .. }
            | identity::Op::RetireDeviceEntry { .. }
            | identity::Op::FoundDeviceGroup { .. }
            | identity::Op::CommitDeviceGroup { .. }
            | identity::Op::PublishDeviceKeyPackages { .. }
            | identity::Op::SetAccountMlsKey { .. }
            | identity::Op::ShareSecret { .. }
            | identity::Op::NodeAccount { .. }
            | identity::Op::Invite { .. }
            | identity::Op::WithdrawInvite { .. }
            | identity::Op::CreateInvited { .. }
            | identity::Op::AddKeyInvited { .. }
            | identity::Op::SetScript {
                script: Some(_), ..
            } => None,
        };
        if asked.is_some() {
            return asked;
        }
    }
    let roles = roles.filter(|_| !bound(program))?;
    let (role, _) = roles.iter().find(|(_, bound)| *bound == target)?;
    let (title, what, phone) = match role {
        abi::role::VALIDATORS => (
            NETWORK,
            "vote in the validators' program".to_owned(),
            "votes in the validators' program".to_owned(),
        ),
        abi::role::IDENTITY => (
            ACCOUNT,
            "sign an identity operation".to_owned(),
            "signs an identity operation".to_owned(),
        ),
        other => (
            NETWORK,
            format!("sign an op on the {other} role"),
            format!("signs an op on the {other} role"),
        ),
    };
    Some(Words {
        title,
        said: format!("{by} asks your key to {what}. Approve only if you meant to."),
        id,
        shown: None,
        described: true,
        card: described(format!(
            "This phone's key {phone}. Approve only if you meant to."
        )),
        removal: None,
    })
}

pub(super) fn bound(program: &str, roles: Option<&abi::Roles>) -> bool {
    roles.is_some_and(|roles| roles.iter().any(|(_, bound)| bound == program))
}

fn asker(program: &str, roles: Option<&abi::Roles>) -> (String, Option<Range<usize>>) {
    const PROGRAM: &str = "Program ";
    match bound(program, roles) {
        true => ("System".to_owned(), None),
        false => (
            format!("{PROGRAM}{program}"),
            Some(PROGRAM.len()..PROGRAM.len() + program.len()),
        ),
    }
}

/// One step of an `op.bulk` as its card shows it.
pub enum Row {
    /// An op this app words itself (`needed`), its words made whole.
    Worded { target: String, words: Words },
    /// Any other op: its target's description, if it gives one, its size, and the warning
    /// `needed` gives a role's op (empty where it asks nothing).
    Described {
        target: String,
        description: Option<describe::Description>,
        len: usize,
        warning: String,
    },
}

pub fn bulk(program: &str, roles: Option<&abi::Roles>, own: Option<u64>, rows: Vec<Row>) -> Words {
    let (by, id) = asker(program, roles);
    let identity_role = roles
        .and_then(|roles| roles.bound(abi::role::IDENTITY).ok())
        .map_or(identity::PROGRAM, String::as_str);
    let count = rows.len();
    let mut title = NETWORK;
    let mut lines = Vec::with_capacity(count);
    let mut facts = Vec::with_capacity(count + 1);
    let mut warnings = Vec::new();
    let mut danger = false;
    for (index, row) in rows.into_iter().enumerate() {
        let (target, what) = match row {
            Row::Worded { target, words } => {
                danger |= words.card.danger;
                warnings.push(words.card.warning);
                (target, words.card.title)
            }
            Row::Described {
                target,
                description,
                len,
                warning,
            } => {
                warnings.push(warning);
                (
                    target,
                    shown(description.as_ref(), len).replace('\n', " · "),
                )
            }
        };
        if target == identity_role {
            title = ACCOUNT;
        }
        let step = format!("{what} ({target})");
        lines.push(format!("{}. {step}", index + 1));
        facts.push(Fact::new(&format!("Step {}", index + 1), step, false));
    }
    facts.push(signs(own));
    warnings
        .push("They land together or not at all: if one is refused, none of them stays.".into());
    let mut said = std::collections::HashSet::new();
    warnings.retain(|warning| !warning.is_empty() && said.insert(warning.clone()));
    Words {
        title,
        said: format!(
            "{by} asks your key to sign {count} operations as one. Approve only if you meant to."
        ),
        id,
        shown: Some(lines.join("\n")),
        described: false,
        card: Card {
            title: format!("{APPROVE}: {count} operations together"),
            facts,
            warning: warnings.join(" "),
            verb: APPROVE,
            danger,
        },
        removal: None,
    }
}

/// Where an earlier step's result goes in `shown`, a step's description: the one field that
/// differs between the step described with the fill all 0x00 (`low`) and all 0xFF (`high`).
pub fn fill_shown(
    shown: &mut describe::Description,
    low: Option<&describe::Description>,
    high: Option<&describe::Description>,
    from: u32,
) -> Result<(), String> {
    let unplaced = || {
        format!(
            "the card cannot show where the result of step {} goes",
            from + 1
        )
    };
    let (Some(low), Some(high)) = (low, high) else {
        return Err(unplaced());
    };
    let shaped_as_shown = |other: &describe::Description| {
        other.title == shown.title
            && other.fields.len() == shown.fields.len()
            && (other.fields.iter().zip(&shown.fields)).all(|(field, own)| field.label == own.label)
    };
    let both_shaped = shaped_as_shown(low) && shaped_as_shown(high);
    if !both_shaped {
        return Err(unplaced());
    }
    let differing: Vec<usize> = (0..low.fields.len())
        .filter(|&at| low.fields[at].value != high.fields[at].value)
        .collect();
    let [field] = differing[..] else {
        return Err(unplaced());
    };
    shown.fields[field].value = describe::Value::Text(format!("the result of step {}", from + 1));
    Ok(())
}

pub fn allowing(
    program: &str,
    roles: Option<&abi::Roles>,
    target: &str,
    own: Option<u64>,
) -> Result<Option<Words>, String> {
    let unbound = !bound(program, roles);
    let Some(roles) = roles.filter(|_| unbound) else {
        return Ok(None);
    };
    let Some((role, _)) = roles.iter().find(|(_, bound)| *bound == target) else {
        return Ok(None);
    };
    let role = role.to_string();
    let identity_program = roles
        .bound(abi::role::IDENTITY)
        .ok()
        .map_or(identity::PROGRAM, String::as_str);
    let validators_program = roles.bound(abi::role::VALIDATORS).ok().map(String::as_str);
    let is_identity = target == identity_program;
    let is_validators = validators_program == Some(target);
    if is_identity {
        return Err(format!("{target}'s ops are confirmed one by one"));
    }
    if is_validators {
        return Err(format!("{target}'s ops are confirmed one by one"));
    }
    const PROGRAM: &str = "Program ";
    let warning = format!(
        "This phone's key signs {program}'s ops on the {role} role until its window closes. Approve only if you meant to."
    );
    Ok(Some(Words {
        title: NETWORK,
        said: format!(
            "{PROGRAM}{program} asks your key to sign its ops on the {role} role while its window is open. Approve only if you meant to."
        ),
        id: Some(PROGRAM.len()..PROGRAM.len() + program.len()),
        shown: None,
        described: false,
        card: Card {
            title: format!("Allow: ops on the {role} role"),
            facts: vec![Fact::new("Program", target, true), signs(own)],
            warning,
            verb: APPROVE,
            danger: false,
        },
        removal: None,
    }))
}

pub fn sealing(program: &str, node: &[u8], opened_by: &str) -> Words {
    const PROGRAM: &str = "Program ";
    let hex = abi::hex(node);
    let short = design::short_hex(&hex);
    Words {
        title: SIGN_IN,
        said: format!(
            "{PROGRAM}{program} asks to send your model sign-in, sealed for {opened_by}, to node {short}. Its owner can then serve agents with this account. Approve only if you chose this node."
        ),
        id: Some(PROGRAM.len()..PROGRAM.len() + program.len()),
        shown: Some(hex.clone()),
        described: false,
        card: Card {
            title: ask_title("Send", &format!("your sign-in to node {short}")),
            facts: vec![
                Fact::new("Program", program, true),
                Fact::new("Opened by", opened_by, true),
                Fact::new("Node", hex, true),
            ],
            warning: "The node's owner can serve agents with this account. Approve only if you chose this node.".to_owned(),
            verb: "Send",
            danger: false,
        },
        removal: None,
    }
}

/// The role programs the person let one view write while it is open (`op.allow`).
#[derive(Clone, Debug, Default)]
pub struct Allowed(std::sync::Arc<Mutex<std::collections::BTreeSet<String>>>);

impl Allowed {
    pub fn holds(&self, target: &str) -> bool {
        self.0.lock().is_ok_and(|allowed| allowed.contains(target))
    }

    pub fn give(&self, target: String) {
        if let Ok(mut allowed) = self.0.lock() {
            allowed.insert(target);
        }
    }
}

#[cfg(test)]
mod allowing_tests {
    use super::*;

    #[test]
    fn a_view_bound_to_no_role_is_asked_once_for_a_role_and_never_for_identity_or_votes() {
        let roles = abi::Roles::from_iter([
            (abi::role::VALIDATORS, "valset"),
            (abi::role::IDENTITY, "identity"),
            (abi::role::EGRESS, "egress"),
        ]);
        let words = allowing("speech", Some(&roles), "egress", Some(18))
            .unwrap()
            .expect("a role's program asks");
        assert!(words.said.starts_with("Program speech asks"), "{words:?}");
        assert_eq!(&words.said[words.id.clone().unwrap()], "speech");
        assert_eq!(allowing("egress", Some(&roles), "egress", None), Ok(None));
        assert_eq!(allowing("speech", Some(&roles), "forge", None), Ok(None));
        assert!(allowing("speech", Some(&roles), "identity", None).is_err());
        assert!(allowing("speech", Some(&roles), "valset", None).is_err());
        let doubled = abi::Roles::from_iter([
            (abi::role::AWAITS, "identity"),
            (abi::role::IDENTITY, "identity"),
            (abi::role::BLOBS, "valset"),
            (abi::role::VALIDATORS, "valset"),
        ]);
        assert!(allowing("speech", Some(&doubled), "identity", None).is_err());
        assert!(allowing("speech", Some(&doubled), "valset", None).is_err());
        let allowed = Allowed::default();
        assert!(!allowed.holds("egress"));
        allowed.give("egress".into());
        assert!(allowed.holds("egress"));
        assert!(!allowed.holds("identity"));
    }
}

/// What the card shows for an op its target describes: the program's own
/// title, then its fields, `label value`, on one line; the op's size where
/// it describes nothing (no describe module, bytes it cannot read, the
/// node not reached). The op is the view's: every title, label and value
/// is [`clip`]ped.
pub fn shown(description: Option<&describe::Description>, len: usize) -> String {
    let Some(description) = description else {
        return format!("{len} bytes this app cannot read");
    };
    let title = clip(&description.title);
    if description.fields.is_empty() {
        return title;
    }
    let fields: Vec<String> = description
        .fields
        .iter()
        .map(|field| format!("{} {}", clip(&field.label), clip(&value(&field.value))))
        .collect();
    format!("{title}\n{}", fields.join(" · "))
}

const MAX_VALUE: usize = 160;

fn clip(text: &str) -> String {
    let text: String = text.chars().filter(super::kernel::plain).collect();
    match text.char_indices().nth(MAX_VALUE) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

fn value(shown: &describe::Value) -> String {
    use describe::Value;
    let short = |bytes: &[u8]| design::short_hex(&abi::hex(bytes));
    match shown {
        Value::Text(text) | Value::Program(text) => text.clone(),
        Value::Account(number) => format!("#{number}"),
        Value::Key(key) => noded_client::join::fingerprint(key),
        Value::Hash(bytes) => short(bytes),
        Value::Amount { value, decimals } => match 10u128.checked_pow(u32::from(*decimals)) {
            Some(scale) if *decimals > 0 => format!(
                "{}.{:0width$}",
                value / scale,
                value % scale,
                width = usize::from(*decimals)
            ),
            _ => value.to_string(),
        },
        Value::Time(millis) => date(*millis),
        Value::Bytes { len: 0, .. } => "0 bytes".into(),
        Value::Bytes {
            len: 1..=32,
            preview,
        } => short(preview),
        Value::Bytes { len, preview } => format!("{len} bytes · {}", short(preview)),
        Value::List(items) => items.iter().map(value).collect::<Vec<_>>().join(", "),
    }
}

fn date(millis: u64) -> String {
    let seconds = millis / 1000;
    let of_day = seconds % 86_400;
    format!(
        "{}, {:02}:{:02} UTC",
        super::day(seconds),
        of_day / 3_600,
        of_day % 3_600 / 60,
    )
}

pub(super) fn queue_in(
    waiting: &'static Queue,
    program: &'static str,
    instance: u64,
    words: Words,
) -> Option<Told> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let mut asks = lock_in(waiting);
    if asks
        .iter()
        .any(|ask| ask.program == program && ask.instance == instance)
    {
        return None;
    }
    let (tell, told) = tokio::sync::oneshot::channel();
    asks.push_back(Ask {
        id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        program,
        instance,
        words,
        tell,
    });
    #[cfg(any(test, feature = "test-support"))]
    waiting.queued.notify_all();
    Some(Told(told))
}

pub fn outside_grant(session: &str, right: &str) -> Words {
    Words {
        title: OUTSIDE,
        said: format!(
            "{session} asks to work this app's windows until you revoke it in Settings → Outside sessions."
        ),
        id: None,
        shown: Some(right.to_owned()),
        described: false,
        card: Card {
            title: format!("Allow: {session}"),
            facts: vec![
                Fact::new("Session", session, false),
                Fact::new("Right", right, false),
            ],
            warning: "It works this app's windows until you revoke it in Settings.".into(),
            verb: "Allow",
            danger: false,
        },
        removal: None,
    }
}

pub fn queue_outside(words: Words) -> Option<Told> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let instance = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let told = queue_in(waiting(), "gateway", instance, words);
    moved();
    told
}

/// [`queue_in`] this thread's queue.
#[cfg(any(test, feature = "test-support"))]
pub fn queue(program: &'static str, instance: u64, words: Words) -> Option<Told> {
    queue_in(waiting(), program, instance, words)
}

#[cfg(feature = "sockets")]
pub(super) fn connect(program: &str, hosts: &[String]) -> Words {
    let lead = "Program ";
    Words {
        title: CONNECT,
        said: format!(
            "{lead}{program} asks to connect from this device to the hosts below. What it sends goes from this device straight to them, never through the network."
        ),
        id: Some(lead.len()..lead.len() + program.len()),
        shown: Some(hosts.join("\n")),
        described: false,
        card: Card {
            title: format!("Connect: {program}"),
            facts: vec![
                Fact::new("Program", program, true),
                Fact::new("Hosts", hosts.join(", "), true),
            ],
            warning: "It sends and hears what it likes on these hosts whenever it runs, from this device.".into(),
            verb: "Allow",
            danger: false,
        },
        removal: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outside_card_names_the_session_and_the_right_it_asks() {
        let granted = outside_grant("Claude Code", "App windows");
        assert_eq!(granted.shown.as_deref(), Some("App windows"));
        assert!(!granted.described);
        assert_eq!(
            granted.said,
            "Claude Code asks to work this app's windows until you revoke it in Settings → Outside sessions."
        );
    }

    #[test]
    fn the_ops_that_remove_or_suspend_are_asked_and_nothing_else_is() {
        let asked =
            |op: &identity::Op| needed("chat", None, identity::PROGRAM, &abi::encode(op), Some(7));
        let remove = identity::Op::RemoveKey {
            account: 7,
            key: vec![1, 2, 3],
        };
        let fingerprint = noded_client::join::fingerprint(&[1, 2, 3]);
        let removed = asked(&remove).unwrap();
        assert!(
            removed
                .said
                .starts_with("Program chat asks to remove a key from your account"),
            "{removed:?}"
        );
        assert_eq!(removed.shown.as_deref(), Some(fingerprint.as_str()));
        for own in [Some(8), None] {
            let removed =
                needed("chat", None, identity::PROGRAM, &abi::encode(&remove), own).unwrap();
            assert!(
                removed
                    .said
                    .starts_with("Program chat asks to remove a key from agent #7"),
                "{removed:?}"
            );
            assert_eq!(
                removed.shown.as_deref(),
                Some(format!("#7 · {fingerprint}").as_str())
            );
        }
        let revoked = asked(&identity::Op::Revoke { account: 12 }).unwrap();
        assert!(revoked.said.contains("revoke agent #12"), "{revoked:?}");
        assert_eq!(revoked.shown.as_deref(), Some("#12"));
        let suspended = asked(&identity::Op::Suspend { account: 12 }).unwrap();
        assert!(
            suspended.said.contains("suspend agent #12"),
            "{suspended:?}"
        );
        let stopped = asked(&identity::Op::SetScript {
            account: 12,
            script: None,
        })
        .unwrap();
        assert!(
            stopped
                .said
                .starts_with("Program chat asks to stop the program running agent #12."),
            "{stopped:?}"
        );
        assert_eq!(stopped.shown.as_deref(), Some("#12"));
        for op in [
            identity::Op::Resume { account: 12 },
            identity::Op::SetName {
                account: 12,
                name: "x".into(),
            },
            identity::Op::CreateAgent { name: "x".into() },
            identity::Op::SetScript {
                account: 12,
                script: Some(identity::Script {
                    calls: "harness".into(),
                    config: "agents/ada.md".into(),
                }),
            },
            identity::Op::Create {
                name: "x".into(),
                scheme: abi::Scheme::Ed25519,
            },
        ] {
            assert_eq!(asked(&op), None, "{op:?}");
        }
        let unread = needed("chat", None, identity::PROGRAM, &[0xff, 0xff], Some(7)).unwrap();
        assert!(unread.said.contains("cannot read"), "{unread:?}");
        assert_eq!((unread.shown, unread.described), (None, true));
        assert_eq!(needed("chat", None, "chat", &[0xff, 0xff], Some(7)), None);
    }

    #[test]
    fn a_role_program_asks_as_system_and_any_other_by_its_id() {
        let suspend = abi::encode(&identity::Op::Suspend { account: 12 });
        let said = |program: &str, roles: Option<&abi::Roles>| {
            let target = roles.map_or(identity::PROGRAM, |roles| {
                roles.bound(abi::role::IDENTITY).unwrap().as_str()
            });
            needed(program, roles, target, &suspend, Some(7))
                .unwrap()
                .said
        };
        let roles = abi::Roles::from_iter([
            (abi::role::PROGRAMS, "programs-b"),
            (abi::role::VALIDATORS, "valset-b"),
            (abi::role::IDENTITY, "identity-b"),
            (abi::role::BLOBS, "blobs-b"),
            (abi::role::AWAITS, "awaits-b"),
            (abi::role::EGRESS, "egress-b"),
        ]);
        for program in [
            "programs-b",
            "valset-b",
            "identity-b",
            "blobs-b",
            "awaits-b",
            "egress-b",
        ] {
            assert_eq!(
                said(program, Some(&roles)),
                "System asks to suspend agent #12. It stops acting until it is resumed."
            );
        }
        for program in ["chat", identity::PROGRAM, "programs"] {
            assert_eq!(
                said(program, Some(&roles)),
                format!(
                    "Program {program} asks to suspend agent #12. It stops acting until it is resumed."
                )
            );
        }
        assert!(said("programs-b", None).starts_with("Program programs-b asks"));
        let unbound: abi::Roles = roles
            .iter()
            .filter(|(role, _)| *role != abi::role::EGRESS)
            .collect();
        assert!(said("egress-b", Some(&unbound)).starts_with("Program egress-b asks"));
    }

    #[test]
    fn no_program_id_asks_as_the_system() {
        let suspend = abi::encode(&identity::Op::Suspend { account: 12 });
        let roles = abi::Roles::from_iter([
            (abi::role::PROGRAMS, "programs"),
            (abi::role::VALIDATORS, "valset"),
            (abi::role::IDENTITY, identity::PROGRAM),
            (abi::role::BLOBS, "blobs"),
            (abi::role::AWAITS, "awaits"),
            (abi::role::EGRESS, "egress"),
        ]);
        let asked = |program: &str| {
            needed(program, Some(&roles), identity::PROGRAM, &suspend, Some(7)).unwrap()
        };
        let words = asked("system");
        assert_eq!(
            words.said,
            "Program system asks to suspend agent #12. It stops acting until it is resumed."
        );
        assert_eq!(words.id.map(|id| &words.said[id]), Some("system"));
        let system = asked("valset");
        assert_eq!(
            (system.said.as_str(), system.id),
            (
                "System asks to suspend agent #12. It stops acting until it is resumed.",
                None
            )
        );
    }

    #[test]
    fn a_view_no_vote_reviewed_asks_for_every_op_to_a_role() {
        let roles = abi::Roles::from_iter([
            (abi::role::PROGRAMS, "programs"),
            (abi::role::VALIDATORS, "valset"),
            (abi::role::IDENTITY, identity::PROGRAM),
            (abi::role::BLOBS, "blobs"),
            (abi::role::AWAITS, "awaits"),
            (abi::role::EGRESS, "egress"),
        ]);
        let op = [1, 2, 3];
        let add_key = abi::encode(&identity::Op::AddKey {
            scheme: abi::Scheme::Ed25519,
            label: None,
            consent: identity::Consent {
                account: 7,
                key: vec![1, 2, 3],
                expires_at: 0,
                proof: vec![],
            },
        });
        let asked = |program: &str, target: &str, body: &[u8]| {
            needed(program, Some(&roles), target, body, Some(7))
        };
        for (target, body, title, what) in [
            (
                "valset",
                &op[..],
                NETWORK,
                "vote in the validators' program",
            ),
            (
                "programs",
                &op[..],
                NETWORK,
                "sign an op on the programs role",
            ),
            (
                identity::PROGRAM,
                &add_key[..],
                ACCOUNT,
                "sign an identity operation",
            ),
            ("blobs", &op[..], NETWORK, "sign an op on the blobs role"),
            ("awaits", &op[..], NETWORK, "sign an op on the awaits role"),
            ("egress", &op[..], NETWORK, "sign an op on the egress role"),
        ] {
            let words = asked("chat", target, body).expect(target);
            let phone = what
                .replacen("vote", "votes", 1)
                .replacen("sign ", "signs ", 1);
            assert_eq!(
                words,
                Words {
                    title,
                    said: format!(
                        "Program chat asks your key to {what}. Approve only if you meant to."
                    ),
                    id: Some(8..12),
                    shown: None,
                    described: true,
                    card: Card {
                        title: String::new(),
                        facts: vec![
                            Fact::new("Program", target, true),
                            Fact::new("Signs", "account 7", false),
                        ],
                        warning: format!("This phone's key {phone}. Approve only if you meant to."),
                        verb: APPROVE,
                        danger: false,
                    },
                    removal: None,
                },
                "{target}"
            );
            for own in [
                "valset",
                "programs",
                identity::PROGRAM,
                "blobs",
                "awaits",
                "egress",
            ] {
                assert_eq!(asked(own, target, body), None, "{own} to {target}");
            }
            assert_eq!(
                needed("chat", None, target, body, Some(7)),
                None,
                "{target}"
            );
        }
        for target in ["chat", "forge"] {
            assert_eq!(asked("chat", target, &op), None, "{target}");
        }
        let remove = abi::encode(&identity::Op::RemoveKey {
            account: 7,
            key: vec![1, 2, 3],
        });
        for (program, by) in [("chat", "Program chat"), ("programs", "System")] {
            let words = asked(program, identity::PROGRAM, &remove).unwrap();
            assert_eq!(
                words.said,
                format!(
                    "{by} asks to remove a key from your account. Approve only if you meant to."
                )
            );
            assert_eq!((words.title, words.described), (ACCOUNT, false));
        }
    }

    #[test]
    fn a_views_device_entry_to_identity_asks_no_card() {
        let roles = abi::Roles::from_iter([(abi::role::IDENTITY, identity::PROGRAM)]);
        let publish = abi::encode(&identity::Op::PublishDeviceEntry {
            kind: identity::DeviceKind::Person,
            program: "chat".into(),
            agreement_key: [1; 32],
            mls_signature_key: [2; 32],
            signature: vec![3; 64],
        });
        let retire = abi::encode(&identity::Op::RetireDeviceEntry {
            program: "chat".into(),
        });
        let group = [
            identity::Op::FoundDeviceGroup {
                program: "chat".into(),
                generation: 1,
                chain: vec![],
            },
            identity::Op::CommitDeviceGroup {
                program: "chat".into(),
                commit: vec![4],
                welcome: None,
                chain: vec![5],
            },
            identity::Op::PublishDeviceKeyPackages {
                program: "chat".into(),
                key_packages: vec![vec![6]],
                last_resort: None,
            },
            identity::Op::SetAccountMlsKey {
                program: "chat".into(),
                generation: 1,
                epoch: 2,
                mls_signature_key: [7; 32],
                sealed: vec![8],
            },
            identity::Op::ShareSecret {
                program: "chat".into(),
                name: [9; 32],
                generation: 1,
                epoch: 2,
                sealed: vec![10],
            },
        ]
        .map(|op| abi::encode(&op));
        for body in [publish, retire].into_iter().chain(group) {
            let own = needed("chat", Some(&roles), identity::PROGRAM, &body, Some(7));
            assert_eq!(own, None);
            let other = needed("other", Some(&roles), identity::PROGRAM, &body, Some(7));
            assert!(other.is_some());
        }
    }

    #[test]
    fn a_role_vote_reads_in_its_programs_words() {
        let open = halo_contract::Op::Open {
            name: "ducktape/live".into(),
            cap: halo_contract::Class::Client,
        };
        let vote = valset::Op::Vote(valset::Motion::Role {
            role: abi::role::HALO.into(),
            op: abi::encode(&open),
        });
        assert_eq!(
            shown(Some(&valset::describe(&vote)), 0),
            "Vote · Open lane · ducktape/live\ncap Client"
        );
    }

    #[test]
    fn a_description_reads_as_its_title_then_its_fields() {
        use describe::{Value, field};
        let description = describe::Description {
            title: "Schedule · chat".into(),
            fields: vec![
                field("change", Value::text("Set")),
                field("program", Value::Program("chat".into())),
                field("code", Value::Hash(vec![0xab; 32])),
                field("account", Value::Account(7)),
                field(
                    "amount",
                    Value::Amount {
                        value: 12_345,
                        decimals: 2,
                    },
                ),
                field("count", Value::count(3)),
                field("expires at", Value::Time(1_791_900_000_000)),
                field("leap", Value::Time(951_782_400_000)),
                field("params", Value::bytes(&[0xcd; 40])),
                field("empty", Value::bytes(&[])),
                field(
                    "both",
                    Value::List(vec![Value::Account(1), Value::Account(2)]),
                ),
            ],
        };
        assert_eq!(
            shown(Some(&description), 99),
            "Schedule · chat\nchange Set · program chat · code abababab…abab · account #7 · \
             amount 123.45 · count 3 · expires at 13 Oct 2026, 14:00 UTC · \
             leap 29 Feb 2000, 00:00 UTC · params 40 bytes · cdcdcdcd…cdcd · empty 0 bytes · \
             both #1, #2"
        );
        let long = describe::Description {
            title: "x".repeat(400),
            fields: vec![],
        };
        assert_eq!(shown(Some(&long), 9), format!("{}…", "x".repeat(MAX_VALUE)));
        assert_eq!(shown(None, 3), "3 bytes this app cannot read");
        let forged = "a\nb\u{202e}c\u{2029}";
        let forged = describe::Description {
            title: format!("Set name · {forged}"),
            fields: vec![field(forged, Value::text(forged))],
        };
        assert_eq!(shown(Some(&forged), 9), "Set name · abc\nabc abc");
    }

    #[test]
    fn the_phones_card_words_the_op_as_the_phone_does() {
        use describe::{Value, field};
        let card = |op: identity::Op, own: Option<u64>| {
            needed("chat", None, identity::PROGRAM, &abi::encode(&op), own)
                .unwrap()
                .card
        };
        let program = Fact::new("Program", identity::PROGRAM, true);
        let agent = Fact::new("Agent", "#12", false);
        assert_eq!(
            card(identity::Op::Suspend { account: 12 }, Some(7)),
            Card {
                title: "Suspend: agent #12".into(),
                facts: vec![
                    program.clone(),
                    agent.clone(),
                    Fact::new("Signs", "account 7", false)
                ],
                warning: "Agent #12 stops acting until it is resumed.".into(),
                verb: "Suspend",
                danger: true,
            }
        );
        assert_eq!(
            card(identity::Op::Revoke { account: 12 }, None),
            Card {
                title: "Revoke: agent #12".into(),
                facts: vec![
                    program.clone(),
                    agent,
                    Fact::new("Signs", "this phone", false)
                ],
                warning: "Revoking agent #12 is final: its keys stop working for good.".into(),
                verb: "Revoke",
                danger: true,
            }
        );
        let roles = abi::Roles::from_iter([(abi::role::PROGRAMS, "programs")]);
        let ask = || needed("explorer", Some(&roles), "programs", &[1, 2, 3], None).unwrap();
        let mut words = ask();
        words.describe(
            Some(&describe::Description {
                title: "Schedule · chat".into(),
                fields: vec![field("height", Value::count(2442))],
            }),
            3,
        );
        assert_eq!(words.card.title, "Approve: Schedule · chat");
        assert_eq!(
            words.card.facts,
            [
                Fact::new("Program", "programs", true),
                Fact::new("Operation", "Schedule · chat", false),
                Fact::new("height", "2442", false),
                Fact::new("Signs", "this phone", false),
            ]
        );
        assert_eq!((words.card.verb, words.card.danger), (APPROVE, false));
        let mut words = ask();
        words.describe(None, 3);
        assert_eq!(
            words.card.title,
            "Approve: an operation this app cannot read"
        );
        assert_eq!(
            words.card.facts[1],
            Fact::new("Operation", "3 bytes this app cannot read", false)
        );
        assert_eq!(ask_title("Schedule", "Schedule · chat"), "Schedule: chat");
    }

    #[test]
    fn removing_a_senior_key_that_needs_another_device_asks_this_one_to_agree() {
        let key = |key: &[u8], added_at: u64| identity::Key {
            scheme: abi::Scheme::Ed25519,
            key: key.to_vec(),
            label: None,
            added_at,
        };
        let asked = |removed: &[u8]| {
            let remove = identity::Op::RemoveKey {
                account: 7,
                key: removed.to_vec(),
            };
            needed(
                "chat",
                None,
                identity::PROGRAM,
                &abi::encode(&remove),
                Some(7),
            )
            .unwrap()
        };
        let three = [key(&[1], 1), key(&[2], 2), key(&[3], 3)];

        let mut senior = asked(&[1]);
        senior.removing(&three, &[3]);
        assert_eq!(senior.card.verb, "Agree");
        assert_eq!(
            senior.card.title,
            "Agree to remove key: Unlabelled key · 01"
        );
        assert!(
            senior
                .card
                .warning
                .contains("once 2 of your devices have agreed")
        );
        assert!(
            senior
                .said
                .contains("asks this device to agree to remove the key Unlabelled key (01, added ")
        );

        let mut junior = asked(&[2]);
        junior.removing(&three[1..], &[3]);
        assert_eq!(junior.card.verb, "Remove");
        assert_eq!(junior.card.title, "Remove key: Unlabelled key · 02");
        assert_eq!(
            junior.card.warning,
            "This key stops signing for your account."
        );
        assert_eq!(junior.shown.as_deref(), Some("02"));
        assert!(
            junior
                .said
                .contains("asks to remove the key Unlabelled key (02, added "),
            "{}",
            junior.said
        );
        let labels: Vec<&str> = junior.card.facts.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["Program", "Key", "Label", "Added", "Signs"]);

        let mut own = asked(&[3]);
        own.removing(&three, &[3]);
        assert_eq!(own.card.verb, "Remove");
        assert_eq!(
            own.card.title,
            "Remove this device's key: Unlabelled key · 03"
        );
        assert!(own.card.warning.contains("signs this device out"));
        assert!(
            own.said
                .contains("this device's own key, Unlabelled key (03, added "),
            "{}",
            own.said
        );
        assert!(own.said.contains("Removing it signs this device out."));
        let mut unread = asked(&[1]);
        let before = unread.clone();
        unread.removing(&[], &[3]);
        assert_eq!(unread, before);
        assert_eq!(before.card.verb, "Remove");
    }

    #[test]
    fn an_ask_lives_only_as_long_as_its_request() {
        let mut woken = changes_channel();
        let words = Words {
            title: ACCOUNT,
            said: "x".into(),
            id: None,
            shown: None,
            described: false,
            card: Card::default(),
            removal: None,
        };
        let told = queue("t", 1, words.clone()).expect("queued");
        let (id, _) = front().expect("waits");
        assert!(queue("t", 1, words.clone()).is_none(), "one per view");
        drop(told);
        assert_eq!(front(), None, "withdrawn with its request");
        assert!(woken.try_recv().is_ok(), "the shell is told");
        assert!(!answer(id, true), "nothing to answer");
        let told = queue("t", 1, words).expect("the view may ask again");
        let (next, _) = front().unwrap();
        assert_ne!(id, next);
        assert!(!answer(next, false));
        drop(told);
    }
}

#[cfg(test)]
mod sealing_tests {
    use super::*;

    #[test]
    fn a_sign_in_sealed_for_a_node_names_the_program_the_opener_the_node_and_its_owner() {
        let node = [0xc3; 32];
        let hex = abi::hex(&node);
        let mut words = sealing("harness", &node, "pond/model");
        words.held_by(Some(148));
        assert_eq!(words.title, SIGN_IN);
        assert_eq!(&words.said[words.id.clone().unwrap()], "harness");
        assert!(
            words.said.contains("Its owner (account 148) can"),
            "{words:?}"
        );
        assert!(words.said.contains("sealed for pond/model"), "{words:?}");
        assert_eq!(words.shown.as_deref(), Some(hex.as_str()));
        let facts: Vec<(&str, &str)> = words
            .card
            .facts
            .iter()
            .map(|fact| (fact.label.as_str(), fact.value.as_str()))
            .collect();
        assert_eq!(
            facts,
            [
                ("Program", "harness"),
                ("Opened by", "pond/model"),
                ("Node", hex.as_str()),
                ("Node owner", "account 148")
            ]
        );
        let mut unclaimed = sealing("harness", &node, "pond/model");
        unclaimed.held_by(None);
        assert!(
            unclaimed.said.contains("Its owner (unclaimed)"),
            "{unclaimed:?}"
        );
    }
}

#[cfg(test)]
mod bulk_tests {
    use super::*;

    fn relink(policy: &str) -> describe::Description {
        describe::Description {
            title: "Relink · files".into(),
            fields: vec![
                describe::Field {
                    label: "key".into(),
                    value: describe::Value::Text("/shared/agents/rover".into()),
                },
                describe::Field {
                    label: "policy".into(),
                    value: describe::Value::Text(policy.into()),
                },
            ],
        }
    }

    #[test]
    fn the_field_a_fill_writes_shows_as_the_earlier_steps_result() {
        let mut shown = relink("#0");
        let high = relink("#18446744073709551615");
        fill_shown(&mut shown, Some(&relink("#0")), Some(&high), 3).unwrap();
        assert_eq!(
            shown.fields[1].value,
            describe::Value::Text("the result of step 4".into())
        );
        assert_eq!(shown.fields[0], relink("#0").fields[0]);
    }

    #[test]
    fn a_fill_the_card_cannot_place_is_refused() {
        let mut shown = relink("#0");
        assert!(fill_shown(&mut shown, None, Some(&relink("#1")), 0).is_err());
        assert!(fill_shown(&mut shown, Some(&relink("#0")), Some(&relink("#0")), 0).is_err());
        let mut two_fields = relink("#1");
        two_fields.fields[0].value = describe::Value::Text("/elsewhere".into());
        assert!(fill_shown(&mut shown, Some(&relink("#0")), Some(&two_fields), 0).is_err());
    }

    #[test]
    fn one_card_lists_every_step_in_order_and_says_they_land_together() {
        let rows = vec![
            Row::Described {
                target: "identity".into(),
                description: Some(describe::Description {
                    title: "Create agent · rover".into(),
                    fields: Vec::new(),
                }),
                len: 9,
                warning: String::new(),
            },
            Row::Described {
                target: "files".into(),
                description: None,
                len: 12,
                warning: String::new(),
            },
        ];
        let words = bulk("harness-view", None, Some(15), rows);
        assert_eq!(
            words.said,
            "Program harness-view asks your key to sign 2 operations as one. Approve only if you meant to."
        );
        assert_eq!(
            words.shown.as_deref(),
            Some("1. Create agent · rover (identity)\n2. 12 bytes this app cannot read (files)")
        );
        assert_eq!(words.title, ACCOUNT);
        assert_eq!(words.card.facts.len(), 3);
        assert_eq!(words.card.facts[0].label, "Step 1");
        assert!(!words.described);
        assert!(words.card.warning.contains("land together or not at all"));
    }

    #[test]
    fn a_role_steps_warning_stays_on_the_bulk_card_once() {
        let warning =
            "This phone's key votes in the validators' program. Approve only if you meant to.";
        let vote = || Row::Described {
            target: "valset".into(),
            description: None,
            len: 4,
            warning: warning.into(),
        };
        let words = bulk("harness-view", None, None, vec![vote(), vote()]);
        assert!(words.card.warning.starts_with(warning));
        assert_eq!(words.card.warning.matches(warning).count(), 1);
    }
}
