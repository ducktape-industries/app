//! What a consent card says, in the order every device shows it: what a yes does, what follows from it, whose words
//! those are, the facts, the verb. An op is told in the words of the program it goes to: what it takes away first
//! (`describe::WARNING_SECTION`), else what it changes, as that program says it now (the `confirming` trait), else by
//! that program's description of it, each field a row. What tells a right request from a wrong one stands on the card's
//! face; the ids, hashes and sizes behind it fold ([`Card::exact`]). The app reads identity's ops itself in three
//! places. Two need what no pure module sees, the account and the asking view: to name a key leaving the person's own
//! account, and to leave a view's own device entry unasked. The third reads the op alone: a block asks no role card,
//! since it takes nothing from anyone, the view asks before it, and Settings undoes it.
use std::collections::{BTreeMap, BTreeSet};

use super::is_in_office;
use crate::backend::guard::{self, By};
use crate::contract::CheckWay;
use crate::locale::{InEach, Phrase, Tongue, Words};
use crate::runtime::devices::{Device, Grantee};
use crate::runtime::kernel;
use confirming_trait::Said;

/// A card in one language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// What a yes does.
    pub head: Words,
    /// What follows from it.
    pub body: Words,
    /// Whose words the two are, where they are neither the app's nor those of a program in an office, which the network
    /// seated to say them.
    pub source: Option<Words>,
    pub facts: Vec<Fact>,
    /// What stands behind those facts and nobody reads by eye, folded until the person opens it: the op in full and the
    /// ids of the programs it goes between.
    pub exact: Vec<Fact>,
    /// The no beside the verb, where it is more than Cancel.
    pub refuse: Option<Words>,
    pub verb: Words,
    /// It takes something away, or nobody could tell that it does not.
    pub danger: bool,
    /// What the person picks from in place of the verb, each a row.
    pub ways: Vec<Way>,
}

/// A way to go on, one of several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub icon: &'static str,
    pub name: Words,
    pub about: Option<Words>,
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
    /// What that program was called before: its devices' groups stay under the name they began by.
    pub formerly: Vec<String>,
    /// The network's offices, `None` until the node's programs role answered them.
    pub offices: Option<abi::Roles>,
    pub target: String,
    pub body: Vec<u8>,
    /// The account the seated key holds as the app resolved it.
    pub own: Option<u64>,
}

/// The office an op goes to, asked for a view whose own program is in none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleAsk {
    Network,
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
    /// What the target says it changes, in each language it has words for it in. Empty where it has none.
    pub words: Vec<Said>,
    /// The target's description of the op, where it gives one.
    pub description: Option<describe::Description>,
    /// The described fields an earlier step of a bulk fills in, each with that step's index.
    pub filled: Vec<(usize, u32)>,
    pub takes: Takes,
    /// What signs it after the yes.
    pub by: By,
    pub account: Held,
}

impl Read {
    /// What the op changes, in one line a person can read: by its target's words in `t`, else by its description.
    pub fn title(&self, t: Tongue) -> Option<String> {
        let worded = self.worded(t).map(|words| &words.title);
        let title = worded.or(self.description.as_ref().map(|described| &described.title));
        title
            .map(|title| clip(title))
            .filter(|title| !title.trim().is_empty())
    }

    /// The target's own words in `t`, or in English where it has none in that. `None` where it has none a person could
    /// read.
    fn worded(&self, t: Tongue) -> Option<&confirming_trait::Words> {
        let said = |language: &str| self.words.iter().find(|said| said.language == language);
        let words = &said(t.language()).or_else(|| said("en"))?.words;
        (!clip(&words.title).trim().is_empty()).then_some(words)
    }
}

/// The person's account, for an op that removes a key of it ([`Signing::removes`]).
#[derive(Default)]
pub struct Held {
    pub keys: Vec<identity::Key>,
    pub guards: Vec<identity::Key>,
    /// Which of them agreed to a removal, or none where the program in the identity role has no such rule.
    pub agreements: Option<Vec<identity_contract::RemovalAgreement>>,
    /// This device's key.
    pub device: Vec<u8>,
}

/// What a card speaks of that the network's programs have names for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spoken {
    pub accounts: BTreeSet<u64>,
    pub keys: BTreeSet<Vec<u8>>,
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
            Value::Key(key) => {
                self.keys.insert(key.clone());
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

/// What the network's programs call what a card speaks of: identity its accounts, the program that keeps an item that
/// item, and each app itself ([`super::called`]).
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub accounts: BTreeMap<u64, String>,
    pub computers: BTreeMap<Vec<u8>, String>,
    pub items: BTreeMap<String, BTreeMap<Vec<String>, String>>,
    pub apps: BTreeMap<String, InEach<Words>>,
}

impl Names {
    pub fn of(&self, account: u64) -> String {
        named(self.accounts.get(&account)).unwrap_or_else(|| format!("#{account}"))
    }

    fn of_item(&self, program: &str, path: &[String]) -> Option<String> {
        named(self.items.get(program).and_then(|items| items.get(path)))
    }

    fn of_app(&self, program: &str, t: Tongue) -> Words {
        let called = self.apps.get(program).map(|called| called.said(t).clone());
        called.unwrap_or_else(|| Words::as_is(program.to_owned()))
    }
}

/// A name as a card shows it, and none where nobody could read it.
fn named(name: Option<&String>) -> Option<String> {
    name.map(|name| clip(name))
        .filter(|name| !name.trim().is_empty())
}

/// The program that fills a network's identity role.
pub fn identity_of(offices: Option<&abi::Roles>) -> &str {
    offices
        .and_then(|offices| offices.bound(abi::role::IDENTITY).ok())
        .map_or(identity_contract::PROGRAM, String::as_str)
}

impl Signing {
    /// The office card's ask: an op to a program in an office from a view whose own program is in none.
    /// The view's own device entry asks none, nor does a block; hearing someone again does.
    pub fn role(&self) -> Option<RoleAsk> {
        let offices = self.offices.as_ref()?;
        if is_in_office(&self.program, Some(offices)) {
            return None;
        }
        let (role, _) = (offices.iter()).find(|(_, filled_by)| **filled_by == self.target)?;
        if self.keeps_its_own_device() {
            return None;
        }
        if self.blocks_someone() {
            return None;
        }
        Some(match role {
            abi::role::VALIDATORS => RoleAsk::Network,
            abi::role::IDENTITY => RoleAsk::Account,
            _ => RoleAsk::Other,
        })
    }

    /// The key an op takes off the person's own account.
    pub fn removes(&self) -> Option<Vec<u8>> {
        match self.identity_op::<identity::Op>()? {
            identity::Op::RemoveKey { account, key } if self.own == Some(account) => Some(key),
            _ => None,
        }
    }

    /// Whether it changes which keys speak for an account, those that check its person among them.
    pub fn changes_keys(&self) -> bool {
        use identity_contract::Op;
        matches!(
            self.identity_op::<Op>(),
            Some(
                Op::AddKey { .. }
                    | Op::AddKeyInvited { .. }
                    | Op::RemoveKey { .. }
                    | Op::AddGuard { .. }
                    | Op::SetGuards { .. }
            )
        )
    }

    /// The identity program of its network.
    pub fn identity(&self) -> &str {
        identity_of(self.offices.as_ref())
    }

    pub fn words(&self, role: Option<RoleAsk>, read: &Read, names: &Names) -> InEach<Card> {
        InEach::made(|t| self.said(t, role, read, names))
    }

    fn said(&self, t: Tongue, role: Option<RoleAsk>, read: &Read, names: &Names) -> Card {
        self.loss(t, read, names)
            .unwrap_or_else(|| self.asked(t, role, read, names))
    }

    /// What the op takes away, where it can be told in words.
    fn loss(&self, t: Tongue, read: &Read, names: &Names) -> Option<Card> {
        if let Some(removed) = Removed::of(self, read) {
            return Some(removed.said(t, self, read, names));
        }
        let (head, follows) = taken(&read.takes, t, names)?;
        let worded = Told::worded(t, read, names).unwrap_or_default();
        let mut body = vec![follows];
        body.extend(worded.follows);
        if let By::Elsewhere(_) = read.by {
            body.push(meant(t, &read.by));
        }
        Some(Card {
            head,
            body: in_lines(body),
            source: (!is_in_office(&self.target, self.offices.as_ref()))
                .then(|| say!(t, in_words_of_app, app = names.of_app(&self.target, t))),
            facts: (worded.facts.into_iter())
                .chain(self.whose(t, names))
                .collect(),
            exact: self.exact(t, read, names),
            refuse: None,
            verb: confirm(t, &read.by),
            danger: true,
            ways: Vec::new(),
        })
    }

    /// The op by what it does, since nothing says what it takes away.
    fn asked(&self, t: Tongue, role: Option<RoleAsk>, read: &Read, names: &Names) -> Card {
        let told = self.told(t, role, read, names);
        let danger = read.takes != Takes::Nothing;
        let (head, does) = match danger {
            true => {
                let does = (read.title(t)).map(|_| fact(say!(t, operation), told.head));
                (say!(t, app_could_not_read_what), does)
            }
            false => (told.head, None),
        };
        let mut body = told.follows;
        let says_enough = !body.is_empty() && !danger && read.by == By::TheSeat;
        if !says_enough {
            body.push(meant(t, &read.by));
        }
        Card {
            head,
            body: in_lines(body),
            source: None,
            facts: (does.into_iter())
                .chain(told.facts)
                .chain(self.whose(t, names))
                .collect(),
            exact: self.exact(t, read, names),
            refuse: None,
            verb: confirm(t, &read.by),
            danger,
            ways: Vec::new(),
        }
    }

    /// What the op does, as its target says it, else as its target describes it, else that the app cannot read it.
    fn told(&self, t: Tongue, role: Option<RoleAsk>, read: &Read, names: &Names) -> Told {
        if let Some(worded) = Told::worded(t, read, names) {
            return worded;
        }
        let mut facts = match read.description {
            Some(_) => fields(t, read, names),
            None => vec![unreadable(t, self.body.len())],
        };
        facts.push(fact(say!(t, app), names.of_app(&self.target, t)));
        Told {
            head: (read.title(t)).map_or_else(|| self.asks(t, role, names), Words::as_is),
            follows: Vec::new(),
            facts,
        }
    }

    /// What an op that nothing describes is asked as.
    fn asks(&self, t: Tongue, role: Option<RoleAsk>, names: &Names) -> Words {
        let called = |program: &str| names.of_app(program, t);
        let (app, target) = (called(&self.program), called(&self.target));
        match role {
            Some(RoleAsk::Network) => say!(t, app_asks_to_change_this_network, app),
            Some(RoleAsk::Account) => say!(t, app_asks_to_change_your_account, app),
            Some(RoleAsk::Other) | None => say!(t, app_asks_to_act_in_target, app, target),
        }
    }

    /// Which app asks, and the account that would act.
    fn whose(&self, t: Tongue, names: &Names) -> [Fact; 2] {
        let account = match self.own {
            Some(own) => Words::as_is(names.of(own)),
            None => say!(t, this_device),
        };
        [
            fact(say!(t, asked_by), names.of_app(&self.program, t)),
            fact(say!(t, account), account),
        ]
    }

    /// The op as its target describes it, and the programs it goes between by their ids.
    fn exact(&self, t: Tongue, read: &Read, names: &Names) -> Vec<Fact> {
        let mut exact = self.in_full(t, read, names);
        exact.push(identifier(say!(t, asked_by), self.program.clone()));
        exact
    }

    fn in_full(&self, t: Tongue, read: &Read, names: &Names) -> Vec<Fact> {
        let mut full = match &read.description {
            Some(described) => {
                let title = Words::as_is(clip(&described.title));
                vec![fact(say!(t, operation), title)]
            }
            None => vec![unreadable(t, self.body.len())],
        };
        full.extend(fields(t, read, names));
        full.push(identifier(say!(t, sent_to), self.target.clone()));
        full
    }

    fn identity_op<Op: borsh::BorshDeserialize>(&self) -> Option<Op> {
        match self.target == self.identity() {
            true => abi::decode(&self.body).ok(),
            false => None,
        }
    }

    fn blocks_someone(&self) -> bool {
        matches!(
            self.identity_op::<identity::Op>(),
            Some(identity::Op::Block { blocked: true, .. })
        )
    }

    /// Identity's ops on the view's own device entry, device group, shared secret and recovery seals, which it sends
    /// with no press: no role card, and none for an identity that ships no warning module.
    pub fn keeps_its_own_device(&self) -> bool {
        self.devices_it_changes()
            .is_some_and(|program| self.is_own(&program))
    }

    /// Those of them that take no device out, which are signed for a program open nowhere too (`key.keep`).
    pub fn keeps_devices_together(&self) -> bool {
        use identity_contract::Op;
        let op = self.identity_op::<Op>();
        let retires = matches!(op, Some(Op::RetireDeviceEntry { .. }));
        !retires && self.keeps_its_own_device()
    }

    pub fn changes_anothers_devices(&self) -> bool {
        self.devices_it_changes()
            .is_some_and(|program| !self.is_own(&program))
    }

    fn devices_it_changes(&self) -> Option<String> {
        use identity_contract::Op;
        match self.identity_op::<Op>()? {
            Op::PublishDeviceEntry { program, .. }
            | Op::RetireDeviceEntry { program }
            | Op::FoundDeviceGroup { program, .. }
            | Op::CommitDeviceGroup { program, .. }
            | Op::PublishDeviceKeyPackages { program, .. }
            | Op::SetAccountMlsKey { program, .. }
            | Op::ShareSecret { program, .. }
            | Op::SealToRecoveryKey { program, .. } => Some(program),
            _ => None,
        }
    }

    fn is_own(&self, program: &str) -> bool {
        self.program == program || self.formerly.iter().any(|name| name == program)
    }
}

/// What an op does, as a card's face or one step's row tells it.
#[derive(Default)]
struct Told {
    /// What changes.
    head: Words,
    /// What else has to happen first, and what follows, a sentence each.
    follows: Vec<Words>,
    facts: Vec<Fact>,
}

impl Told {
    /// In the target's own words, where it has some. The op is the view's, so what they quote of it is cut ([`on_a_line`]).
    fn worded(t: Tongue, read: &Read, names: &Names) -> Option<Self> {
        let words = read.worded(t)?;
        let shown = |text: &String| Words::as_is(clip(text));
        let mut facts: Vec<Fact> = (words.facts.iter())
            .map(|said| fact(shown(&said.label), in_whole(&said.value)))
            .collect();
        if !words.is_whole {
            facts.extend(fields(t, read, names));
        }
        Some(Self {
            head: shown(&words.title),
            follows: words.follows.iter().map(shown).collect(),
            facts,
        })
    }

    /// One step among several: what it does, what follows, then its facts on one line.
    fn in_a_row(self) -> Words {
        let facts =
            (self.facts.into_iter()).map(|fact| Words::joined([fact.label, fact.value], ": "));
        let facts = Words::joined(facts, " · ");
        let follows = Words::joined(self.follows, " ");
        in_lines([self.head, follows, facts])
    }
}

/// A line each, for those that say something.
fn in_lines(said: impl IntoIterator<Item = Words>) -> Words {
    let said = said.into_iter().filter(|line| !line.is_empty());
    Words::joined(said, "\n")
}

fn confirm(t: Tongue, by: &By) -> Words {
    let guard = match by {
        By::TheSeat => return say!(t, confirm),
        By::Here(guard) => guard,
        By::Elsewhere(keys) => {
            return match guard::named_alone(&guard::asked_there(keys)) {
                Some(device) => say!(t, ask_on_device, device),
                None => say!(t, ask_on_another_device),
            };
        }
    };
    match guard.way {
        CheckWay::Face => say!(t, confirm_with_face_id),
        CheckWay::Finger => say!(t, confirm_with_touch_id),
        CheckWay::Passcode => {
            let passcode = passcode(t, &guard.device);
            say!(t, confirm_with_the_passcode, passcode)
        }
        CheckWay::Passkey => say!(t, confirm_with_a_passkey),
    }
}

/// What unlocks a `device` itself, as its maker calls it.
pub(crate) fn passcode(t: Tongue, device: &str) -> Words {
    match device {
        "Mac" => say!(t, the_password_of_a_mac),
        device => say!(t, the_passcode_of_a_device, device),
    }
}

fn meant(t: Tongue, by: &By) -> Words {
    match by {
        By::TheSeat => say!(t, confirm_only_if_you_meant),
        By::Here(guard) => match guard.way {
            CheckWay::Face | CheckWay::Finger | CheckWay::Passcode => {
                say!(t, it_checks_that_its_you)
            }
            CheckWay::Passkey => say!(t, it_takes_your_passkey_each_time),
        },
        By::Elsewhere(keys) => {
            let keys: Vec<String> = keys.iter().map(|key| clip(key)).collect();
            guard::elsewhere(&keys).said(t)
        }
    }
}

/// The target's own lines for what the op takes away, in the card's language where it says them in that. `None` where
/// it says nothing a person could read.
fn taken(takes: &Takes, t: Tongue, names: &Names) -> Option<(Words, Words)> {
    use describe::Value;
    let Takes::Away(away) = takes else {
        return None;
    };
    let said = |language: &str| away.fields.iter().find(|field| field.label == language);
    let Value::List(lines) = &said(t.language()).or_else(|| said("en"))?.value else {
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

/// The fields of the target's description of the op, a row each. The op is the view's: every label and value is
/// cut ([`on_a_line`]).
fn fields(t: Tongue, read: &Read, names: &Names) -> Vec<Fact> {
    let filled: BTreeMap<usize, u32> = read.filled.iter().copied().collect();
    let described = read
        .description
        .iter()
        .flat_map(|described| &described.fields);
    let row = |(at, field): (usize, &describe::Field)| {
        let shown = match filled.get(&at) {
            Some(step) => say!(t, result_of_step_step, step = step + 1),
            None => in_whole(&value(&field.value, t, names)),
        };
        Fact {
            mono: is_identifier(&field.value),
            ..fact(Words::as_is(clip(&field.label)), shown)
        }
    };
    described.enumerate().map(row).collect()
}

fn is_identifier(value: &describe::Value) -> bool {
    use describe::Value;
    matches!(
        value,
        Value::Program(_) | Value::Key(_) | Value::Hash(_) | Value::Bytes { .. }
    )
}

/// An op nothing describes: no module, bytes the module cannot read, or the node not reached.
fn unreadable(t: Tongue, len: usize) -> Fact {
    fact(
        say!(t, operation),
        say!(t, bytes_app_cannot_read, count = len),
    )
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
        use identity_contract::Removal;
        let key = signing.removes()?;
        let Held {
            keys,
            guards,
            agreements,
            device,
        } = &read.account;
        let removed = keys.iter().find(|held| held.key == key)?;
        let signer = match &read.by {
            By::Here(guard) => guard.key().unwrap_or_default(),
            By::TheSeat | By::Elsewhere(_) => device,
        };
        let by_agreement = (agreements.as_ref()).map(|agreements| {
            identity_contract::removal(keys, guards, agreements, signer, removed)
        });
        let standing = match by_agreement {
            _ if removed.key == *device => Standing::SignsThisDeviceOut,
            Some(Removal::Agrees { needed, .. } | Removal::Agreed { needed, .. }) => {
                Standing::WaitsForDevices(needed)
            }
            Some(Removal::Now | Removal::Kept) | None => Standing::Goes,
        };
        let label = removed.label.as_deref().map(clip);
        Some(Self {
            label: label.unwrap_or_else(|| design::short_hex(&abi::hex(&removed.key))),
            added_at: removed.added_at,
            fingerprint: noded_client::join::fingerprint(&removed.key),
            standing,
        })
    }

    fn said(self, t: Tongue, signing: &Signing, read: &Read, names: &Names) -> Card {
        let label = &self.label;
        let remove = say!(t, remove);
        let (head, body, verb) = match self.standing {
            Standing::Goes => (
                say!(t, key_label_leaves_your_account, label),
                say!(t, it_can_no_longer_sign),
                remove,
            ),
            Standing::SignsThisDeviceOut => (
                say!(t, this_devices_key_leaves_your),
                say!(t, this_device_will_be_signed),
                remove,
            ),
            Standing::WaitsForDevices(needed) => (
                say!(t, this_device_agrees_to_remove, label),
                say!(t, it_leaves_your_account_once, needed),
                say!(t, agree),
            ),
        };
        let by = &read.by;
        let (body, verb) = match by {
            By::TheSeat => (body, verb),
            By::Here(_) => (body, confirm(t, by)),
            By::Elsewhere(_) => (in_lines([body, meant(t, by)]), confirm(t, by)),
        };
        let key = [
            identifier(say!(t, fingerprint), self.fingerprint),
            fact(say!(t, added), date(t, self.added_at)),
        ];
        Card {
            head,
            body,
            source: None,
            facts: key.into_iter().chain(signing.whose(t, names)).collect(),
            exact: signing.exact(t, read, names),
            refuse: None,
            verb,
            danger: true,
            ways: Vec::new(),
        }
    }
}

/// One step of an `op.bulk`.
pub struct Step<'a> {
    pub signing: &'a Signing,
    pub role: Option<RoleAsk>,
    pub read: &'a Read,
    /// The act it is a step of, of those on the card.
    pub act: usize,
}

/// The camera, the microphone or both, asked for the first time by a view its network sends.
pub fn devices(view: &Grantee, devices: &BTreeSet<Device>) -> InEach<Card> {
    let (screen, network) = (view.screen(), view.network());
    InEach::made(|t| {
        let named = names_of(devices, t);
        Card {
            head: say!(t, let_screen_use_your_named, screen, named),
            body: say!(t, screen_is_screen_network_sends, screen, network, named),
            source: None,
            facts: vec![identifier(say!(t, program), view.program.clone())],
            exact: Vec::new(),
            refuse: Some(say!(t, dont_allow)),
            verb: say!(t, allow),
            danger: false,
            ways: Vec::new(),
        }
    })
}

pub fn for_site(
    view: &Grantee,
    site: &str,
    uses: &InEach<Words>,
    shows_the_screen: bool,
) -> InEach<Card> {
    let (screen, network) = (view.screen(), view.network());
    InEach::made(|t| Card {
        head: say!(
            t,
            let_site_use_your_named,
            site = in_whole(site),
            named = uses.said(t)
        ),
        body: match shows_the_screen {
            true => say!(t, page_would_see_your_screen, screen, network),
            false => say!(t, page_is_open_in_screen, screen, network),
        },
        facts: vec![
            identifier(say!(t, program), view.program.clone()),
            identifier(say!(t, network), network.to_owned()),
        ],
        refuse: Some(say!(t, dont_allow)),
        verb: say!(t, allow),
        ..Card::default()
    })
}

pub fn for_document(
    view: &Grantee,
    address: &str,
    uses: &InEach<Words>,
    shows_the_screen: bool,
) -> InEach<Card> {
    let (screen, network) = (view.screen(), view.network());
    let mut card = for_document_in_no_view(address, uses);
    card.change(|t, card| {
        card.body = match shows_the_screen {
            true => say!(t, page_would_see_your_screen, screen, network),
            false => say!(t, yes_is_for_this_page_alone, screen, network),
        };
        card.facts.extend([
            identifier(say!(t, program), view.program.clone()),
            identifier(say!(t, network), network.to_owned()),
        ]);
    });
    card
}

pub fn for_document_in_no_view(address: &str, uses: &InEach<Words>) -> InEach<Card> {
    let page = on_a_line(&spelled(address), MAX_VALUE);
    InEach::made(|t| Card {
        head: say!(t, let_this_page_use_your_named, named = uses.said(t)),
        body: say!(t, yes_ends_with_this_page),
        facts: vec![identifier(say!(t, page), page.clone())],
        refuse: Some(say!(t, dont_allow)),
        verb: say!(t, allow),
        ..Card::default()
    })
}

fn spelled(address: &str) -> String {
    let address = address.split(['?', '#']).next().unwrap_or(address);
    let Ok(link) = ducklink::Link::parse(address.trim_end_matches('/')) else {
        return address.to_owned();
    };
    let program = match link.program.contains('/') {
        true => format!("@{}", link.program),
        false => link.program,
    };
    let (network, path) = (link.chain.authority(), link.tail.join("/"));
    format!("duck://{network}/{program}/{path}")
}

pub fn sharing(view: &Grantee, sound: bool) -> InEach<Card> {
    InEach::made(|t| {
        let (head, body) = match sound {
            true => (
                say!(t, share_your_entire_screen_and_sound),
                say!(t, program_can_share_everything_and_sound),
            ),
            false => (
                say!(t, share_your_entire_screen),
                say!(t, program_can_share_everything),
            ),
        };
        Card {
            head,
            body,
            facts: vec![
                identifier(say!(t, program), view.program.clone()),
                identifier(say!(t, network), view.network().to_owned()),
            ],
            verb: say!(t, share_screen),
            ..Card::default()
        }
    })
}

pub fn inviting(program: &str, network: &str, validator: &[u8; 32], days: u64) -> InEach<Card> {
    InEach::made(|t| Card {
        head: say!(t, sign_an_invite_for_a_full_node),
        body: say!(t, program_gets_a_signed_invite),
        facts: vec![
            identifier(say!(t, program), program.to_owned()),
            identifier(say!(t, network), network.to_owned()),
            identifier(say!(t, validator), noded_client::hex::hex_encode(validator)),
            fact(say!(t, valid_for), say!(t, count_days, count = days)),
        ],
        verb: say!(t, sign_invite),
        ..Card::default()
    })
}

pub fn opening(asking: &str, kept_by: &str, what: &str) -> InEach<Card> {
    let name = crate::runtime::name_as_read;
    let (program, keeper, what) = (name(asking), name(kept_by), clip(what));
    InEach::made(|t| {
        let head = match what.trim().is_empty() {
            true => say!(t, program_wants_to_open_something, program, keeper),
            false => say!(t, program_wants_to_open, program, what),
        };
        Card {
            head,
            body: say!(t, program_gets_what_is_in_it, program),
            source: None,
            facts: vec![identifier(say!(t, program), asking.to_owned())],
            exact: Vec::new(),
            refuse: None,
            verb: say!(t, open),
            danger: false,
            ways: Vec::new(),
        }
    })
}

/// The devices in one phrase, as a sentence names them.
pub fn names_of(devices: &BTreeSet<Device>, t: Tongue) -> Words {
    let named = devices.iter().map(|device| device.said().said(t));
    let together = |one: Words, other: Words| say!(t, one_and_other, one, other);
    named.reduce(together).unwrap_or_default()
}

/// Every step of every act on one card: what any of them takes away first, then all of them in order. The steps of an
/// act land together or not at all, which is what a person takes one press for, so only several acts say how they land.
/// What signs them is `by`. A step alone is asked as its op is.
pub fn bulk(first: &Signing, steps: &[Step], by: &By, names: &Names) -> InEach<Card> {
    InEach::made(|t| match steps {
        [alone] => alone.signing.said(t, alone.role, alone.read, names),
        _ => together(t, first, steps, by, names),
    })
}

fn together(t: Tongue, first: &Signing, steps: &[Step], by: &By, names: &Names) -> Card {
    let acts = steps.last().map_or(0, |step| step.act + 1);
    let is_one_act = acts <= 1;
    let lost: Vec<Option<Card>> = (steps.iter())
        .map(|step| step.signing.loss(t, step.read, names))
        .collect();
    let warned = |(step, lost): (&Step, &Option<Card>)| match (lost, &step.read.takes) {
        (Some(lost), _) => Some(lost.clone()),
        (None, Takes::Nothing) => None,
        (None, _) => Some(step.signing.asked(t, step.role, step.read, names)),
    };
    let warned: Vec<Card> = steps.iter().zip(&lost).filter_map(warned).collect();
    let danger = !warned.is_empty();
    let mut body = each_once(warned.iter().map(|card| &card.body));
    let apart = body.len() > 1;
    if apart {
        body.clear();
    }
    let asks_who_is_there = !danger && (is_one_act || *by != By::TheSeat);
    if asks_who_is_there {
        body.push(meant(t, by));
    }
    if !is_one_act {
        body.push(say!(t, each_goes_by_itself));
    }
    let does = |(step, lost): (&Step, &Option<Card>)| {
        let told = match lost {
            Some(card) => Told {
                head: card.head.clone(),
                follows: apart.then(|| card.body.clone()).into_iter().collect(),
                facts: Told::worded(t, step.read, names).unwrap_or_default().facts,
            },
            None => step.signing.told(t, step.role, step.read, names),
        };
        told.in_a_row()
    };
    let does: Vec<Words> = steps.iter().zip(&lost).map(does).collect();
    let in_full = |step: &Step| {
        let full = step.signing.in_full(t, step.read, names).into_iter();
        in_lines(full.map(|fact| Words::joined([fact.label, fact.value], ": ")))
    };
    let mut exact = rows(t, steps, &steps.iter().map(in_full).collect::<Vec<_>>());
    exact.push(identifier(say!(t, asked_by), first.program.clone()));
    let app = names.of_app(&first.program, t);
    let head = match (danger, is_one_act) {
        (true, _) => in_lines(each_once(warned.iter().map(|card| &card.head))),
        (false, true) => say!(t, app_does_count_things_at_once, app, count = steps.len()),
        (false, false) => say!(t, app_does_count_things_each, app, count = acts),
    };
    let sources = each_once(warned.iter().filter_map(|card| card.source.as_ref()));
    let mut facts: Vec<Fact> = match told_above(t, steps, &lost, names) {
        Some(told) => (does.into_iter().enumerate())
            .filter(|(at, _)| *at != told)
            .map(|(_, does)| fact(say!(t, also), does))
            .collect(),
        None => rows(t, steps, &does),
    };
    facts.extend(first.whose(t, names));
    Card {
        head,
        body: in_lines(body),
        source: (!sources.is_empty()).then(|| in_lines(sources)),
        facts,
        exact,
        refuse: None,
        verb: confirm(t, by),
        danger,
        ways: Vec::new(),
    }
}

/// The step the head and the body say whole, which the rows then leave out: the only one of a single act that takes
/// something away, with no fact of its own. None where a step holds what an earlier one makes, since it names that one by
/// its number.
fn told_above(t: Tongue, steps: &[Step], lost: &[Option<Card>], names: &Names) -> Option<usize> {
    let told = lost.iter().position(Option::is_some)?;
    let is_said_whole = lost[told].as_ref()?.facts == steps[told].signing.whose(t, names);
    let is_alone = steps.iter().enumerate().all(|(at, step)| {
        let takes_nothing = at == told || step.read.takes == Takes::Nothing;
        step.act == 0 && step.read.filled.is_empty() && takes_nothing
    });
    (is_said_whole && is_alone).then_some(told)
}

/// `said` of each step, a row a step where they are one act's, else a row an act.
fn rows(t: Tongue, steps: &[Step], said: &[Words]) -> Vec<Fact> {
    let acts = steps.last().map_or(0, |step| step.act + 1);
    if acts <= 1 {
        let row = |(at, said): (usize, &Words)| fact(say!(t, step_at, at = at + 1), said.clone());
        return said.iter().enumerate().map(row).collect();
    }
    let of_act = |act: usize| {
        let its = steps
            .iter()
            .zip(said)
            .filter(move |(step, _)| step.act == act);
        in_lines(its.map(|(_, said)| said.clone()))
    };
    (0..acts)
        .map(|act| fact(Words::as_is((act + 1).to_string()), of_act(act)))
        .collect()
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

/// `op.allow`: the ops of one view to one program in an office, for as long as its window is open. `None` where such an op
/// asks nothing anyway; refused where each is asked by itself.
pub fn allowing(
    program: &str,
    offices: Option<&abi::Roles>,
    target: &str,
    names: &Names,
) -> Result<Option<InEach<Card>>, String> {
    if is_in_office(program, offices) || !is_in_office(target, offices) {
        return Ok(None);
    }
    let identity = identity_of(offices);
    let validators = offices.and_then(|offices| offices.bound(abi::role::VALIDATORS).ok());
    let validators = validators.map(String::as_str);
    if [Some(identity), validators].contains(&Some(target)) {
        return Err(format!("{target}'s ops are confirmed one by one"));
    }
    Ok(Some(InEach::made(|t| Card {
        head: say!(
            t,
            app_asks_to_act_in_target_unasked,
            app = names.of_app(program, t),
            target = names.of_app(target, t)
        ),
        body: say!(t, until_its_window_closes, meaning = meant(t, &By::TheSeat)),
        source: None,
        facts: Vec::new(),
        exact: vec![
            identifier(say!(t, asked_by), program.to_owned()),
            identifier(say!(t, sent_to), target.to_owned()),
        ],
        refuse: None,
        verb: confirm(t, &By::TheSeat),
        danger: false,
        ways: Vec::new(),
    })))
}

/// A session outside the app asks to work it; the right's `name`, and `what` it lets the session do.
pub fn outside_grant(session: &str, (name, what): (Phrase, Phrase)) -> InEach<Card> {
    let session = clip(session);
    InEach::made(|t| Card {
        head: say!(t, session_asks_to_work_this, session),
        body: say!(t, until_you_revoke_it_in),
        source: None,
        facts: vec![fact(name.said(t), what.said(t))],
        exact: Vec::new(),
        refuse: None,
        verb: say!(t, allow),
        danger: false,
        ways: Vec::new(),
    })
}

/// The letters of a head, a label or a name.
const MAX_NAMED: usize = 160;
/// The letters of a value: a note to whoever approves is read to its end.
const MAX_VALUE: usize = 600;

const BREAKS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];
/// What a line ends in when the next goes on as a sentence of its own.
const ENDS: [char; 10] = ['.', '!', '?', ',', ':', ';', '…', '。', '！', '？'];

pub(super) fn clip(text: &str) -> String {
    on_a_line(text, MAX_NAMED)
}

/// A value, as far as a card shows one.
fn in_whole(text: &str) -> Words {
    Words::as_is(on_a_line(text, MAX_VALUE))
}

/// On one line, where two lines never run into one: a dot between them, unless the first ends as a sentence does or the
/// next brings its own. What is longer than `most` ends after a whole word, unless one word is more than half of it.
fn on_a_line(text: &str, most: usize) -> String {
    let mut said = String::new();
    let mut ended_in = None;
    for line in text.split(BREAKS) {
        let line: String = line.chars().filter(kernel::plain).collect();
        let ends_in = line.trim_end().chars().next_back();
        said.push_str(match ended_in {
            None => "",
            Some(_) if ends_in.is_none() => continue,
            Some(end) if ENDS.contains(&end) || line.trim_start().starts_with('·') => " ",
            Some(_) => " · ",
        });
        said.push_str(&line);
        ended_in = ends_in;
    }
    let Some((end, next)) = said.char_indices().nth(most) else {
        return said;
    };
    let kept = &said[..end];
    let after_a_word = (kept.rfind(' ')).filter(|space| next != ' ' && space * 2 > end);
    format!("{}…", kept[..after_a_word.unwrap_or(end)].trim_end())
}

fn value(shown: &describe::Value, t: Tongue, names: &Names) -> String {
    use describe::Value;
    let short = |bytes: &[u8]| design::short_hex(&abi::hex(bytes));
    let sized = |len: &u64| say!(t, count_of_bytes, count = len).to_string();
    match shown {
        Value::Text(text) | Value::Program(text) => text.clone(),
        Value::Account(number) => names.of(*number),
        Value::Key(key) => {
            let print = noded_client::join::fingerprint(key);
            match named(names.computers.get(key)) {
                Some(name) => format!("{print} · {name}"),
                None => print,
            }
        }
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
    say!(
        t,
        day_hour_minute_utc,
        day,
        hour = format_args!("{:02}", hour),
        minute = format_args!("{:02}", minute)
    )
}

#[cfg(test)]
mod tests;
