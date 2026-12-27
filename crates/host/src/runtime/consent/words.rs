//! What a consent card says, in the order every device shows it: what a yes does, what follows from it, whose words
//! those are, the facts, the verb. What an op takes away is said in the words of the program it goes to
//! (`describe::WARNING_SECTION`), an account in them by its name. The app reads identity's ops itself in three places. Two
//! need what no pure module sees, the account and the asking view: to name a key leaving the person's own account, and
//! to leave a view's own device entry unasked. The third reads the op alone: a block asks no role card, since it takes
//! nothing from anyone, the view asks before it, and Settings undoes it.
use std::collections::{BTreeMap, BTreeSet};

use super::bound;
use crate::locale::{Both, Tongue, Words};
use crate::runtime::devices::{Device, Grantee};

/// A card in one language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// What a yes does.
    pub head: Words,
    /// What follows from it.
    pub body: Words,
    /// Whose words the two are, where they are not the app's.
    pub source: Option<Words>,
    pub facts: Vec<Fact>,
    /// The no beside the verb, where it is more than Cancel.
    pub refuse: Option<Words>,
    pub verb: Words,
    /// It takes something away, or nobody could tell that it does not.
    pub danger: bool,
}

/// One row of the card; an identifier's value is set in mono.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub label: Words,
    pub value: Words,
    pub mono: bool,
}

fn fact(label: Words, value: Words) -> Fact {
    Fact {
        label,
        value,
        mono: false,
    }
}

fn identifier(label: Words, value: String) -> Fact {
    Fact {
        mono: true,
        ..fact(label, Words::as_is(value))
    }
}

/// One op a view asks this device's key to sign.
#[derive(Clone)]
pub struct Signing {
    /// The requesting view's program id, the roster's name for it: a view's manifest name is the
    /// view's own word, and a hostile one would pick a name that reads as someone else's.
    pub program: String,
    /// `None` until the node's programs role answered them.
    pub roles: Option<abi::Roles>,
    pub target: String,
    pub body: Vec<u8>,
    /// The account the seated key holds as the app resolved it.
    pub own: Option<u64>,
}

/// The role an op writes to, asked for a view whose own program is bound to none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleAsk {
    Vote,
    Account,
    Other,
}

/// What an op takes away, as the program it goes to answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Takes {
    /// The program marks no op, or answered that this one takes nothing away.
    Nothing,
    /// Its lines by language (`describe::Description::warning`).
    Away(describe::Description),
    /// The program marks its ops, and what it says of this one could not be read.
    Unread,
}

/// What an op's card is worded from once the target has been asked.
pub struct Read {
    /// The target's description of the op, where it gives one.
    pub description: Option<describe::Description>,
    /// The described fields an earlier step of a bulk fills in, each with that step's index.
    pub filled: Vec<(usize, u32)>,
    pub takes: Takes,
    /// The keys of the person's account, for an op that removes one of them ([`Signing::removes`]).
    pub keys: Vec<identity::Key>,
    /// This device's key.
    pub signer: Vec<u8>,
}

/// What a card speaks of that the network's programs have names for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spoken {
    pub accounts: BTreeSet<u64>,
    /// The paths of the items each program keeps.
    pub items: BTreeMap<String, BTreeSet<Vec<String>>>,
}

impl Spoken {
    pub fn of<'a>(reads: impl IntoIterator<Item = &'a Read>) -> Self {
        let mut spoken = Self::default();
        for read in reads {
            let taken = match &read.takes {
                Takes::Away(away) => away.fields.as_slice(),
                Takes::Nothing | Takes::Unread => &[],
            };
            let described = read.description.iter().flat_map(|said| &said.fields);
            for field in described.chain(taken) {
                spoken.add(&field.value);
            }
        }
        spoken
    }

    fn add(&mut self, value: &describe::Value) {
        use describe::Value;
        match value {
            Value::Account(number) => {
                self.accounts.insert(*number);
            }
            Value::Item { program, path, .. } => {
                let kept = self.items.entry(program.clone()).or_default();
                kept.insert(path.clone());
            }
            Value::List(values) => values.iter().for_each(|value| self.add(value)),
            _ => {}
        }
    }
}

/// What the network's programs call what a card speaks of: identity its accounts, and the program that keeps an item
/// that item.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub accounts: BTreeMap<u64, String>,
    pub items: BTreeMap<String, BTreeMap<Vec<String>, String>>,
}

impl Names {
    fn of(&self, account: u64) -> String {
        named(self.accounts.get(&account)).unwrap_or_else(|| format!("#{account}"))
    }

    fn of_item(&self, program: &str, path: &[String]) -> Option<String> {
        named(self.items.get(program).and_then(|items| items.get(path)))
    }
}

/// A name as a card shows it, and none where nobody could read it.
fn named(name: Option<&String>) -> Option<String> {
    name.map(|name| clip(name))
        .filter(|name| !name.trim().is_empty())
}

/// The program that fills a network's identity role.
fn identity_of(roles: Option<&abi::Roles>) -> &str {
    roles
        .and_then(|roles| roles.bound(abi::role::IDENTITY).ok())
        .map_or(identity::PROGRAM, String::as_str)
}

impl Signing {
    /// The role card's ask: an op to a role's program from a view whose program is bound to none.
    /// The view's own device entry asks none, nor does a block; hearing someone again does.
    pub fn role(&self) -> Option<RoleAsk> {
        let roles = self.roles.as_ref()?;
        if bound(&self.program, Some(roles)) {
            return None;
        }
        let (role, _) = roles.iter().find(|(_, bound)| **bound == self.target)?;
        if self.keeps_its_own_device() {
            return None;
        }
        if self.blocks_someone() {
            return None;
        }
        Some(match role {
            abi::role::VALIDATORS => RoleAsk::Vote,
            abi::role::IDENTITY => RoleAsk::Account,
            _ => RoleAsk::Other,
        })
    }

    /// The key an op takes off the person's own account.
    pub fn removes(&self) -> Option<Vec<u8>> {
        match self.identity_op()? {
            identity::Op::RemoveKey { account, key } if self.own == Some(account) => Some(key),
            _ => None,
        }
    }

    /// The identity program of its network.
    pub fn identity(&self) -> &str {
        identity_of(self.roles.as_ref())
    }

    pub fn words(&self, role: Option<RoleAsk>, read: &Read, names: &Names) -> Both<Card> {
        Both::each(|t| self.said(t, role, read, names))
    }

    fn said(&self, t: Tongue, role: Option<RoleAsk>, read: &Read, names: &Names) -> Card {
        self.loss(t, read, names)
            .unwrap_or_else(|| self.asked(t, role, read, names))
    }

    /// What the op takes away, where it can be told in words.
    fn loss(&self, t: Tongue, read: &Read, names: &Names) -> Option<Card> {
        if let Some(removed) = Removed::of(self, read) {
            return Some(removed.said(t, self, names));
        }
        let (head, body) = taken(&read.takes, t, names)?;
        let asked = (self.program != self.target).then(|| asked_by(t, &self.program));
        Some(Card {
            head,
            body,
            source: Some(source(t, &self.program, &self.target)),
            facts: asked.into_iter().chain([self.signs(t, names)]).collect(),
            refuse: None,
            verb: approve(t),
            danger: true,
        })
    }

    /// The op by its target's description, since nothing says what it takes away.
    fn asked(&self, t: Tongue, role: Option<RoleAsk>, read: &Read, names: &Names) -> Card {
        let program = identifier(t.says("Program", "프로그램"), self.target.clone());
        let operation = operation(t, read, self.body.len(), names);
        let mut facts = vec![
            fact(t.says("Operation", "작업"), Words::joined(operation, "\n")),
            program,
        ];
        let danger = read.takes != Takes::Nothing;
        if danger {
            facts.push(asked_by(t, &self.program));
        }
        facts.push(self.signs(t, names));
        Card {
            head: match danger {
                true => t.says(
                    "The app could not read what this takes away",
                    "이 작업이 무엇을 없애는지 앱이 읽지 못했습니다",
                ),
                false => self.asks(t, role),
            },
            body: meant(t),
            source: None,
            facts,
            refuse: None,
            verb: approve(t),
            danger,
        }
    }

    /// What an op that takes nothing away is asked as.
    fn asks(&self, t: Tongue, role: Option<RoleAsk>) -> Words {
        let (program, target) = (&self.program, &self.target);
        match role {
            Some(RoleAsk::Vote) => t.says(
                format!("{program} asks to act on this network's votes as you"),
                format!("{program} 프로그램이 내 이름으로 네트워크 투표를 다루려고 합니다"),
            ),
            Some(RoleAsk::Account) => t.says(
                format!("{program} asks to change your account"),
                format!("{program} 프로그램이 내 계정을 바꾸려고 합니다"),
            ),
            Some(RoleAsk::Other) | None => t.says(
                format!("{program} asks to act in {target} as you"),
                format!("{program} 프로그램이 내 이름으로 {target}에 작업하려고 합니다"),
            ),
        }
    }

    fn signs(&self, t: Tongue, names: &Names) -> Fact {
        let signer = match self.own {
            Some(own) => Words::as_is(names.of(own)),
            None => t.says("this device", "이 기기"),
        };
        fact(t.says("Signs as", "서명"), signer)
    }

    fn identity_op(&self) -> Option<identity::Op> {
        match self.target == self.identity() {
            true => abi::decode(&self.body).ok(),
            false => None,
        }
    }

    fn blocks_someone(&self) -> bool {
        matches!(
            self.identity_op(),
            Some(identity::Op::Block { blocked: true, .. })
        )
    }

    /// Identity's ops on the view's own device entry, device group, shared secret and recovery seals, which it sends
    /// with no press: no role card, and none for an identity that ships no warning module.
    pub fn keeps_its_own_device(&self) -> bool {
        use identity::Op;
        let entry = match self.identity_op() {
            Some(
                Op::PublishDeviceEntry { program, .. }
                | Op::FoundDeviceGroup { program, .. }
                | Op::CommitDeviceGroup { program, .. }
                | Op::PublishDeviceKeyPackages { program, .. }
                | Op::SetAccountMlsKey { program, .. }
                | Op::ShareSecret { program, .. }
                | Op::SealToRecoveryKey { program, .. }
                | Op::RetireDeviceEntry { program },
            ) => Some(program),
            _ => None,
        };
        entry.as_deref() == Some(self.program.as_str())
    }
}

fn approve(t: Tongue) -> Words {
    t.says("Approve", "승인")
}

fn meant(t: Tongue) -> Words {
    t.says(
        "Approve only if you meant to.",
        "의도한 일일 때만 승인하세요.",
    )
}

/// Whose words a warning is, and that the same program asks where it does.
fn source(t: Tongue, program: &str, target: &str) -> Words {
    match program == target {
        true => t.says(
            format!("Asked and described by the program {target}"),
            format!("{target} 프로그램이 요청하고 설명한 내용입니다"),
        ),
        false => t.says(
            format!("In the words of the program {target}"),
            format!("{target} 프로그램의 설명입니다"),
        ),
    }
}

fn asked_by(t: Tongue, program: &str) -> Fact {
    identifier(t.says("Asked by", "요청한 프로그램"), program.to_owned())
}

/// The target's own lines for what the op takes away, in the card's language where it says them in that. `None` where
/// it says nothing a person could read.
fn taken(takes: &Takes, t: Tongue, names: &Names) -> Option<(Words, Words)> {
    use describe::Value;
    let Takes::Away(away) = takes else {
        return None;
    };
    let said = |language: &str| away.fields.iter().find(|field| field.label == language);
    let Value::List(lines) = &said(t.tag()).or_else(|| said("en"))?.value else {
        return None;
    };
    let shown = |part: &Value| clip(&value(part, t, names));
    let mut lines = lines.iter().map(|line| match line {
        Value::List(parts) => parts.iter().map(shown).collect::<String>(),
        other => shown(other),
    });
    let head = lines.next().filter(|head| !head.trim().is_empty())?;
    let follows = lines.collect::<Vec<_>>().join(" ");
    Some((Words::as_is(head), Words::as_is(follows)))
}

/// The op in its target's own description: a line for its title, then one for each field. Its size where it describes
/// nothing (no module, bytes it cannot read, the node not reached). The op is the view's: every title, label and value
/// is [`clip`]ped.
fn operation(t: Tongue, read: &Read, len: usize, names: &Names) -> Vec<Words> {
    let Some(described) = &read.description else {
        return vec![t.says(
            format!("{len} bytes the app cannot read"),
            format!("앱이 읽을 수 없는 {len}바이트"),
        )];
    };
    let filled: BTreeMap<usize, u32> = read.filled.iter().copied().collect();
    let fields = described.fields.iter().enumerate().map(|(at, field)| {
        let shown = match filled.get(&at) {
            Some(step) => t.says(
                format!("the result of step {}", step + 1),
                format!("{}단계의 결과", step + 1),
            ),
            None => Words::as_is(clip(&value(&field.value, t, names))),
        };
        Words::joined([Words::as_is(clip(&field.label)), shown], ": ")
    });
    std::iter::once(Words::as_is(clip(&described.title)))
        .chain(fields)
        .collect()
}

/// A key leaving the person's own account, as the account holds it.
struct Removed {
    label: String,
    added_at: u64,
    fingerprint: String,
    standing: Standing,
}

/// What removing it does here.
enum Standing {
    Goes,
    SignsThisDeviceOut,
    /// It is older than this device's key: the op records this device's agreement.
    WaitsForDevices(usize),
}

impl Removed {
    fn of(signing: &Signing, read: &Read) -> Option<Self> {
        let key = signing.removes()?;
        let held = |wanted: &[u8]| read.keys.iter().find(|held| held.key == wanted);
        let (removed, remover) = (held(&key)?, held(&read.signer)?);
        let agreeing = identity::agreements_needed_to_remove_a_senior_key(read.keys.len());
        let standing = match removed.added_at.cmp(&remover.added_at) {
            _ if removed.key == remover.key => Standing::SignsThisDeviceOut,
            std::cmp::Ordering::Less if agreeing > 1 => Standing::WaitsForDevices(agreeing),
            _ => Standing::Goes,
        };
        let label = removed.label.as_deref().map(clip);
        Some(Self {
            label: label.unwrap_or_else(|| design::short_hex(&abi::hex(&removed.key))),
            added_at: removed.added_at,
            fingerprint: noded_client::join::fingerprint(&removed.key),
            standing,
        })
    }

    fn said(self, t: Tongue, signing: &Signing, names: &Names) -> Card {
        let label = &self.label;
        let remove = t.says("Remove", "제거");
        let (head, body, verb) = match self.standing {
            Standing::Goes => (
                t.says(
                    format!("The key {label} leaves your account"),
                    format!("내 계정에서 {label} 키가 빠집니다"),
                ),
                t.says(
                    "It can no longer sign as you.",
                    "이제 그 키로는 내 이름으로 서명할 수 없습니다.",
                ),
                remove,
            ),
            Standing::SignsThisDeviceOut => (
                t.says(
                    "This device's key leaves your account",
                    "내 계정에서 이 기기의 키가 빠집니다",
                ),
                t.says(
                    "This device is signed out.",
                    "이 기기는 로그아웃됩니다.",
                ),
                remove,
            ),
            Standing::WaitsForDevices(needed) => (
                t.says(
                    format!("This device agrees to remove the key {label}"),
                    format!("이 기기가 {label} 키를 빼는 데 동의합니다"),
                ),
                t.says(
                    format!(
                        "It leaves your account once {needed} of your devices agree: now, if another already has."
                    ),
                    format!(
                        "내 기기 {needed}대가 동의하면 계정에서 빠집니다. 다른 기기가 이미 동의했다면 지금 빠집니다."
                    ),
                ),
                t.says("Agree", "동의"),
            ),
        };
        Card {
            head,
            body,
            source: None,
            facts: vec![
                identifier(t.says("Key", "키"), self.fingerprint),
                fact(t.says("Added", "추가한 날"), date(t, self.added_at)),
                asked_by(t, &signing.program),
                signing.signs(t, names),
            ],
            refuse: None,
            verb,
            danger: true,
        }
    }
}

/// One step of an `op.bulk`.
pub struct Step<'a> {
    pub signing: &'a Signing,
    pub role: Option<RoleAsk>,
    pub read: &'a Read,
}

/// The camera, the microphone or both, asked for the first time by a view its network sends.
pub fn devices(view: &Grantee, devices: &BTreeSet<Device>) -> Both<Card> {
    let (screen, network) = (view.screen(), view.network());
    Both::each(|t| {
        let named = names_of(devices, t);
        Card {
            head: t.says(
                format!("Let {screen} use your {named}?"),
                format!("{screen} 화면이 {named}를 쓰도록 허용할까요?"),
            ),
            body: t.says(
                format!(
                    "{screen} is a screen {network} sends to this device. Allow it once and it can use the {named} whenever you call or record there. You can remove it in Settings."
                ),
                format!(
                    "{screen}은(는) {network}에서 이 기기로 보낸 화면입니다. 한 번 허용하면 통화하거나 녹음할 때 {named}를 쓸 수 있습니다. 설정에서 취소할 수 있습니다."
                ),
            ),
            source: None,
            facts: vec![identifier(t.says("Program", "프로그램"), view.program.clone())],
            refuse: Some(t.says("Don't allow", "허용 안 함")),
            verb: t.says("Allow", "허용"),
            danger: false,
        }
    })
}

/// The devices in one phrase, as a sentence names them.
pub fn names_of(devices: &BTreeSet<Device>, t: Tongue) -> String {
    let words: Vec<&str> = devices.iter().map(|device| *device.said().of(t)).collect();
    words.join(match t {
        Tongue::English => " and ",
        Tongue::Korean => "와 ",
    })
}

/// Every step on one card: what any of them takes away first, then all of them in order.
pub fn bulk(first: &Signing, steps: &[Step], names: &Names) -> Both<Card> {
    Both::each(|t| together(t, first, steps, names))
}

fn together(t: Tongue, first: &Signing, steps: &[Step], names: &Names) -> Card {
    let told: Vec<(Card, bool)> = (steps.iter())
        .map(|step| match step.signing.loss(t, step.read, names) {
            Some(loss) => (loss, true),
            None => (step.signing.asked(t, step.role, step.read, names), false),
        })
        .collect();
    let danger = told.iter().any(|(card, _)| card.danger);
    let shown = || (told.iter().map(|(card, _)| card)).filter(|card| card.danger == danger);
    let mut follows = each_once(shown().map(|card| &card.body));
    let lands = t.says(
        "They land together, or none of them does.",
        "작업들은 함께 적용되고, 하나라도 거절되면 모두 적용되지 않습니다.",
    );
    let apart = follows.len() != 1;
    if apart {
        follows.clear();
    }
    follows.push(lands);
    let mut facts: Vec<Fact> = (steps.iter().zip(&told).enumerate())
        .map(|(at, (step, (card, loss)))| {
            let what = match (loss, apart) {
                (true, true) => Words::joined([card.head.clone(), card.body.clone()], ". "),
                (true, false) => card.head.clone(),
                (false, _) => {
                    let operation = operation(t, step.read, step.signing.body.len(), names);
                    Words::joined(operation, " · ")
                }
            };
            let label = t.says(format!("Step {}", at + 1), format!("{}단계", at + 1));
            let target = Words::as_is(format!("({})", step.signing.target));
            fact(label, Words::joined([what, target], " "))
        })
        .collect();
    let (program, count) = (&first.program, steps.len());
    let head = match danger {
        true => Words::joined(each_once(shown().map(|card| &card.head)), "\n"),
        false => t.says(
            format!("{program} asks to run {count} operations together"),
            format!("{program} 프로그램이 작업 {count}개를 함께 실행하려고 합니다"),
        ),
    };
    let sources = each_once(shown().filter_map(|card| card.source.as_ref()));
    let own = source(t, program, program);
    if danger && !sources.contains(&own) {
        facts.push(asked_by(t, program));
    }
    facts.push(first.signs(t, names));
    Card {
        head,
        body: Words::joined(follows, " "),
        source: (!sources.is_empty()).then(|| Words::joined(sources, "\n")),
        facts,
        refuse: None,
        verb: approve(t),
        danger,
    }
}

fn each_once<'a>(said: impl Iterator<Item = &'a Words>) -> Vec<Words> {
    let mut once: Vec<Words> = Vec::new();
    for said in said {
        if !said.is_empty() && !once.contains(said) {
            once.push(said.clone());
        }
    }
    once
}

/// Where the result of step `from` goes in `shown`, a step's description: the one field that
/// differs between the step described with the fill all 0x00 (`low`) and all 0xFF (`high`).
pub fn filled_field(
    shown: &describe::Description,
    low: Option<&describe::Description>,
    high: Option<&describe::Description>,
    from: u32,
) -> Result<usize, String> {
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
    let mut differing =
        (0..low.fields.len()).filter(|&at| low.fields[at].value != high.fields[at].value);
    match (differing.next(), differing.next()) {
        (Some(field), None) => Ok(field),
        _ => Err(unplaced()),
    }
}

/// `op.allow`: the ops of one view to one role's program, for as long as its window is open. `None` where such an op
/// asks nothing anyway; refused where each is asked by itself.
pub fn allowing(
    program: &str,
    roles: Option<&abi::Roles>,
    target: &str,
) -> Result<Option<Both<Card>>, String> {
    let unbound = !bound(program, roles);
    let Some(roles) = roles.filter(|_| unbound) else {
        return Ok(None);
    };
    if !roles.iter().any(|(_, bound)| *bound == target) {
        return Ok(None);
    }
    let identity = identity_of(Some(roles));
    let validators = roles.bound(abi::role::VALIDATORS).ok().map(String::as_str);
    if [Some(identity), validators].contains(&Some(target)) {
        return Err(format!("{target}'s ops are confirmed one by one"));
    }
    Ok(Some(Both::each(|t| Card {
        head: t.says(
            format!("{program} asks to act in {target} as you without asking each time"),
            format!("{program} 프로그램이 매번 묻지 않고 내 이름으로 {target}에 작업하려고 합니다"),
        ),
        body: t.says(
            format!("Until its window closes. {}", meant(t)),
            format!("창을 닫을 때까지 이어집니다. {}", meant(t)),
        ),
        source: None,
        facts: Vec::new(),
        refuse: None,
        verb: approve(t),
        danger: false,
    })))
}

/// A session outside the app asks to work it; the right's `name`, and `what` it lets the session do.
pub fn outside_grant(
    session: &str,
    (name, what): (Both<&'static str>, Both<&'static str>),
) -> Both<Card> {
    let session = clip(session);
    Both::each(|t| Card {
        head: t.says(
            format!("{session} asks to work this app's windows"),
            format!("{session}에서 이 앱의 창을 조작하려고 합니다"),
        ),
        body: t.says(
            "Until you revoke it in Settings → Outside sessions.",
            "설정 → 외부 세션에서 취소할 때까지 이어집니다.",
        ),
        source: None,
        facts: vec![fact(name.said(t), what.said(t))],
        refuse: None,
        verb: t.says("Allow", "허용"),
        danger: false,
    })
}

const MAX_VALUE: usize = 160;

const BREAKS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

/// On one line, a space where a line broke: two sentences on two lines never run into one word.
fn clip(text: &str) -> String {
    let lines: Vec<&str> = (text.split(BREAKS))
        .filter(|line| !line.is_empty())
        .collect();
    let text: String = (lines.join(" ").chars())
        .filter(super::super::kernel::plain)
        .collect();
    match text.char_indices().nth(MAX_VALUE) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

fn value(shown: &describe::Value, t: Tongue, names: &Names) -> String {
    use describe::Value;
    let short = |bytes: &[u8]| design::short_hex(&abi::hex(bytes));
    let sized = |len: &u64| {
        t.says(format!("{len} bytes"), format!("{len}바이트"))
            .to_string()
    };
    match shown {
        Value::Text(text) | Value::Program(text) => text.clone(),
        Value::Account(number) => names.of(*number),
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
        Value::Time(millis) => date(t, *millis).into(),
        Value::Bytes { len: 0, .. } => sized(&0),
        Value::Bytes {
            len: 1..=32,
            preview,
        } => short(preview),
        Value::Bytes { len, preview } => format!("{} · {}", sized(len), short(preview)),
        Value::List(items) => (items.iter())
            .map(|item| value(item, t, names))
            .collect::<Vec<_>>()
            .join(", "),
        Value::Op { op, .. } => value(&Value::bytes(op), t, names),
        Value::Item {
            program,
            path,
            said,
        } => names.of_item(program, path).unwrap_or_else(|| said.clone()),
    }
}

fn date(t: Tongue, millis: u64) -> Words {
    let seconds = millis / 1000;
    let of_day = seconds % 86_400;
    let (hour, minute) = (of_day / 3_600, of_day % 3_600 / 60);
    let day = super::super::day(seconds, t);
    t.says(
        format!("{day}, {hour:02}:{minute:02} UTC"),
        format!("{day} {hour:02}:{minute:02} UTC"),
    )
}

#[cfg(test)]
mod tests;
