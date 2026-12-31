//! This device's key and the account it holds, and every way of signing
//! in: the key opened or made on reaching a network (an old
//! password-locked one moved into the OS), locked, and reading without
//! it; a new recovery key's words, seen once; the account step (a name
//! for a new account, a passkey that makes or joins one, "From another
//! device", a recovery key typed); approving another device; and, once
//! per device, the layout step standing in for the desk until Continue.
//! `Account` holds what the screens draw of it (`AccountState`, compared),
//! owns the tasks each flow runs (but the one that makes an account, which
//! outlives the step that asked), and writes `Screen` as a step is passed.
//!
//! Secrets never enter the compared value: a typed password, phrase or
//! word stays in the field that shows it and comes in the submit call. The
//! new recovery key's words are held here uncompared, until their page is
//! closed and the account holds their key.
//!
//! What other entities do for it follows through events: a notice
//! (`AccountEvent::Done` or `Failed`, `Toast`), Help opened greeted for a new
//! account or a network's founder (`Welcome`, `Windows`), the picture its network names for the account
//! kept and drawn (`Pictured`, `Known`), an account whose one key this
//! device may clear (`OnlyKeyMayGo`, `telling`).

use super::{AccountStep, Known, Prefs, Screen, Slice, on_runtime, spawn_on_runtime};
use crate::backend::{self, identity::Holds, join::Next};
use crate::contract;
use ducktape_locale::{Phrase, Tongue, Words, phrase};
use gpui_kit::{Context, Entity, EventEmitter, Task};
use noded_client::identity::{Missed, Signup};
use noded_client::join::{self, Joining, Landed, Request, Unjoined};
use view_wire::methods::Haptic;

/// A typed secret or a recovery phrase: wiped when it drops, so leaving a
/// step wipes what it held.
pub type Secret = zeroize::Zeroizing<String>;

/// How far this device is in on the network in hand. One it opened by its link answers nothing but what coming in
/// takes, until an account there let the device in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComingIn {
    /// Its node is asked as any other.
    #[default]
    Done,
    /// It is asked what coming in takes, and nothing else.
    Asks,
    /// Its computers hear nothing yet: new people come in by invite, this device brings none, and the person has not
    /// said how they come in.
    Waits,
}

/// The account's compared value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountState {
    pub coming_in: ComingIn,
    pub key: backend::KeySeat,
    pub account: Option<Option<(u64, String)>>,
    /// A sign-in call is out (any step's); a second submit is ignored.
    pub busy: bool,
    pub error: Phrase,
    pub approve: Approving,
    pub link: Linking,
    /// The network's identity is from before codes: no device gets on an account by one there.
    pub before_codes: bool,
    pub uninvited: bool,
    pub network_answers_without_key: bool,
    /// A passkey ceremony is in the browser.
    pub passkey_waiting: bool,
    pub passkeys_refused: Option<Phrase>,
    /// Help greets a new account rather than titling itself.
    pub welcome: bool,
    pub presumed_signed_in: bool,
    pub guest_signs_with_home_key: bool,
    /// [`contract::OsServices::reads_only`].
    pub reads_only: bool,
    pub recovery: backend::RecoveryWords,
    pub keys_kept: KeysKept,
    pub unanswered: Option<Unanswered>,
}

/// Which account signs here, asked of the node and not answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// The account a linked network's user has on this one.
    Guest,
    /// The account the key in hand is on.
    Failed(Missed),
}

/// What a person reads in place of naming a new account, where one is made by an invite alone and
/// this device holds none.
pub struct Uninvited {
    pub title: Words,
    pub about: Words,
    pub opens_here: bool,
}

/// What a person reads, and what they do about it, where the link that opened this app no longer opens `network`.
pub fn link_ended(network: &str, t: Tongue) -> [Words; 2] {
    [
        say!(t, link_no_longer_opens_network, network),
        say!(t, ask_who_gave_it_for),
    ]
}

/// What stands where an account would, in an app that a link opened only to read.
pub const READ_ONLY: Phrase = crate::sentences::read_only;

const MADE_WITHOUT_A_PASSKEY: Phrase = crate::sentences::create_your_account_without_one;

const KEY_MAY_GO: Phrase = crate::sentences::this_browser_may_clear_this;

const BACK_UP: [Phrase; 2] = [
    crate::sentences::back_up_your_account,
    crate::sentences::recovery_words_get_you_back,
];
const WRITE_DOWN: Phrase = crate::sentences::write_these_words_down;
const WHO_HOLDS_THEM: Phrase = crate::sentences::who_has_these_words_gets_in;
const WHO_OPENS_MESSAGES: Phrase = crate::sentences::who_has_these_words_reads_old_messages;

/// Whether this device keeps its keys until the person removes them ([`contract::OsServices::keeps_keys`]).
/// A browser is asked to promise it once this device's key has an account, since it may put that to the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeysKept {
    #[default]
    Unasked,
    /// An account is about to be made, and nothing says that its key will stay.
    Unpromised,
    Kept,
    /// Asked, and not answered yet.
    Asking,
    /// It may clear them: an account needs another way in than this device's key.
    MayGo,
}

impl KeysKept {
    fn may_go(self) -> bool {
        matches!(self, Self::Unpromised | Self::Asking | Self::MayGo)
    }
}

/// This device asking to be let onto an account by another one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Linking {
    #[default]
    Off,
    /// The network is asked: its answer is part of the code.
    Asking,
    /// Waiting under this code, and why the last approval did not do.
    Waiting(String, Option<Unjoined>),
    /// The request ended, and its code with it; no code if it never stood.
    Ended(String, Unjoined),
}

impl Linking {
    pub fn code(&self) -> &str {
        match self {
            Linking::Off | Linking::Asking => "",
            Linking::Waiting(code, _) | Linking::Ended(code, _) => code,
        }
    }

    pub fn why(&self) -> Option<&Unjoined> {
        match self {
            Linking::Off | Linking::Asking => None,
            Linking::Waiting(_, why) => why.as_ref(),
            Linking::Ended(_, why) => Some(why),
        }
    }
}

/// Another device being let onto this account, by its key's fingerprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approving {
    /// The code is typed, and why the last one did not do.
    Code(Option<Unjoined>),
    /// The key the code named, to compare, and why approving it failed.
    Found(String, Option<Unjoined>),
    /// Approved, and the new device is on its way onto the account.
    Sent(String),
    /// The new device is on the account.
    Added,
}

impl Default for Approving {
    fn default() -> Self {
        Approving::Code(None)
    }
}

impl Approving {
    /// What stands once the new device is in: that it is, and what it does from then on.
    pub fn added(network: &str, t: Tongue) -> [Words; 2] {
        [
            say!(t, new_device_was_added),
            say!(t, new_device_opens_network, network),
        ]
    }

    pub fn why(&self) -> Option<&Unjoined> {
        match self {
            Approving::Code(why) | Approving::Found(_, why) => why.as_ref(),
            Approving::Sent(_) | Approving::Added => None,
        }
    }
}

/// Where this device stands on the network in hand, as every surface that shows the account draws it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Standing {
    /// The key is opening, or the node has not yet named the account it signs for.
    Checking,
    /// No key is open here: signing in is offered.
    SignedOut,
    /// The key is open and the node says it holds no account.
    NoAccount,
    /// The key's account, its number and name, as a node last named it.
    Account(u64, String),
    /// A link that only reads opened this app: no account is here, and none is made or opened.
    ReadsOnly,
}

impl AccountState {
    pub fn standing(&self) -> Standing {
        let seat_open = matches!(self.key, backend::KeySeat::Open(_));
        let signs_here = seat_open || self.guest_signs_with_home_key;
        let opening = self.key == backend::KeySeat::Opening;
        if self.reads_only {
            return Standing::ReadsOnly;
        }
        match (signs_here, opening, &self.account) {
            (true, _, None) => Standing::Checking,
            (true, _, Some(None)) if self.guest_signs_with_home_key => Standing::Checking,
            (true, _, Some(None)) => Standing::NoAccount,
            (true, _, Some(Some((number, name)))) => Standing::Account(*number, name.clone()),
            (false, true, _) => Standing::Checking,
            (false, false, _) => Standing::SignedOut,
        }
    }

    pub fn signer_key(&self) -> &str {
        match &self.key {
            backend::KeySeat::Open(public) => public,
            _ => "",
        }
    }

    /// What the node said in place of what signing in asks of it: which of this device's keys the account holds, and
    /// which account that key is on. A node that answered nothing said nothing, and is asked again by itself.
    pub fn unsaid(&self) -> Option<&Phrase> {
        let missed = match (&self.key, &self.unanswered) {
            (backend::KeySeat::Failed(backend::Unopened::Node(missed)), _) => missed,
            (backend::KeySeat::Open(_), Some(Unanswered::Failed(missed))) => missed,
            _ => return None,
        };
        match missed {
            Missed::Otherwise(why) => Some(why),
            Missed::Unanswered(_) => None,
        }
    }

    pub fn desk_waits_on_key(&self) -> bool {
        self.presumed_signed_in && self.key == backend::KeySeat::Opening
    }

    pub(super) fn number(&self) -> Option<u64> {
        let (number, _) = self.account.as_ref()?.as_ref()?;
        Some(*number)
    }

    pub fn retypes_words(&self) -> Option<backend::Retype> {
        self.recovery.retype.filter(|_| self.number().is_some())
    }
}

/// A linked network's user visiting this one: the link this network holds
/// to theirs, their account at home, and the name shown for them here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub link: u64,
    pub account: u64,
    pub label: String,
    pub signer: String,
    pub home_seat: backend::NetworkSeat,
}

/// What other entities do for the account: `Toast` shows the notice,
/// `Windows` opens Help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountEvent {
    Done(Phrase),
    Failed(Phrase),
    /// A new account, or a founder once the team started: Help opens on
    /// the desk, in front, greeting it.
    Welcome,
    /// The account this device held is revoked: `Session` leaves its network.
    Deleted,
    /// The picture its network names on the card of the account held on `chain`; none for one that has none.
    Pictured {
        chain: String,
        picture: Option<[u8; 32]>,
    },
    /// Whether the account's one key is on a device that may clear it.
    OnlyKeyMayGo(bool),
}

/// How far this app is in learning whether the network answers its reads with no key of a person's open.
enum Reading {
    Unasked,
    Asked { _asking: Task<()> },
    Answered,
}

struct KeyMove {
    ended: async_channel::Receiver<()>,
    _moving: Task<()>,
}

pub struct Account {
    state: AccountState,
    screen: Entity<Slice<Screen>>,
    prefs: Entity<Slice<Prefs>>,
    known: Entity<Known>,
    phrase: Option<Secret>,
    phrase_not_added_yet: Option<Secret>,
    shown_phrases_are_added: bool,
    shown_phrases_unanswered: bool,
    phrase_from: Screen,
    client: backend::RpcClient,
    keys: backend::KeySeats,
    seat: backend::NetworkSeat,
    keyring: String,
    approve_found: Option<Request>,
    let_in: Option<Task<()>>,
    seat_moves: Option<Task<()>>,
    reading: Reading,
    call: Option<Task<()>>,
    link: Option<Task<()>>,
    link_request: Option<u64>,
    passkey: Option<Task<()>>,
    key_move: Option<KeyMove>,
    recovery_read: Option<Task<()>>,
    key_moved_from: String,
    opened_keys: Option<crate::contract::NetworkKeys>,
    guest: Option<Visit>,
    attended: bool,
    rode: Option<u64>,
    /// The key this device signs with, and whether its account holds one that is not this device's, once read.
    elsewhere: Option<(String, bool)>,
    back_up_due: bool,
}

impl EventEmitter<AccountEvent> for Account {}

fn sha256_of(picture: abi::BlobId) -> Option<[u8; 32]> {
    match picture {
        abi::BlobId::Sha256(digest) => Some(digest),
        abi::BlobId::Sha1(_) => None,
    }
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.sign_in")
}

impl Account {
    pub fn new(
        screen: Entity<Slice<Screen>>,
        prefs: Entity<Slice<Prefs>>,
        known: Entity<Known>,
        keys: backend::KeySeats,
    ) -> Self {
        Self {
            state: AccountState {
                reads_only: contract::os().reads_only(),
                ..AccountState::default()
            },
            screen,
            prefs,
            known,
            phrase: None,
            phrase_not_added_yet: None,
            shown_phrases_are_added: false,
            shown_phrases_unanswered: false,
            phrase_from: Screen::Desk,
            client: backend::rpc_client(""),
            seat: keys.of("", ""),
            keys,
            keyring: String::new(),
            approve_found: None,
            let_in: None,
            seat_moves: None,
            reading: Reading::Unasked,
            call: None,
            link: None,
            link_request: None,
            passkey: None,
            key_move: None,
            recovery_read: None,
            key_moved_from: String::new(),
            opened_keys: None,
            guest: None,
            attended: true,
            rode: None,
            elsewhere: None,
            back_up_due: false,
        }
    }

    pub fn get(&self) -> &AccountState {
        &self.state
    }

    /// The node the sign-in calls are asked of, and the network and keyring
    /// in hand: what a shell's own step (the desktop's `sign_in`) needs.
    pub fn client(&self) -> backend::RpcClient {
        self.client.clone()
    }

    pub fn network(&self) -> &str {
        self.seat.network()
    }

    /// The seat of the network in hand: its key, under its chain.
    pub fn seat(&self) -> &backend::NetworkSeat {
        &self.seat
    }

    pub fn keyring(&self) -> &str {
        &self.keyring
    }

    pub fn screen(&self, cx: &Context<Self>) -> Screen {
        *self.screen.read(cx).get()
    }

    pub fn begin_call(&mut self, call: Task<()>, cx: &mut Context<Self>) {
        self.call = Some(call);
        self.edit(|state| state.busy = true, cx);
    }

    /// A new recovery key's words, while its screens show.
    pub fn phrase(&self) -> Option<&Secret> {
        self.phrase.as_ref()
    }

    fn edit(&mut self, edit: impl FnOnce(&mut AccountState), cx: &mut Context<Self>) -> bool {
        super::slice::edit_compared(&mut self.state, edit, cx)
    }

    fn show(&mut self, screen: Screen, cx: &mut Context<Self>) {
        let asks_layout = self.prefs.read(cx).get().asks_layout();
        let key_shut = !matches!(
            self.state.key,
            backend::KeySeat::Open(_) | backend::KeySeat::Opening
        );
        let screen = match screen {
            Screen::Desk if self.state.presumed_signed_in && key_shut => {
                Screen::Unlock { awaiting: false }
            }
            Screen::Desk if asks_layout => Screen::Layout,
            screen => screen,
        };
        let was_at_the_key = self.is_at_the_key(cx);
        let makes_an_account = matches!(screen, Screen::Account { .. });
        self.screen.update(cx, |current, cx| {
            current.set(screen, cx);
        });
        if makes_an_account {
            self.look_whether_keys_stay(cx);
        }
        if !was_at_the_key {
            self.ask_whether_it_answers_without_key(cx);
        }
    }

    fn is_at_the_key(&self, cx: &Context<Self>) -> bool {
        matches!(self.screen(cx), Screen::Unlock { .. })
    }

    fn node(&self) -> &str {
        self.client.endpoint()
    }

    fn show_presumed_desk(&mut self, cx: &mut Context<Self>) {
        if self.state.presumed_signed_in {
            self.show(Screen::Desk, cx);
        }
    }

    fn entry_screen(&self) -> Screen {
        match self.guest.is_some() | self.state.reads_only {
            true => Screen::Desk,
            false => Screen::Unlock { awaiting: false },
        }
    }

    /// The step's failure goes with the next keystroke in any of its fields.
    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.error.clear();
                if let Approving::Code(why) = &mut state.approve {
                    *why = None;
                }
            },
            cx,
        );
    }

    /// The step's failure, drawn under its fields.
    pub fn fail(&mut self, error: impl Into<Phrase>, cx: &mut Context<Self>) {
        crate::haptics::play(Haptic::Failed);
        self.fail_unfelt(error.into(), cx);
    }

    fn fail_unfelt(&mut self, error: Phrase, cx: &mut Context<Self>) {
        self.edit(|state| state.error = error, cx);
    }

    fn drop_call(&mut self, cx: &mut Context<Self>) {
        if self.call.take().is_some() {
            self.edit(|state| state.busy = false, cx);
        }
    }

    pub fn take_up(
        &mut self,
        keyring: String,
        client: backend::RpcClient,
        seat: backend::NetworkSeat,
        coming_in: ComingIn,
        cx: &mut Context<Self>,
    ) -> bool {
        let _timed = timed();
        let is_a_second_node_of_the_same_network =
            keyring == self.keyring && seat.chain() == self.seat.chain();
        let starts_afresh = !is_a_second_node_of_the_same_network;
        if starts_afresh {
            self.leave_network(cx);
        }
        self.edit(|state| state.coming_in = coming_in, cx);
        if self.screen(cx) == Screen::Connect {
            self.show(self.entry_screen(), cx);
        }
        self.keyring = keyring;
        self.client = client;
        self.seat = seat;
        self.seat.hold_seat(cx.entity_id().as_u64());
        self.ask_whether_it_answers_without_key(cx);
        if self.seat_moves.is_none() {
            self.follow_seat(self.keys.seat_moves(), cx);
        }
        self.seat_moved(cx);
        starts_afresh
    }

    /// The network in hand is asked as any other from here on, or once more only what coming in takes.
    #[cfg(feature = "reach")]
    pub(super) fn comes_in(&mut self, coming_in: ComingIn, cx: &mut Context<Self>) {
        self.edit(|state| state.coming_in = coming_in, cx);
        self.ask_whether_it_answers_without_key(cx);
        self.resolve(cx);
    }

    /// The person said how they come in, so the network's computers are asked from here on, over a link made anew.
    fn asks_its_computers(&mut self, cx: &mut Context<Self>) {
        if self.state.coming_in == ComingIn::Done {
            return;
        }
        self.edit(|state| state.coming_in = ComingIn::Asks, cx);
        #[cfg(feature = "reach")]
        backend::reach::renew(self.node());
    }

    /// Why what was asked of the network came to nothing: that no computer of it is reached, where this device's reach
    /// says so, else `why`.
    fn told_by_the_reach(&self, why: Phrase) -> Phrase {
        let unreached = backend::why_unreached(self.node());
        match unreached.is_empty() {
            true => why,
            false => unreached,
        }
    }

    fn follow_seat(&mut self, moves: async_channel::Receiver<()>, cx: &mut Context<Self>) {
        let next = moves.clone();
        let moved = async move { next.recv().await.is_ok() };
        self.seat_moves = Some(spawn_on_runtime(cx, moved, |this, open, cx| {
            if open {
                this.seat_moved(cx);
                this.ride_the_answer(cx);
                this.follow_seat(moves, cx);
            }
        }));
    }

    pub fn seat_moved(&mut self, cx: &mut Context<Self>) {
        let guest_signs_with_home_key = self
            .guest
            .as_ref()
            .is_some_and(|visit| self.home_signs(visit));
        self.edit(
            |state| state.guest_signs_with_home_key = guest_signs_with_home_key,
            cx,
        );
        let key = self.seat.key_seat();
        let seat_open = matches!(key, backend::KeySeat::Open(_));
        if !seat_open {
            self.opened_keys = None;
        }
        if key == self.state.key {
            return;
        }
        self.link_request = None;
        self.end_link(cx);
        if self.moves_to(&key) {
            self.edit(|state| state.key = key, cx);
            return self.resolve(cx);
        }
        let shown = self.state.signer_key().to_owned();
        let kept = match (&key, &self.guest) {
            (backend::KeySeat::Open(key), None) => {
                (self.known.read(cx).get()).account_of(self.seat.chain(), key)
            }
            _ => None,
        };
        self.edit(
            |state| {
                state.key = key.clone();
                if state.signer_key() != shown {
                    state.account = kept.map(Some);
                    state.unanswered = None;
                }
            },
            cx,
        );
        if self.state.signer_key() != shown {
            self.put_words_away(cx);
            self.forget_shown_words();
        }
        match key {
            backend::KeySeat::Open(_) => self.opened(cx),
            backend::KeySeat::Password => self.show_presumed_desk(cx),
            backend::KeySeat::Failed(why) => {
                if let backend::Unopened::Device(why) = why {
                    self.fail_unfelt(why, cx);
                }
                self.show_presumed_desk(cx);
            }
            backend::KeySeat::Locked if !shown.is_empty() => self.put_away(cx),
            _ => {}
        }
    }

    fn moves_to(&self, key: &backend::KeySeat) -> bool {
        let (backend::KeySeat::Open(shown), backend::KeySeat::Open(seated)) =
            (&self.state.key, key)
        else {
            return false;
        };
        self.signing_beside(shown).contains(seated)
    }

    fn signing_beside(&self, key: &str) -> Vec<String> {
        let device = self.seat.device_keys();
        match device.iter().any(|held| held == key) {
            true => device,
            false => vec![key.to_owned()],
        }
    }

    pub(super) fn signers(&self) -> Vec<String> {
        match self.state.signer_key() {
            "" => Vec::new(),
            seated => self.signing_beside(seated),
        }
    }

    /// Everything that belonged to the network being left: its seated key
    /// (the seat is one for the whole app), the account it resolved to, and
    /// any sign-in half done. Dropping the tasks cancels them; an account
    /// lookup in flight lands and is discarded by `resolved`'s node and
    /// key check.
    pub fn presume(&mut self, cx: &mut Context<Self>) {
        self.edit(|state| state.presumed_signed_in = true, cx);
        self.show(Screen::Desk, cx);
    }

    pub fn leave_network(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.seat_moves = None;
        self.reading = Reading::Unasked;
        self.recovery_read = None;
        self.call = None;
        self.link = None;
        self.link_request = None;
        self.passkey = None;
        self.put_words_away(cx);
        self.forget_shown_words();
        self.client = backend::rpc_client("");
        self.seat.unseat(cx.entity_id().as_u64());
        self.seat = self.keys.of("", "");
        self.keyring.clear();
        self.elsewhere = None;
        self.back_up_due = false;
        self.approve_found = None;
        self.let_in = None;
        let welcome = self.state.welcome;
        let passkeys_refused = self.state.passkeys_refused.clone();
        let reads_only = self.state.reads_only;
        self.edit(
            |state| {
                *state = AccountState {
                    welcome,
                    reads_only,
                    passkeys_refused,
                    ..AccountState::default()
                }
            },
            cx,
        );
        if self.screen(cx) != Screen::Founding {
            self.show(self.entry_screen(), cx);
        }
    }

    pub fn open_device_key(&mut self, cx: &mut Context<Self>) {
        self.open_key(false, cx);
    }

    pub fn come_to(&mut self, already_here: bool, cx: &mut Context<Self>) {
        match (self.screen(cx), already_here) {
            (Screen::Connect, _) if !self.keyring.is_empty() => {
                self.show(self.entry_screen(), cx);
                match self.state.key {
                    backend::KeySeat::Open(_) => self.opened(cx),
                    _ => self.open_device_key(cx),
                }
            }
            #[cfg(feature = "reach")]
            (
                Screen::Account {
                    step: AccountStep::Name,
                },
                true,
            ) if self.state.uninvited => {
                if !backend::identity::has_invite(self.node()) {
                    return;
                }
                match self.state.coming_in {
                    ComingIn::Done => self.ask_invite(cx),
                    ComingIn::Waits | ComingIn::Asks => {
                        self.asks_its_computers(cx);
                        self.resolve(cx);
                    }
                }
            }
            _ => {}
        }
    }

    /// No window shows this network: its key asks nobody from now on.
    pub fn leave_unattended(&mut self) {
        self.attended = false;
    }

    /// A window shows this network: a key that nobody was asked for yet asks now.
    pub fn attend(&mut self, cx: &mut Context<Self>) {
        let attended = std::mem::replace(&mut self.attended, true);
        if !attended {
            self.ask_what_nobody_was_asked(cx);
            self.ask_whether_it_answers_without_key(cx);
        }
    }

    fn ask_what_nobody_was_asked(&mut self, cx: &mut Context<Self>) {
        let unasked = matches!(
            self.state.key,
            backend::KeySeat::Closed | backend::KeySeat::Failed(backend::Unopened::Unasked)
        );
        if unasked {
            self.open_key(false, cx);
            self.show_presumed_desk(cx);
        }
    }

    /// Every key of this device opens on one answer of the person's: as one comes, a key a Lock put away opens with
    /// it, and so does one of a network no window shows. Each answer is taken once.
    fn ride_the_answer(&mut self, cx: &mut Context<Self>) {
        let left_unasked = self.state.key == backend::KeySeat::Failed(backend::Unopened::Unasked);
        if self.attended && left_unasked {
            return self.ask_what_nobody_was_asked(cx);
        }
        let Some(answer) = self.keys.answer() else {
            return;
        };
        if self.rode.replace(answer) == Some(answer) {
            return;
        }
        let shut = match self.state.key {
            backend::KeySeat::Locked => true,
            backend::KeySeat::Closed | backend::KeySeat::Failed(_) => !self.attended,
            backend::KeySeat::Opening | backend::KeySeat::Open(_) | backend::KeySeat::Password => {
                false
            }
        };
        if shut {
            self.open_key(true, cx);
        }
    }

    fn open_key(&mut self, unlock: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.guest.is_some() || self.state.reads_only || self.keyring.is_empty() {
            return;
        }
        let asks = match (self.attended, self.keys.answer()) {
            (true, _) => backend::Asks::Person,
            (false, Some(_)) => backend::Asks::Nobody,
            (false, None) => return,
        };
        self.ask_passkeys(cx);
        let Some(work) = (self.seat).open_key(self.client(), &self.keyring, unlock, asks) else {
            return;
        };
        spawn_on_runtime(cx, work, |this, keys, cx| {
            this.opened_keys = keys.flatten();
            this.seat_moved(cx)
        })
        .detach();
        self.seat_moved(cx);
    }

    fn look_whether_keys_stay(&mut self, cx: &mut Context<Self>) {
        let was_looked_at = self.state.keys_kept != KeysKept::Unasked;
        if self.guest.is_some() | was_looked_at {
            return;
        }
        self.edit(|state| state.keys_kept = KeysKept::Unpromised, cx);
        let stay = |this: &mut Self, kept: bool, cx: &mut Context<Self>| {
            if kept {
                this.keys_kept(kept, cx);
            }
        };
        self.once_told(contract::os().keeps_keys(), stay, cx);
    }

    fn ask_to_keep_keys(&mut self, cx: &mut Context<Self>) {
        let is_unasked = matches!(
            self.state.keys_kept,
            KeysKept::Unasked | KeysKept::Unpromised
        );
        if self.guest.is_some() | !is_unasked {
            return;
        }
        self.edit(|state| state.keys_kept = KeysKept::Asking, cx);
        self.once_told(contract::os().asked_to_keep_keys(), Self::keys_kept, cx);
    }

    fn once_told(
        &mut self,
        mut told: rt::Fut<'static, bool>,
        then: fn(&mut Self, bool, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        use futures::FutureExt as _;
        if let Some(kept) = (&mut told).now_or_never() {
            return then(self, kept, cx);
        }
        spawn_on_runtime(cx, told, then).detach();
    }

    fn keys_kept(&mut self, kept: bool, cx: &mut Context<Self>) {
        let kept = match kept {
            true => KeysKept::Kept,
            false => KeysKept::MayGo,
        };
        self.edit(|state| state.keys_kept = kept, cx);
        self.tell_an_only_key(cx);
    }

    /// Whether passkeys work where the app runs. No network says it, so it is asked before there is one,
    /// and leaving one keeps the answer.
    pub(super) fn ask_passkeys(&mut self, cx: &mut Context<Self>) {
        let Some(passkeys) = contract::os().passkeys() else {
            return;
        };
        spawn_on_runtime(cx, passkeys.here(), |this, here, cx| {
            this.edit(|state| state.passkeys_refused = here.err(), cx);
        })
        .detach();
    }

    fn ask_codes(&mut self, cx: &mut Context<Self>) {
        let (client, network) = (self.client(), self.seat.clone());
        let chain = network.chain().to_owned();
        let work = async move { backend::join::takes_codes(&client, &network).await };
        spawn_on_runtime(cx, work, move |this, takes, cx| {
            if this.seat.chain() == chain {
                this.codes_taken(takes, cx);
            }
        })
        .detach();
    }

    fn ask_invite(&mut self, cx: &mut Context<Self>) {
        let (client, network) = (self.client(), self.seat.clone());
        let chain = network.chain().to_owned();
        let work = async move { backend::identity::is_uninvited(&client, &network).await };
        spawn_on_runtime(cx, work, move |this, uninvited, cx| {
            if this.seat.chain() == chain {
                this.invite_wanted(uninvited, cx);
            }
        })
        .detach();
    }

    pub fn invite_wanted(&mut self, uninvited: Result<bool, Phrase>, cx: &mut Context<Self>) {
        if let Ok(uninvited) = uninvited {
            self.edit(|state| state.uninvited = uninvited, cx);
        }
    }

    fn ask_whether_it_answers_without_key(&mut self, cx: &mut Context<Self>) {
        let asking = cx.spawn(async move |this, cx| {
            let Ok(Some((client, network))) = this.update(cx, |this, cx| this.offering_reading(cx))
            else {
                return;
            };
            let answers = backend::identity::answers_without_a_persons_key(&client, &network);
            let said = on_runtime(answers).await;
            let _ = this.update(cx, |this, cx| {
                this.heard_whether_it_answers_without_key(said, cx);
            });
        });
        self.reading = Reading::Asked { _asking: asking };
    }

    /// The node refused a read by the key this app reads with. An app that reads by a link has only that key, which may
    /// have been taken back since the network answered it, so the network is asked again.
    pub(super) fn refused_as_it_reads(&mut self, cx: &mut Context<Self>) {
        let reads_by_a_link = self.state.reads_only & self.guest.is_none();
        let answered = matches!(self.reading, Reading::Answered);
        if reads_by_a_link & answered & self.state.network_answers_without_key {
            self.ask_whether_it_answers_without_key(cx);
        }
    }

    fn offering_reading(
        &self,
        cx: &Context<Self>,
    ) -> Option<(backend::RpcClient, backend::NetworkSeat)> {
        let decides_the_screen = self.is_at_the_key(cx) | self.state.reads_only;
        let has_a_node = !self.node().is_empty();
        let is_in = self.state.coming_in == ComingIn::Done;
        (self.attended & decides_the_screen & has_a_node & is_in)
            .then(|| (self.client(), self.seat.clone()))
    }

    pub fn heard_whether_it_answers_without_key(
        &mut self,
        said: Result<bool, Phrase>,
        cx: &mut Context<Self>,
    ) {
        match said {
            Ok(answers) => {
                self.reading = Reading::Answered;
                self.edit(|state| state.network_answers_without_key = answers, cx);
                if self.state.reads_only & self.guest.is_none() & !answers {
                    self.show(Screen::Unlock { awaiting: false }, cx);
                }
            }
            Err(_) => self.reading = Reading::Unasked,
        }
    }

    pub fn offers_reading(&self, cx: &gpui_kit::App) -> bool {
        let no_account_is_on_its_way =
            *self.screen.read(cx).get() == Screen::Unlock { awaiting: false };
        self.state.network_answers_without_key & no_account_is_on_its_way
    }

    /// The network's programs moved: an identity from before codes may be a newer one now.
    pub(super) fn programs_moved(&mut self, cx: &mut Context<Self>) {
        if self.state.before_codes {
            self.ask_codes(cx);
        }
    }

    /// What the network says of codes, as the account step comes up: one from before them is offered no code there. A
    /// node that did not answer leaves it as it was.
    pub fn codes_taken(&mut self, takes: Result<(), Unjoined>, cx: &mut Context<Self>) {
        let before_codes = match takes {
            Ok(()) => false,
            Err(Unjoined::BeforeCodes) => true,
            Err(_) => return,
        };
        self.edit(|state| state.before_codes = before_codes, cx);
    }

    fn key_elsewhere(&self) -> Option<bool> {
        let seated = self.state.signer_key();
        let read = self.elsewhere.as_ref().filter(|(key, _)| key == seated);
        read.map(|(_, elsewhere)| *elsewhere)
    }

    /// Whether no other device is on the account, as this one's key was last read there: only here is one let in.
    pub fn is_the_one_device(&self) -> bool {
        self.key_elsewhere() == Some(false)
    }

    pub(super) fn holds_key_elsewhere(&self) -> bool {
        self.key_elsewhere() == Some(true)
    }

    fn tell_an_only_key(&mut self, cx: &mut Context<Self>) {
        let may_go = match (self.state.keys_kept, self.key_elsewhere()) {
            (KeysKept::Kept, _) | (_, Some(true)) => false,
            (KeysKept::MayGo, Some(false)) => true,
            (KeysKept::Unasked | KeysKept::Unpromised | KeysKept::Asking, _)
            | (KeysKept::MayGo, None) => return,
        };
        cx.emit(AccountEvent::OnlyKeyMayGo(may_go));
    }

    /// Unlock: this device's OS-kept key reopened (after a Lock), and the
    /// account of one that is open asked of the node again. A
    /// password-locked key from before keys moved into the OS
    /// (`KeySeat::Password`) is the shell's own step to open (the desktop's
    /// `sign_in::unlock`); this opens nothing for it. Whether the
    /// step may go on: not while a call is out.
    pub fn unlock(&mut self, cx: &mut Context<Self>) -> bool {
        let _timed = timed();
        if self.state.busy {
            return false;
        }
        self.clear_error(cx);
        match self.state.key {
            backend::KeySeat::Password => {}
            backend::KeySeat::Open(_) => {
                self.edit(|state| state.unanswered = None, cx);
                self.resolve(cx);
            }
            _ => self.open_key(true, cx),
        }
        true
    }

    fn opened(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.call = None;
        self.edit(|state| state.busy = false, cx);
        if self.screen(cx) == Screen::Founding {
            return self.resolve(cx);
        }
        let shows_connect = self.screen(cx) == Screen::Connect;
        match (self.state.presumed_signed_in, shows_connect) {
            (true, _) => self.show(Screen::Desk, cx),
            (false, false) => self.show(Screen::Unlock { awaiting: true }, cx),
            (false, true) => {}
        }
        self.resolve(cx);
    }

    /// The password-locked key did not open: the key screen says why and
    /// keeps asking (the file is still there).
    pub fn unlock_failed(&mut self, error: Phrase, cx: &mut Context<Self>) {
        let _timed = timed();
        self.call = None;
        self.edit(
            |state| {
                state.busy = false;
                state.error = error;
            },
            cx,
        );
    }

    /// Lock: the key is not reopened until Unlock. (The account menu closed
    /// as its row was picked: `layers::Chrome`.)
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.keys.lock_signer();
        self.seat_moved(cx);
    }

    fn put_away(&mut self, cx: &mut Context<Self>) {
        self.edit(|state| state.presumed_signed_in = false, cx);
        self.show(self.entry_screen(), cx);
    }

    /// Reading opens the desk, unless the key is seated already and the
    /// node's answer is on its way: that answer decides.
    pub fn browse_without_key(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.edit(|state| state.presumed_signed_in = false, cx);
        if self.screen(cx) != (Screen::Unlock { awaiting: true }) {
            self.show(Screen::Desk, cx);
        }
        self.clear_error(cx);
    }

    /// "Sign in" from the bar: the key step, the key reopened.
    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.clear_error(cx);
        self.show(self.entry_screen(), cx);
        self.open_key(true, cx);
    }

    pub fn host_as_guest(&mut self, visit: Visit, cx: &mut Context<Self>) {
        self.guest = Some(visit);
        self.seat_moved(cx);
        self.resolve(cx);
    }

    pub fn is_guest(&self) -> bool {
        self.guest.is_some()
    }

    pub fn visits_from(&self) -> Option<&backend::NetworkSeat> {
        self.guest.as_ref().map(|visit| &visit.home_seat)
    }

    pub fn key(&self) -> Option<backend::KeySeat> {
        match &self.guest {
            Some(visit) if self.state.guest_signs_with_home_key => {
                Some(backend::KeySeat::Open(visit.signer.clone()))
            }
            Some(_) => None,
            None => (!self.state.reads_only).then(|| self.state.key.clone()),
        }
    }

    pub fn signer(&self) -> &str {
        match &self.guest {
            Some(visit) if self.state.guest_signs_with_home_key => &visit.signer,
            Some(_) => "",
            None => self.state.signer_key(),
        }
    }

    pub(super) fn reader_to_come(&self, cx: &gpui_kit::App) -> bool {
        let is_opening = self.key() == Some(backend::KeySeat::Opening);
        let no_desk_yet = *self.screen.read(cx).get() != Screen::Desk;
        self.signer().is_empty() & (is_opening | no_desk_yet)
    }

    /// Whether this device is reading its own key with nobody asked for it, so that who reads the network is settled in
    /// a moment.
    pub(super) fn key_is_on_its_way(&self) -> bool {
        let is_opening = self.key() == Some(backend::KeySeat::Opening);
        is_opening && !contract::os().keys_may_ask()
    }

    fn home_signs(&self, visit: &Visit) -> bool {
        visit.home_seat.key_seat() == backend::KeySeat::Open(visit.signer.clone())
    }

    /// `--live`: the key the process seated, on `network` at `client`;
    /// its account is resolved as after any sign-in.
    #[cfg(debug_assertions)]
    pub fn live(
        &mut self,
        client: backend::RpcClient,
        seat: backend::NetworkSeat,
        cx: &mut Context<Self>,
    ) {
        self.client = client;
        self.seat = seat;
        self.seat.hold_seat(cx.entity_id().as_u64());
        self.seat_moved(cx);
    }

    pub(super) fn lookup_error(&self) -> Option<&Phrase> {
        match &self.state.unanswered {
            Some(Unanswered::Failed(Missed::Unanswered(why) | Missed::Otherwise(why))) => Some(why),
            Some(Unanswered::Guest) | None => None,
        }
    }

    pub fn resolve_unanswered(&mut self, cx: &mut Context<Self>) {
        if self.state.key.waits_for_the_node() {
            self.open_key(false, cx);
        }
        if self.state.unanswered.is_some() {
            self.resolve(cx);
        }
        if matches!(self.reading, Reading::Unasked) {
            self.ask_whether_it_answers_without_key(cx);
        }
        let asks_again = std::mem::take(&mut self.shown_phrases_unanswered);
        if asks_again {
            self.add_shown_words(false, cx);
        }
    }

    /// Asks the node which account the seated key belongs to, and for a key on none what the network
    /// takes from one: the account step comes up knowing both. The answer lands in
    /// [`Self::resolved`]. A failed ask keeps what the window already shows: the next block asks
    /// again.
    pub fn resolve(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = self.guest.clone() {
            return self.resolve_guest(visit, cx);
        }
        let Ok(key) = noded_client::hex::hex_decode(self.state.signer_key()) else {
            return;
        };
        if key.is_empty() || self.node().is_empty() {
            return;
        }
        let client = self.client();
        let (node, network, signer) = (
            self.node().to_owned(),
            self.seat.clone(),
            self.state.signer_key().to_owned(),
        );
        if self.state.coming_in == ComingIn::Waits {
            self.edit(|state| state.uninvited = true, cx);
            return self.resolved(&node, &signer, None, cx);
        }
        let chain = network.chain().to_owned();
        let last = self.last_account(cx);
        let asked_of = self.state.number();
        let work = async move {
            let held = backend::identity::holds(&client, &network, key, last).await?;
            let told = match held {
                Holds::Nothing => {
                    let codes = backend::join::takes_codes(&client, &network);
                    let uninvited = backend::identity::is_uninvited(&client, &network);
                    Some(futures::join!(codes, uninvited))
                }
                _ => None,
            };
            Ok::<_, Missed>((held, told))
        };
        spawn_on_runtime(cx, work, move |this, result, cx| {
            let current = this.seat.chain() == chain
                && node == this.node()
                && signer == this.state.signer_key();
            if !current {
                return;
            }
            match result {
                Ok((Holds::Account(number, name, picture), _)) => {
                    this.resolved(&node, &signer, Some((number, name)), cx);
                    // One the network did not say leaves the last where it is.
                    if let Ok(picture) = picture {
                        let picture = picture.and_then(sha256_of);
                        cx.emit(AccountEvent::Pictured { chain, picture })
                    }
                }
                Ok((Holds::Nothing, told)) => {
                    if let Some((codes, uninvited)) = told {
                        this.codes_taken(codes, cx);
                        this.invite_wanted(uninvited, cx);
                    }
                    this.resolved_to_none(&node, &signer, asked_of, cx)
                }
                Ok((Holds::Deleted, _)) => this.deleted(&node, cx),
                Err(missed) => {
                    let unanswered = Some(Unanswered::Failed(missed));
                    this.edit(|state| state.unanswered = unanswered, cx);
                }
            }
        })
        .detach();
    }

    /// The account this device last held here: the one in hand, else the one its record of the
    /// network names, which outlives the app.
    pub(super) fn last_account(&self, cx: &gpui_kit::App) -> Option<u64> {
        let known = self.known.read(cx).get();
        (self.state.number()).or_else(|| known.account_at(self.node()))
    }

    pub(super) fn deleted(&mut self, node: &str, cx: &mut Context<Self>) {
        (self.known.clone()).update(cx, |known, cx| known.note_account(node, None, cx));
        let network = self.seat.network();
        cx.emit(AccountEvent::Done(phrase!(
            your_account_on_network_is,
            network
        )));
        cx.emit(AccountEvent::Deleted);
    }

    fn resolve_guest(&mut self, visit: Visit, cx: &mut Context<Self>) {
        self.edit(|state| state.unanswered = Some(Unanswered::Guest), cx);
        if self.node().is_empty() {
            return;
        }
        let client = self.client();
        let (node, network, signer) = (
            self.node().to_owned(),
            self.seat.clone(),
            self.state.signer_key().to_owned(),
        );
        let chain = network.chain().to_owned();
        let work = async move {
            backend::identity::foreign(&client, &network, visit.link, visit.account)
                .await
                .map(|issued| issued.map(|number| (number, visit.label)))
        };
        spawn_on_runtime(cx, work, move |this, issued, cx| match issued {
            Ok(_) if this.seat.chain() != chain => {}
            Ok(Some(account)) => this.resolved(&node, &signer, Some(account), cx),
            Ok(None) => this.guest_holds_none_yet(cx),
            Err(error) => {
                tracing::debug!(target: "ducktape::app", error = %error.english(), "guest account not resolved");
            }
        })
        .detach();
    }

    pub fn guest_holds_none_yet(&mut self, cx: &mut Context<Self>) {
        if self.state.unanswered == Some(Unanswered::Guest) {
            self.edit(|state| state.account = Some(None), cx);
        }
    }

    /// The node's word that `key` is on no account, to a question asked with
    /// `asked_of` in hand. An account in hand that it was not asked of came
    /// since, as from a passkey, and the word says nothing of that one.
    pub fn resolved_to_none(
        &mut self,
        node: &str,
        key: &str,
        asked_of: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let came_since = (self.state.number()).is_some_and(|number| asked_of != Some(number));
        if !came_since {
            self.resolved(node, key, None, cx)
        }
    }

    /// The node's word on `key`'s account, asked of `node`: an answer from
    /// before a switch or for another key is not this one's. After a
    /// sign-in the key screen stays up (`Screen::Unlock { awaiting }`) until
    /// this lands: a key with no account goes on to the account step, one
    /// with an account to the console, and neither shows the other first.
    /// A later answer moves the screen where the key is off the account it
    /// was on, here or from another device: the desk gives way to the account
    /// step, which says so.
    pub fn resolved(
        &mut self,
        node: &str,
        key: &str,
        account: Option<(u64, String)>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        if node != self.node() || key != self.state.signer_key() {
            return;
        }
        self.notes_account(account.clone(), cx);
        let was_presumed = self.state.presumed_signed_in;
        self.edit(
            |state| {
                state.presumed_signed_in = false;
                state.unanswered = None;
            },
            cx,
        );
        let presumed_without_account = was_presumed && account.is_none();
        let screen = self.screen(cx);
        let awaited = screen == (Screen::Unlock { awaiting: true });
        let on_the_desk = matches!(screen, Screen::Desk | Screen::Layout);
        let signed_out = on_the_desk && self.state.number().is_some() && account.is_none();
        let moves_on = presumed_without_account || awaited || signed_out;
        let to_the_desk = account.is_some() || self.known.read(cx).get().without_account(node);
        let comes_to_the_account_step = moves_on && !to_the_desk;
        if moves_on {
            self.show(
                match to_the_desk {
                    true => Screen::Desk,
                    false => Screen::Account {
                        step: AccountStep::Name,
                    },
                },
                cx,
            );
        }
        if signed_out {
            let network = self.seat.network();
            cx.emit(AccountEvent::Done(phrase!(
                this_device_is_signed_out,
                network
            )));
        }
        let reader = account.as_ref().map(|(number, _)| *number);
        let another = reader != self.state.number();
        self.edit(
            |state| {
                state.account = Some(account);
                if another {
                    state.recovery = backend::RecoveryWords::default();
                }
            },
            cx,
        );
        if let Some(reader) = reader {
            self.ask_to_keep_keys(cx);
            self.move_key(reader, cx);
            self.read_recovery_words(cx);
            self.add_shown_words(false, cx);
        }
        let due = std::mem::take(&mut self.back_up_due);
        if due {
            self.back_up_once_the_account_is_known(cx);
        }
        let came_to_be_added = comes_to_the_account_step && backend::adds_a_device(node);
        if came_to_be_added {
            self.link_start(cx);
        }
    }

    /// This device's record of the network names the account the key in hand is on there: what lets the device in by the
    /// network's link, now and as the app opens next.
    fn notes_account(&mut self, account: Option<(u64, String)>, cx: &mut Context<Self>) {
        if self.guest.is_some() {
            return;
        }
        let key = self.state.signer_key().to_owned();
        let node = self.node().to_owned();
        self.notes_account_at(&node, key, account, cx);
    }

    fn notes_account_at(
        &mut self,
        node: &str,
        key: String,
        account: Option<(u64, String)>,
        cx: &mut Context<Self>,
    ) {
        let named = account.map(|(number, name)| (number, backend::Holder { key, name }));
        (self.known.clone()).update(cx, |known, cx| known.note_account(node, named, cx));
    }

    fn move_key(&mut self, account: u64, cx: &mut Context<Self>) {
        let opened_keys = self.opened_keys.take();
        let seated = self.state.signer_key().to_owned();
        let moves =
            self.guest.is_none() && !self.keyring.is_empty() && self.key_moved_from != seated;
        if !moves {
            return;
        }
        self.key_moved_from = seated;
        let (client, seat, keyring) = (self.client(), self.seat.clone(), self.keyring.clone());
        let work = async move {
            backend::upgrade::move_key(&client, &seat, &keyring, account, opened_keys).await
        };
        let (move_runs_while_held, ended) = async_channel::bounded::<()>(1);
        let moving = spawn_on_runtime(cx, work, move |this, moved, cx| {
            drop(move_runs_while_held);
            if let Err(error) = moved {
                tracing::info!(target: "ducktape::app", error = %error.english(), "this device stays on its classical key")
            }
            this.look_elsewhere(account, cx);
            this.read_recovery_words(cx);
        });
        self.key_move = Some(KeyMove {
            ended,
            _moving: moving,
        });
    }

    fn look_elsewhere(&mut self, account: u64, cx: &mut Context<Self>) {
        let (client, seat) = (self.client(), self.seat.clone());
        let key = self.state.signer_key().to_owned();
        let signer = key.clone();
        let work =
            async move { backend::identity::key_elsewhere(&client, &seat, account, &signer).await };
        spawn_on_runtime(cx, work, |this, elsewhere, cx| match elsewhere {
            Ok(elsewhere) => {
                this.elsewhere = Some((key, elsewhere));
                this.tell_an_only_key(cx);
            }
            Err(error) => {
                let error = error.english();
                tracing::info!(target: "ducktape::app", %error, "the account's keys were not read")
            }
        })
        .detach();
    }

    #[cfg(feature = "recovery")]
    fn read_recovery_words(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.state.number().filter(|_| self.guest.is_none()) else {
            return;
        };
        let (client, seat) = (self.client(), self.seat.clone());
        let work = async move { backend::recovery::recovery_words(&client, &seat, account).await };
        self.recovery_read = Some(spawn_on_runtime(cx, work, move |this, read, cx| {
            this.recovery_words_read(account, read, cx)
        }));
    }

    #[cfg(not(feature = "recovery"))]
    fn read_recovery_words(&mut self, _cx: &mut Context<Self>) {}

    pub fn recovery_words_read(
        &mut self,
        account: u64,
        read: Result<backend::RecoveryWords, Phrase>,
        cx: &mut Context<Self>,
    ) {
        match read {
            Ok(words) if self.state.number() == Some(account) => {
                self.edit(|state| state.recovery = words, cx);
            }
            Ok(_) => {}
            Err(error) => {
                let error = error.english();
                tracing::info!(target: "ducktape::app", %error, "the account's recovery key was not read")
            }
        }
    }

    pub fn back_up_says(&self, tongue: Tongue) -> [Words; 2] {
        let says = match (&self.phrase, self.state.recovery.open_messages) {
            (None, _) => BACK_UP,
            (Some(_), true) => [WRITE_DOWN, WHO_OPENS_MESSAGES],
            (Some(_), false) => [WRITE_DOWN, WHO_HOLDS_THEM],
        };
        says.map(|said| said.said(tongue))
    }

    #[cfg(feature = "recovery")]
    pub fn back_up(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.read_recovery_words(cx);
        let from = self.screen(cx);
        if from == Screen::Phrase {
            return;
        }
        self.put_words_away(cx);
        self.phrase_from = from;
        self.show(Screen::Phrase, cx);
    }

    #[cfg(not(feature = "recovery"))]
    pub fn back_up(&mut self, _cx: &mut Context<Self>) {}

    pub fn back_up_once_the_account_is_known(&mut self, cx: &mut Context<Self>) {
        match self.state.account {
            Some(Some(_)) => self.back_up(cx),
            Some(None) => {}
            None => self.back_up_due = true,
        }
    }

    #[cfg(feature = "recovery")]
    pub fn recovery_words_show(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let unasked = self.screen(cx) != Screen::Phrase;
        if unasked | self.phrase.is_some() {
            return;
        }
        self.clear_error(cx);
        let made = || backend::recovery::new_recovery_phrase().into();
        let words = self.phrase_not_added_yet.get_or_insert_with(made).clone();
        self.phrase = Some(words);
        self.shown_phrases_are_added = false;
        cx.notify();
        self.add_shown_words(true, cx);
    }

    /// `pressed` as the person asks for their words: at no other time does this device check that it is them.
    fn add_shown_words(&mut self, pressed: bool, cx: &mut Context<Self>) {
        let Some(account) = self.state.number().filter(|_| self.guest.is_none()) else {
            return;
        };
        if self.shown_phrases_are_added {
            return;
        }
        let (chain, network) = (self.seat.chain().to_owned(), self.seat.network().to_owned());
        let moving = self.key_move.as_ref().map(|moving| moving.ended.clone());
        let shown = self.phrase_not_added_yet.clone();
        let adding = self.adding_words(account, shown, moving, pressed);
        spawn_on_runtime(cx, adding, move |this, became, cx| {
            let here = (this.seat.chain() == chain) & (this.state.number() == Some(account));
            for (words, added) in became.settled {
                let added = added.map_err(|why| {
                    phrase!(words_you_wrote_down_do_not_open, network, why)
                });
                if here {
                    this.recovery_key_added(&words, added, cx);
                } else if let Err(said) = added {
                    cx.emit(AccountEvent::Failed(said));
                }
            }
            if let Some(why) = &became.waits {
                let why = why.english();
                tracing::info!(target: "ducktape::app", %why, "recovery words shown here wait for the network");
            }
            let waits = became.waits.is_some() | became.for_a_press.is_some();
            if let Some(why) = became.for_a_press {
                let said = phrase!(words_you_wrote_down_do_not_open_yet, network, why);
                cx.emit(AccountEvent::Failed(said));
            }
            let none_waits = !waits & this.phrase_not_added_yet.is_none();
            if here & none_waits {
                this.shown_phrases_are_added = true;
            }
            this.shown_phrases_unanswered |= here & became.waits.is_some();
        })
        .detach();
    }

    pub fn recovery_key_added(
        &mut self,
        words: &Secret,
        added: Result<(), Phrase>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        if self.phrase_not_added_yet.as_ref() == Some(words) {
            self.phrase_not_added_yet = None;
        }
        match added {
            Ok(()) => {
                self.elsewhere = Some((self.state.signer_key().to_owned(), true));
                self.tell_an_only_key(cx);
            }
            Err(said) if self.phrase.as_ref() == Some(words) => {
                self.phrase = None;
                self.fail(said, cx)
            }
            Err(said) => cx.emit(AccountEvent::Failed(said)),
        }
    }

    fn forget_shown_words(&mut self) {
        self.phrase_not_added_yet = None;
        self.shown_phrases_are_added = false;
        self.shown_phrases_unanswered = false;
    }

    pub fn phrase_close(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.screen(cx) == Screen::Phrase {
            self.show(self.phrase_from, cx);
        }
        self.put_words_away(cx);
    }

    fn put_words_away(&mut self, cx: &mut Context<Self>) {
        if self.phrase.take().is_some() {
            cx.notify();
        }
        self.clear_error(cx);
    }

    pub fn recover_show(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let shows = match self.screen(cx) {
            Screen::Account { .. } => Some(backend::Typed::ToJoin),
            Screen::Desk => self.state.retypes_words().map(backend::Typed::Again),
            _ => None,
        };
        if let Some(typed) = shows {
            self.show(Screen::Recover { typed }, cx);
        }
        self.clear_error(cx);
    }

    /// Where the words are typed that let this device, on the account already, approve as its person.
    pub fn approve_here_show(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.screen(cx) == Screen::Desk && self.state.number().is_some() {
            let typed = backend::Typed::ToApprove;
            self.show(Screen::Recover { typed }, cx);
        }
        self.clear_error(cx);
    }

    pub fn recover_cancel(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if let Screen::Recover { typed } = self.screen(cx) {
            self.drop_call(cx);
            self.show(
                match typed {
                    backend::Typed::Again(_) | backend::Typed::ToApprove => Screen::Desk,
                    backend::Typed::ToJoin => Screen::Account {
                        step: AccountStep::Name,
                    },
                },
                cx,
            );
        }
        self.clear_error(cx);
    }

    /// The words typed, folded to what BIP39 checks: for `recover_with`
    /// to join this device to the account they hold (`joined` lands
    /// it); `None` off the Recover step or with a call out.
    pub fn recover_submit(&mut self, phrase: String, cx: &mut Context<Self>) -> Option<Secret> {
        let _timed = timed();
        if !matches!(self.screen(cx), Screen::Recover { .. }) || self.state.busy {
            return None;
        }
        self.clear_error(cx);
        Some(zeroize::Zeroizing::new(
            normalize_bip39_case_and_whitespace(&phrase),
        ))
    }

    #[cfg(feature = "recovery")]
    fn adding_words(
        &self,
        account: u64,
        shown: Option<Secret>,
        moving: Option<async_channel::Receiver<()>>,
        pressed: bool,
    ) -> rt::Fut<'static, backend::ShownWords> {
        let (client, seat) = (self.client(), self.seat.clone());
        Box::pin(async move {
            if let Some(shown) = &shown {
                backend::recovery::keep_shown(seat.chain(), account, shown).await;
            }
            if let Some(ended) = moving {
                let _ = ended.recv().await;
            }
            backend::recovery::add_shown(&client, &seat, account, shown, pressed).await
        })
    }

    #[cfg(not(feature = "recovery"))]
    fn adding_words(
        &self,
        _account: u64,
        _shown: Option<Secret>,
        _moving: Option<async_channel::Receiver<()>>,
        _pressed: bool,
    ) -> rt::Fut<'static, backend::ShownWords> {
        Box::pin(std::future::ready(backend::ShownWords::default()))
    }

    #[cfg(feature = "recovery")]
    pub fn recover_with(&mut self, phrase: String, cx: &mut Context<Self>) {
        let Screen::Recover { typed } = self.screen(cx) else {
            return;
        };
        let Some(phrase) = self.recover_submit(phrase, cx) else {
            return;
        };
        if !backend::recovery::is_a_recovery_phrase(&phrase) {
            return self.fail(backend::recovery::not_a_recovery_phrase(&phrase), cx);
        }
        self.asks_its_computers(cx);
        let (client, network) = (self.client(), self.seat.clone());
        let call = match typed {
            backend::Typed::Again(retype) => {
                let work = async move {
                    backend::recovery::retype_recovery_key(&client, &network, &phrase).await
                };
                spawn_on_runtime(cx, work, move |this, retyped, cx| {
                    this.recovery_key_retyped(retype, retyped, cx)
                })
            }
            backend::Typed::ToApprove => {
                let work = async move {
                    backend::recovery::approve_here(&client, &network, &phrase).await
                };
                spawn_on_runtime(cx, work, |this, approves, cx| {
                    let said = phrase!(this_device_approves_as_you_now);
                    this.words_typed_on_the_desk(said, approves, cx)
                })
            }
            backend::Typed::ToJoin => {
                let work = async move {
                    backend::recovery::join_with_recovery_key(&client, &network, &phrase).await
                };
                spawn_on_runtime(cx, work, |this, joined, cx| this.joined(joined, cx))
            }
        };
        self.begin_call(call, cx);
    }

    pub fn recovery_key_retyped(
        &mut self,
        retype: backend::Retype,
        retyped: Result<(), Phrase>,
        cx: &mut Context<Self>,
    ) {
        let said = match retype {
            backend::Retype::OpenMessages => phrase!(your_recovery_words_open_your),
            backend::Retype::Move => phrase!(recovery_words_registered_again_same),
        };
        self.words_typed_on_the_desk(said, retyped, cx);
    }

    /// Back to the desk with `said`, or the reason in place: the words are still asked for then.
    pub fn words_typed_on_the_desk(
        &mut self,
        said: Phrase,
        done: Result<(), Phrase>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.call = None;
        self.edit(|state| state.busy = false, cx);
        match done {
            Ok(()) => {
                self.read_recovery_words(cx);
                if matches!(self.screen(cx), Screen::Recover { .. }) {
                    self.show(Screen::Desk, cx);
                }
                cx.emit(AccountEvent::Done(said));
            }
            Err(error) => self.fail(error, cx),
        }
    }

    pub fn link_start(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if !matches!(self.screen(cx), Screen::Account { .. }) || self.link.is_some() {
            return;
        }
        self.asks_its_computers(cx);
        self.edit(
            |state| {
                state.link = Linking::Asking;
                state.error.clear();
            },
            cx,
        );
        self.show(
            Screen::Account {
                step: AccountStep::Link,
            },
            cx,
        );
        let (client, network) = (self.client(), self.seat.clone());
        let work = async move { backend::join::ask_to_join(&client, &network).await };
        self.link = Some(spawn_on_runtime(cx, work, |this, asked, cx| {
            this.link_asked(asked, cx)
        }));
    }

    pub fn link_asked(&mut self, asked: Result<Landed, Unjoined>, cx: &mut Context<Self>) {
        let _timed = timed();
        match asked {
            Ok(landed) => {
                self.link_request = Some(landed.request());
                let (client, network) = (self.client(), self.seat.clone());
                let work = async move { backend::join::found(&client, &network, landed).await };
                self.link = Some(spawn_on_runtime(cx, work, |this, found, cx| {
                    this.link_found(found, cx)
                }));
            }
            Err(Unjoined::BeforeCodes) => {
                self.codes_taken(Err(Unjoined::BeforeCodes), cx);
                self.end_link(cx);
            }
            Err(why) => self.link_ended(why, cx),
        }
    }

    pub fn link_found(&mut self, found: Result<Joining, Unjoined>, cx: &mut Context<Self>) {
        let _timed = timed();
        match found {
            Ok(joining) => {
                let code = joining.code().to_string();
                self.edit(|state| state.link = Linking::Waiting(code, None), cx);
                self.link_wait(joining, cx);
            }
            Err(why) => self.link_ended(why, cx),
        }
    }

    fn link_wait(&mut self, joining: Joining, cx: &mut Context<Self>) {
        let (client, network) = (self.client(), self.seat.clone());
        let work = async move { backend::join::next(&client, &network, joining).await };
        self.link = Some(spawn_on_runtime(cx, work, |this, next, cx| {
            this.link_heard(next, cx)
        }));
    }

    pub fn link_heard(&mut self, next: Result<Next, Unjoined>, cx: &mut Context<Self>) {
        let _timed = timed();
        match next {
            Ok(Next::Again(joining, why)) => {
                let code = joining.code().to_string();
                self.edit(|state| state.link = Linking::Waiting(code, Some(why)), cx);
                self.link_wait(joining, cx);
            }
            Ok(Next::Joined(number, name)) => {
                self.link_request = None;
                self.end_link(cx);
                self.joined(Ok(Some((number, name.clone()))), cx);
                cx.emit(AccountEvent::Done(phrase!(
                    this_device_is_on_account,
                    name,
                    number
                )));
            }
            Err(why) => self.link_ended(why, cx),
        }
    }

    fn link_ended(&mut self, why: Unjoined, cx: &mut Context<Self>) {
        let unreached = backend::why_unreached(self.node());
        let why = match unreached.is_empty() {
            true => why,
            false => join::failed(unreached),
        };
        self.link = None;
        self.stop_asking(cx);
        self.edit(
            |state| state.link = Linking::Ended(state.link.code().to_owned(), why),
            cx,
        );
    }

    pub fn link_again(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.state.link == Linking::Asking {
            return;
        }
        self.link = None;
        self.stop_asking(cx);
        self.link_start(cx);
    }

    pub fn link_cancel(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.stop_asking(cx);
        self.end_link(cx);
    }

    fn stop_asking(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.link_request.take() else {
            return;
        };
        let (client, network) = (self.client(), self.seat.clone());
        let work = async move { backend::join::stop_asking(&client, &network, request).await };
        spawn_on_runtime(cx, work, |_, stopped, _| {
            if let Err(why) = stopped {
                let why = join::said(&why);
                let why = why.english();
                tracing::info!(target: "ducktape::app", %why, "the request to join still stands");
            }
        })
        .detach();
    }

    fn end_link(&mut self, cx: &mut Context<Self>) {
        self.link = None;
        self.edit(|state| state.link = Linking::Off, cx);
        if let Screen::Account {
            step: AccountStep::Link,
        } = self.screen(cx)
        {
            self.show(
                Screen::Account {
                    step: AccountStep::Name,
                },
                cx,
            );
        }
    }

    /// Another device or the recovery key added this one: the desk, under the account it is on now if the node said.
    pub fn joined(
        &mut self,
        joined: Result<Option<(u64, String)>, Phrase>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.call = None;
        self.edit(|state| state.busy = false, cx);
        match joined {
            Ok(account) => {
                self.edit(|state| state.account = account.map(Some), cx);
                if matches!(
                    self.screen(cx),
                    Screen::Account { .. } | Screen::Recover { .. }
                ) {
                    self.show(Screen::Desk, cx);
                }
                self.resolve(cx);
            }
            Err(error) => self.fail(self.told_by_the_reach(error), cx),
        }
    }

    pub fn passkey_create(&mut self, name: String, cx: &mut Context<Self>) {
        self.passkey_run(Some(name), cx);
    }

    pub fn passkey_sign_in(&mut self, cx: &mut Context<Self>) {
        self.passkey_run(None, cx);
    }

    fn passkey_run(&mut self, create: Option<String>, cx: &mut Context<Self>) {
        let Some(name) = self.passkey_begin(create, cx) else {
            return;
        };
        match name {
            // Whether passkeys work here is asked first: where they don't, no account is made for one.
            Some(name) => {
                let here = backend::passkey::here();
                self.passkey = Some(spawn_on_runtime(
                    cx,
                    here,
                    move |this, here, cx| match here {
                        Ok(()) => {
                            this.passkey = None;
                            this.make_account(name, true, cx);
                        }
                        Err(error) => this.passkey_failed(error, cx),
                    },
                ));
            }
            None => {
                let (client, network, pubkey) = (
                    self.client(),
                    self.seat.clone(),
                    self.state.signer_key().to_owned(),
                );
                let work = async move {
                    let account = backend::passkey::sign_in(&client, &network).await?;
                    Ok::<_, Phrase>((pubkey, account))
                };
                self.await_passkey(work, cx);
            }
        }
    }

    /// The account is this device's from here on, whatever comes of the passkey put on it next, which the person may
    /// still cancel.
    fn put_passkey_on(&mut self, account: (u64, String), cx: &mut Context<Self>) {
        self.notes_account(Some(account.clone()), cx);
        let made = account.clone();
        self.edit(|state| state.account = Some(Some(made)), cx);
        if self.passkey.is_some() {
            return;
        }
        let (client, network, pubkey) = (
            self.client(),
            self.seat.clone(),
            self.state.signer_key().to_owned(),
        );
        let work = async move {
            let (number, name) = &account;
            backend::passkey::add_to(&client, &network, *number, name).await?;
            Ok::<_, Phrase>((pubkey, Some(account)))
        };
        self.await_passkey(work, cx);
    }

    fn await_passkey(
        &mut self,
        work: impl Future<Output = Result<(String, Option<(u64, String)>), Phrase>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.passkey = Some(spawn_on_runtime(
            cx,
            work,
            |this, joined, cx| match joined {
                Ok((pubkey, account)) => this.passkey_done(pubkey, account, cx),
                Err(error) => this.passkey_failed(error, cx),
            },
        ));
    }

    fn passkey_begin(
        &mut self,
        create: Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<Option<String>> {
        let _timed = timed();
        if !matches!(self.screen(cx), Screen::Account { .. }) || self.state.busy {
            return None;
        }
        if self.state.signer_key().is_empty() {
            self.fail(phrase!(unlock_this_devices_key_first), cx);
            return None;
        }
        let name = create.as_deref().map(str::trim).map(str::to_owned);
        if name.as_deref() == Some("") {
            self.fail(phrase!(name_your_account_first), cx);
            return None;
        }
        self.asks_its_computers(cx);
        self.edit(
            |state| {
                state.busy = true;
                state.error.clear();
                state.passkey_waiting = true;
            },
            cx,
        );
        self.show(
            Screen::Account {
                step: AccountStep::Passkey,
            },
            cx,
        );
        Some(name)
    }

    pub fn passkey_cancel(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.end_passkey(cx);
        cx.emit(AccountEvent::Done(phrase!(passkey_step_cancelled)));
    }

    pub fn passkey_failed(&mut self, error: Phrase, cx: &mut Context<Self>) {
        let _timed = timed();
        self.end_passkey(cx);
        self.fail_unfelt(self.told_by_the_reach(error), cx);
    }

    /// The passkey made (or joined) the account: the desk.
    pub fn passkey_done(
        &mut self,
        pubkey: String,
        account: Option<(u64, String)>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.end_passkey(cx);
        if pubkey != self.state.signer_key() {
            return;
        }
        self.edit(|state| state.account = account.map(Some), cx);
        if matches!(self.screen(cx), Screen::Account { .. }) {
            self.arrived(cx);
        }
        self.resolve(cx);
    }

    fn end_passkey(&mut self, cx: &mut Context<Self>) {
        self.passkey = None;
        self.edit(
            |state| {
                state.busy = false;
                state.passkey_waiting = false;
            },
            cx,
        );
        if let Screen::Account {
            step: AccountStep::Passkey,
        } = self.screen(cx)
        {
            self.show(
                Screen::Account {
                    step: AccountStep::Name,
                },
                cx,
            );
        }
    }

    /// "Create account" from the desk: the account step, for a seated key.
    pub fn create_account(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.ask_passkeys(cx);
        self.ask_codes(cx);
        self.ask_invite(cx);
        if !self.state.signer_key().is_empty() {
            self.show(
                Screen::Account {
                    step: AccountStep::Name,
                },
                cx,
            );
        }
        self.clear_error(cx);
    }

    /// "Not now": the desk, without an account, and so from then on.
    pub fn create_later(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if matches!(self.screen(cx), Screen::Account { .. }) {
            if self.guest.is_none() {
                let node = self.node().to_owned();
                (self.known.clone()).update(cx, |known, cx| known.note_without_account(&node, cx));
            }
            self.show(Screen::Desk, cx);
        }
        self.clear_error(cx);
    }

    pub fn offers_passkeys(&self) -> bool {
        contract::os().passkeys().is_some() && self.state.passkeys_refused.is_none()
    }

    /// Whether a new account is first offered a passkey: one that only this
    /// device's key opens may be lost with it.
    pub fn passkey_first(&self) -> bool {
        self.state.keys_kept.may_go() && self.offers_passkeys()
    }

    pub fn told_before_a_new_account(&self, tongue: Tongue) -> Option<Words> {
        match &self.state.passkeys_refused {
            Some(why) => {
                let made_without = MADE_WITHOUT_A_PASSKEY.said(tongue);
                Some(Words::joined([why.said(tongue), made_without], " "))
            }
            None => self.passkey_first().then(|| KEY_MAY_GO.said(tongue)),
        }
    }

    pub fn uninvited(&self, tongue: Tongue) -> Option<Uninvited> {
        let network = self.seat.network();
        let opens_here = backend::READS_ACCESS;
        let about = match opens_here {
            true => say!(tongue, ask_someone_on_network_for, network),
            false => say!(tongue, ask_someone_on_network_for_one, network),
        };
        self.state.uninvited.then(|| Uninvited {
            title: say!(tongue, new_people_come_in_by),
            about,
            opens_here,
        })
    }

    /// What stands in place of a code where the network takes none.
    pub fn told_before_codes(&self, tongue: Tongue) -> Option<Words> {
        let network = self.seat.network();
        self.state
            .before_codes
            .then(|| say!(tongue, network_cant_add_this_device, network))
    }

    /// Enter on a new account's name.
    pub fn create_entered(&mut self, name: String, cx: &mut Context<Self>) {
        match self.passkey_first() {
            true => self.passkey_create(name, cx),
            false => self.create_submit(name, cx),
        }
    }

    /// A plain account named `name`, signed by the seated key.
    pub fn create_submit(&mut self, name: String, cx: &mut Context<Self>) {
        let _timed = timed();
        if !matches!(self.screen(cx), Screen::Account { .. }) || self.state.busy {
            return;
        }
        let name = name.trim().to_owned();
        if name.is_empty() {
            return self.fail(phrase!(type_name_others_will_see), cx);
        }
        self.asks_its_computers(cx);
        self.edit(
            |state| {
                state.busy = true;
                state.error.clear();
            },
            cx,
        );
        self.make_account(name, false, cx);
    }

    /// Asks the network for an account named `name` for the seated key, onto which a passkey goes next where `passkey`.
    /// The network may make it before any answer comes, so this call is no step's and no way off a step drops it: what
    /// comes of it is noted for that network, whatever is on screen or in hand by then.
    fn make_account(&mut self, name: String, passkey: bool, cx: &mut Context<Self>) {
        let (client, network) = (self.client(), self.seat.clone());
        let (node, chain, key) = (
            self.node().to_owned(),
            network.chain().to_owned(),
            self.state.signer_key().to_owned(),
        );
        let visits = self.guest.is_some();
        let work =
            async move { backend::identity::create_plain_account(&client, &network, &name).await };
        spawn_on_runtime(cx, work, move |this, made, cx| {
            let network_in_hand = chain == this.seat.chain();
            if !network_in_hand || key != this.state.signer_key() {
                // Leaving the network reset its steps. A lock did not, so what waits for this answer is let go.
                if network_in_hand {
                    if passkey && this.state.passkey_waiting {
                        this.end_passkey(cx);
                    } else {
                        this.edit(|state| state.busy = false, cx);
                    }
                }
                if let Ok(Signup::Account(account)) = made
                    && !visits
                {
                    this.notes_account_at(&node, key, Some(account), cx);
                }
                return;
            }
            if passkey && this.state.passkey_waiting {
                match made {
                    Ok(Signup::Account(account)) => return this.put_passkey_on(account, cx),
                    Ok(Signup::NeedsInvite) | Err(_) => this.end_passkey(cx),
                }
            }
            match made {
                Ok(Signup::NeedsInvite) => {
                    this.edit(
                        |state| {
                            state.busy = false;
                            state.uninvited = true;
                        },
                        cx,
                    );
                }
                Ok(Signup::Account(account)) => this.account_created(Ok(account), cx),
                Err(error) => this.account_created(Err(error), cx),
            }
        })
        .detach();
    }

    pub fn account_created(
        &mut self,
        created: Result<(u64, String), Missed>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.edit(|state| state.busy = false, cx);
        match created {
            Ok(account) => {
                self.notes_account(Some(account.clone()), cx);
                self.edit(|state| state.account = Some(Some(account)), cx);
                let to_join_another = Screen::Recover {
                    typed: backend::Typed::ToJoin,
                };
                if matches!(self.screen(cx), Screen::Account { .. })
                    || self.screen(cx) == to_join_another
                {
                    self.arrived(cx);
                    self.make_another_way_in(cx);
                }
            }
            Err(error) => {
                let error = account_error(self.seat.network(), error);
                self.fail(self.told_by_the_reach(error), cx);
            }
        }
    }

    fn make_another_way_in(&mut self, cx: &mut Context<Self>) {
        let key_may_go = self.state.keys_kept.may_go();
        let needs_another_way_in = key_may_go || self.state.passkeys_refused.is_some();
        if needs_another_way_in {
            self.back_up(cx);
        }
    }

    pub fn arrived(&mut self, cx: &mut Context<Self>) {
        self.show(Screen::Desk, cx);
        self.welcome(cx);
    }

    /// Help greets this account in front of what the desk opened before it.
    pub fn welcome(&mut self, cx: &mut Context<Self>) {
        self.edit(|state| state.welcome = true, cx);
        cx.emit(AccountEvent::Welcome);
    }

    /// Help asked for is just help.
    pub fn help_asked(&mut self, cx: &mut Context<Self>) {
        self.edit(|state| state.welcome = false, cx);
    }

    /// The layout step's Continue: `layout` saved for this device, and the
    /// desk. A press that lands after the step went (a lock) does nothing.
    pub fn layout_chosen(&mut self, layout: backend::Layout, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.screen(cx) != Screen::Layout {
            return;
        }
        self.prefs
            .update(cx, |prefs, cx| prefs.set_layout(layout, cx));
        self.show(Screen::Desk, cx);
    }

    /// The dialog opened (`Overlays::open`, by the account menu's row):
    /// what the last one held goes.
    pub fn approve_open(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.forget_approval(cx);
    }

    pub fn approve_closed(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.drop_call(cx);
        self.forget_approval(cx);
    }

    fn forget_approval(&mut self, cx: &mut Context<Self>) {
        self.approve_found = None;
        self.let_in = None;
        self.edit(|state| state.approve = Approving::default(), cx);
    }

    /// The code the new device shows, typed: the joining key it names.
    pub fn approve_find(&mut self, code: String, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.state.busy {
            return;
        }
        self.edit(
            |state| {
                state.busy = true;
                state.approve = Approving::Code(None);
            },
            cx,
        );
        let (client, network) = (self.client(), self.seat.clone());
        let work = async move { backend::join::find_request(&client, &network, &code).await };
        self.call = Some(spawn_on_runtime(cx, work, |this, found, cx| {
            this.approve_found(found, cx)
        }));
    }

    pub fn approve_found(&mut self, found: Result<Request, Unjoined>, cx: &mut Context<Self>) {
        let _timed = timed();
        self.call = None;
        self.edit(|state| state.busy = false, cx);
        match found {
            Ok(request) => {
                let fingerprint = request.fingerprint();
                self.let_in = None;
                self.approve_found = Some(request);
                self.edit(
                    |state| state.approve = Approving::Found(fingerprint, None),
                    cx,
                );
            }
            Err(why) => self.approve_failed(why, cx),
        }
    }

    /// This device's yes: consent it signs for the account.
    pub fn approve_confirm(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let (Some(request), Some(Some((account, _)))) =
            (self.approve_found.clone(), self.state.account.clone())
        else {
            return;
        };
        if self.state.busy {
            return;
        }
        let (client, network) = (self.client(), self.seat.clone());
        self.edit(|state| state.busy = true, cx);
        let work =
            async move { backend::join::approve(&client, &network, account, &request).await };
        self.call = Some(spawn_on_runtime(cx, work, move |this, sent, cx| {
            this.approve_sent(account, sent, cx)
        }));
    }

    pub fn approve_sent(
        &mut self,
        account: u64,
        sent: Result<(), Unjoined>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.call = None;
        self.edit(|state| state.busy = false, cx);
        let Some(request) = self.approve_found.clone() else {
            return;
        };
        let fingerprint = request.fingerprint();
        let step = match sent {
            Ok(()) => Approving::Sent(fingerprint),
            Err(why @ Unjoined::Spent) => return self.approve_failed(why, cx),
            Err(why) => Approving::Found(fingerprint, Some(why)),
        };
        let approved = matches!(step, Approving::Sent(_));
        self.edit(|state| state.approve = step, cx);
        if !approved {
            return crate::haptics::play(Haptic::Failed);
        }
        let (client, network) = (self.client(), self.seat.clone());
        let work = async move { backend::join::let_in(&client, &network, account, &request).await };
        self.let_in = Some(spawn_on_runtime(cx, work, |this, done, cx| {
            this.approve_done(done, cx)
        }));
    }

    pub fn approve_again(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.type_code(None, cx);
    }

    fn approve_failed(&mut self, why: Unjoined, cx: &mut Context<Self>) {
        crate::haptics::play(Haptic::Failed);
        self.type_code(Some(why), cx);
    }

    fn type_code(&mut self, why: Option<Unjoined>, cx: &mut Context<Self>) {
        self.approve_found = None;
        self.edit(|state| state.approve = Approving::Code(why), cx);
    }

    pub fn approve_done(&mut self, done: Result<(), Unjoined>, cx: &mut Context<Self>) {
        let _timed = timed();
        self.let_in = None;
        match done {
            Ok(()) => {
                crate::haptics::play(Haptic::Done);
                self.approve_found = None;
                self.elsewhere = Some((self.state.signer_key().to_owned(), true));
                self.edit(|state| state.approve = Approving::Added, cx);
            }
            Err(why) => self.approve_failed(why, cx),
        }
    }

    /// The state a test starts from: what the screens draw, the words the
    /// phrase screens show, and the request "Add a device…" found.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(
        &mut self,
        state: AccountState,
        phrase: Option<Secret>,
        found: Option<Request>,
        cx: &mut Context<Self>,
    ) {
        self.phrase = phrase;
        self.approve_found = found;
        self.edit(|current| *current = state, cx);
        cx.notify();
    }

    /// The account's keys as a test has them read: this device's alone.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_the_one_device(&mut self, cx: &mut Context<Self>) {
        self.elsewhere = Some((self.state.signer_key().to_owned(), false));
        cx.notify();
    }

    /// A sign-in call a test holds out, as a submit leaves it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_call(&mut self, call: Task<()>, cx: &mut Context<Self>) {
        self.call = Some(call);
        self.edit(|state| state.busy = true, cx);
    }

    /// The node and network a test's account is on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_network(&mut self, node: &str, network: &str, keyring: &str) {
        self.seed_client(backend::rpc_client(node), network, keyring);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn seed_client(&mut self, client: backend::RpcClient, network: &str, keyring: &str) {
        self.client = client;
        self.seat = self.keys.of(network, network);
        self.keyring = keyring.into();
    }
}

fn normalize_bip39_case_and_whitespace(raw: &str) -> String {
    raw.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn account_error(network: &str, missed: Missed) -> Phrase {
    match missed {
        Missed::Unanswered(_) => phrase!(cant_reach_network_s_node, network),
        Missed::Otherwise(why) => phrase!(network_didnt_create_account_why, network, why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_phrase_folds_whitespace_and_case() {
        assert_eq!(
            normalize_bip39_case_and_whitespace("  Canoe\n Pond\tFOREST  "),
            "canoe pond forest"
        );
    }

    #[gpui_kit::test]
    fn an_approval_is_felt_as_it_goes_through_and_as_it_fails(cx: &mut gpui_kit::TestAppContext) {
        use crate::contract::testing::haptics_played_for_test;
        let session = cx.update(super::super::tests::session);
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        haptics_played_for_test();
        account.update(cx, |account, cx| account.approve_done(Ok(()), cx));
        assert_eq!(haptics_played_for_test(), [Haptic::Done]);
        let refused = Err(Unjoined::Spent);
        account.update(cx, |account, cx| account.approve_done(refused, cx));
        assert_eq!(haptics_played_for_test(), [Haptic::Failed]);
    }

    #[cfg(feature = "recovery")]
    #[gpui_kit::test]
    fn words_join_only_once_this_devices_own_move_has_ended(cx: &mut gpui_kit::TestAppContext) {
        use futures::FutureExt as _;
        let session = cx.update(super::super::tests::session);
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        let words = Some("four words of it".to_owned().into());
        let mut adding = account.update(cx, |account, cx| {
            account.seed_network("", "pond", "a keyring");
            let key = backend::KeySeat::Open("05".repeat(32));
            account.edit(|state| state.key = key, cx);
            account.resolved("", &"05".repeat(32), Some((4, "ada".to_owned())), cx);
            let moving = account.key_move.as_ref().map(|moving| moving.ended.clone());
            account.adding_words(4, words, moving, true)
        });
        assert!((&mut adding).now_or_never().is_none(), "the move goes on");
        cx.run_until_parked();
        let became = adding.now_or_never().expect("the move has ended");
        assert!(became.waits.is_some() & became.settled.is_empty());
    }

    #[cfg(feature = "recovery")]
    fn on_the_page_with_no_node(
        chain: &str,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (Entity<Account>, impl Fn() -> Vec<String> + use<>) {
        let session = cx.update(super::super::tests::session);
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        account.update(cx, |account, cx| {
            account.seed_network("", chain, "");
            let key = backend::KeySeat::Open("05".repeat(32));
            account.edit(|state| state.key = key, cx);
            account.resolved("", &"05".repeat(32), Some((4, "ada".to_owned())), cx);
            account.back_up(cx);
        });
        cx.run_until_parked();
        let slot = format!("host-secret:recovery-words:{chain}:4");
        let kept = move || {
            let kept = crate::contract::testing::secrets_kept().remove(&slot);
            let kept = String::from_utf8(kept.unwrap_or_default()).expect("words");
            kept.lines().map(str::to_owned).collect()
        };
        (account, kept)
    }

    #[cfg(feature = "recovery")]
    fn shown_words(account: &Entity<Account>, cx: &mut gpui_kit::TestAppContext) -> String {
        account.update(cx, Account::recovery_words_show);
        let words = account.read_with(cx, |account, _| {
            assert!(!account.get().busy);
            assert!(account.get().error.is_empty());
            account.phrase().map(|words| words.as_str().to_owned())
        });
        cx.run_until_parked();
        words.expect("shown at the press")
    }

    #[cfg(feature = "recovery")]
    #[gpui_kit::test]
    fn words_show_at_the_press_with_no_node_and_wait_here_for_their_account(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (account, kept) = on_the_page_with_no_node("words-wait", cx);
        assert!(kept().is_empty(), "made before they were asked for");
        let first = shown_words(&account, cx);
        assert_eq!(kept(), std::slice::from_ref(&first));
        assert_eq!(shown_words(&account, cx), first, "replaced under the pen");
        account.update(cx, |account, cx| {
            account.phrase_close(cx);
            assert!(account.phrase().is_none());
            account.back_up(cx);
        });
        assert_eq!(
            shown_words(&account, cx),
            first,
            "a second paper while the first opens nothing yet"
        );
        account.update(cx, |account, cx| {
            account.phrase_close(cx);
            account.forget_shown_words();
            account.back_up(cx);
        });
        let next_run = shown_words(&account, cx);
        assert_ne!(next_run, first);
        assert_eq!(kept(), [first, next_run.clone()]);
        let on_the_page: Secret = next_run.clone().into();
        account.update(cx, |account, cx| {
            account.recovery_key_added(&on_the_page, Ok(()), cx);
            assert!(account.phrase().is_some(), "gone from under the pen");
            account.phrase_close(cx);
            account.back_up(cx);
        });
        assert_ne!(shown_words(&account, cx), next_run, "shown twice");
    }

    #[cfg(feature = "recovery")]
    #[gpui_kit::test]
    fn words_whose_add_went_unanswered_are_added_again_at_the_next_block(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (account, _) = on_the_page_with_no_node("words-asked-again", cx);
        let unanswered = |cx: &mut gpui_kit::TestAppContext| {
            account.read_with(cx, |account, _| account.shown_phrases_unanswered)
        };
        assert!(!unanswered(cx), "nothing was shown yet");
        shown_words(&account, cx);
        assert!(unanswered(cx));
        account.update(cx, Account::resolve_unanswered);
        assert!(!unanswered(cx), "the next block asked nothing");
        cx.run_until_parked();
        assert!(unanswered(cx), "given up after a second try");
    }

    #[cfg(feature = "recovery")]
    #[gpui_kit::test]
    fn words_the_network_turned_down_are_taken_from_the_page_or_told_of_after_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::{cell::RefCell, rc::Rc};
        let (account, _) = on_the_page_with_no_node("words-refused", cx);
        let told = Rc::new(RefCell::new(Vec::new()));
        let heard = told.clone();
        cx.update(|cx| {
            cx.subscribe(&account, move |_, event: &AccountEvent, _| {
                if let AccountEvent::Failed(said) = event {
                    heard.borrow_mut().push(said.clone());
                }
            })
            .detach()
        });
        let no = || Err(Phrase::as_is("no"));
        let first: Secret = shown_words(&account, cx).into();
        account.update(cx, |account, cx| {
            account.recovery_key_added(&"an older paper".to_owned().into(), no(), cx);
            assert_eq!(account.phrase(), Some(&first), "another paper's refusal");
            assert_eq!(account.phrase_not_added_yet.as_ref(), Some(&first));
        });
        cx.run_until_parked();
        assert_eq!(told.borrow().len(), 1);
        account.update(cx, |account, cx| {
            account.recovery_key_added(&first, no(), cx);
            assert!(account.phrase().is_none());
            assert_eq!(account.get().error, Phrase::as_is("no"));
        });
        cx.run_until_parked();
        assert_eq!(told.borrow().len(), 1, "said twice");
        let second: Secret = shown_words(&account, cx).into();
        assert_ne!(second, first);
        account.update(cx, |account, cx| {
            account.phrase_close(cx);
            account.recovery_key_added(&second, no(), cx);
        });
        cx.run_until_parked();
        assert_eq!(told.borrow().len(), 2);
    }

    #[test]
    fn the_account_is_checked_until_the_key_is_open_and_the_node_has_answered() {
        use backend::KeySeat;
        let open = || KeySeat::Open("ab".into());
        let ada = Some(Some((7, "ada".to_string())));
        let cases = [
            (KeySeat::Opening, None, Standing::Checking),
            (KeySeat::Opening, ada.clone(), Standing::Checking),
            (open(), None, Standing::Checking),
            (open(), Some(None), Standing::NoAccount),
            (open(), ada.clone(), Standing::Account(7, "ada".into())),
            (KeySeat::Closed, None, Standing::SignedOut),
            (KeySeat::Locked, ada, Standing::SignedOut),
            (KeySeat::Password, None, Standing::SignedOut),
            (
                KeySeat::Failed(Phrase::as_is("no").into()),
                None,
                Standing::SignedOut,
            ),
        ];
        for (key, account, standing) in cases {
            let state = AccountState {
                key: key.clone(),
                account: account.clone(),
                ..AccountState::default()
            };
            assert_eq!(state.standing(), standing, "{key:?} {account:?}");
        }
    }

    #[test]
    fn whoever_came_by_a_link_that_only_reads_has_no_account_whatever_this_device_holds() {
        for key in [
            backend::KeySeat::Closed,
            backend::KeySeat::Open("ab".into()),
        ] {
            let state = AccountState {
                key: key.clone(),
                account: Some(Some((7, "ada".to_string()))),
                reads_only: true,
                ..AccountState::default()
            };
            assert_eq!(state.standing(), Standing::ReadsOnly, "{key:?}");
        }
    }

    #[test]
    fn a_guest_stands_by_the_home_key_it_signs_with() {
        let visiting = |home_signs, account| AccountState {
            key: backend::KeySeat::Closed,
            account,
            guest_signs_with_home_key: home_signs,
            ..AccountState::default()
        };
        let issued = Some(Some((9, "ada@home".to_string())));
        let cases = [
            (
                true,
                issued.clone(),
                Standing::Account(9, "ada@home".into()),
            ),
            (true, None, Standing::Checking),
            (true, Some(None), Standing::Checking),
            (false, issued, Standing::SignedOut),
            (false, None, Standing::SignedOut),
        ];
        for (home_signs, account, standing) in cases {
            let state = visiting(home_signs, account.clone());
            assert_eq!(state.standing(), standing, "{home_signs} {account:?}");
        }
    }

    /// A network's account step with this device's key open, on a node that the test plays at `node`.
    async fn at_the_account_step(
        node: &tokio::net::TcpListener,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (Entity<Account>, Entity<Slice<Screen>>, String) {
        let origin = format!("http://{}", node.local_addr().unwrap());
        let endpoint = backend::RecentEndpoint {
            url: origin.clone(),
            network: "testkit".into(),
            genesis: Some([0; 32]),
            ..Default::default()
        };
        backend::note_endpoint(endpoint, None);
        let session = cx.update(super::super::tests::session);
        let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
        super::super::node_tests::a_key_opened_at(&origin, None, &account, cx).await;
        let step = AccountStep::Name;
        screen.update(cx, |screen, cx| screen.set(Screen::Account { step }, cx));
        (account, screen, origin)
    }

    /// The node's two answers that the asking key is on account 7, named ada: asking it for that name comes to that
    /// account. The node is gone after them.
    async fn answers_account_seven(node: tokio::net::TcpListener) {
        let card = identity::Card {
            name: "ada".into(),
            avatar: None,
            bio: None,
            updated_at: 0,
        };
        let account = identity::Account {
            number: 7,
            card,
            control: identity::Control::User { keys: Vec::new() },
        };
        let number = identity::Reply::Number(Some(7));
        super::super::tests::a_query_answered(&node, &number).await;
        let account = identity::Reply::Account(Some(account));
        super::super::tests::a_query_answered(&node, &account).await;
    }

    fn ada() -> Option<Option<(u64, String)>> {
        Some(Some((7, "ada".to_owned())))
    }

    #[gpui_kit::test]
    async fn an_invite_that_ends_while_naming_an_account_leads_back_to_opening_one(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::super::node_tests::on_no_account_where_people_come_by_invite;
        use super::super::tests::{a_query_answered, a_query_answered_by};
        use futures::StreamExt as _;
        cx.executor().allow_parking();
        crate::contract::testing::passkeys_for_test(Some(Ok(())));
        for passkey in [false, true] {
            let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"))
                .await
                .unwrap();
            let (account, screen, origin) = at_the_account_step(&node, cx).await;
            #[cfg(feature = "reach")]
            assert!(backend::note_access(
                &origin,
                super::super::node_tests::access_to(8)
            ));
            account.update(cx, |account, cx| {
                assert!(account.uninvited(Tongue::ENGLISH).is_none());
                if passkey {
                    account.passkey_create("ada".into(), cx);
                } else {
                    account.create_submit("ada".into(), cx);
                }
            });
            let (told, mut ended) = futures::channel::mpsc::unbounded();
            let _observing = cx.update(|cx| {
                cx.observe(&account, move |account, cx| {
                    let state = account.read(cx).get();
                    if !state.busy {
                        let _ = told.unbounded_send(state.uninvited);
                    }
                })
            });
            on_runtime(async {
                #[cfg(feature = "reach")]
                a_query_answered(&node, &identity::Reply::Number(None)).await;
                a_query_answered(&node, &identity::Reply::Number(None)).await;
                a_query_answered_by(&node, on_no_account_where_people_come_by_invite).await;
            })
            .await;
            assert_eq!(ended.next().await, Some(true));
            account.read_with(cx, |account, cx| {
                assert!(matches!(
                    screen.read(cx).get(),
                    Screen::Account {
                        step: AccountStep::Name
                    }
                ));
                assert!(!account.get().passkey_waiting);
                assert!(account.get().error.is_empty());
                assert_eq!(account.known.read(cx).get().account_at(&origin), None);
                let en = account.uninvited(Tongue::ENGLISH).unwrap();
                let ko = account.uninvited(Tongue::brought("ko")).unwrap();
                assert_eq!(en.opens_here, backend::READS_ACCESS);
                if en.opens_here {
                    assert!(en.about.as_str().contains("new invite link"));
                    assert!(ko.about.as_str().contains("새 초대 링크"));
                } else {
                    assert!(en.about.as_str().contains("Ducktape app"));
                    assert!(ko.about.as_str().contains("Ducktape 앱"));
                }
            });
            #[cfg(feature = "reach")]
            {
                let held = backend::held_access().into_iter().find(|a| a.url == origin);
                assert!(held.unwrap().pass.invite.is_none());
                let mut fresh = super::super::node_tests::access_to(8);
                fresh.invite = Some([6; 32]);
                assert!(backend::note_access(&origin, fresh));
                account.update(cx, |account, cx| account.come_to(true, cx));
                on_runtime(async {
                    a_query_answered_by(&node, on_no_account_where_people_come_by_invite).await;
                    a_query_answered(&node, &identity::Reply::Number(Some(2))).await;
                })
                .await;
                assert_eq!(ended.next().await, Some(false));
            }
        }
        crate::contract::testing::passkeys_for_test(None);
    }

    #[gpui_kit::test]
    async fn not_now_pressed_while_an_account_is_made_leaves_it_to_arrive(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use futures::StreamExt as _;
        cx.executor().allow_parking();
        let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
        let node = node.await.unwrap();
        let (account, screen, origin) = at_the_account_step(&node, cx).await;
        account.update(cx, |account, cx| {
            account.create_submit("ada".into(), cx);
            account.create_later(cx);
        });
        let still_out = account.read_with(cx, |account, _| account.get().busy);
        assert!(still_out, "Not now dropped the call that makes the account");
        let (told, mut arrived) = futures::channel::mpsc::unbounded();
        let _observing = cx.update(|cx| {
            cx.observe(&account, move |account, cx| {
                if !account.read(cx).get().busy {
                    let _ = told.unbounded_send(account.read(cx).get().account.clone());
                }
            })
        });
        on_runtime(answers_account_seven(node)).await;
        assert_eq!(arrived.next().await, Some(ada()));
        let shown = screen.read_with(cx, |screen, _| *screen.get());
        assert!(matches!(shown, Screen::Desk | Screen::Layout), "{shown:?}");
        account.read_with(cx, |account, cx| {
            let known = account.known.read(cx).get();
            assert_eq!(known.account_at(&origin), Some(7));
            assert!(!known.without_account(&origin), "it opens as one with none");
        });
    }

    #[gpui_kit::test]
    async fn an_account_is_noted_for_its_network_though_that_is_no_longer_in_hand(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use futures::StreamExt as _;
        cx.executor().allow_parking();
        let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
        let node = node.await.unwrap();
        let (account, _, origin) = at_the_account_step(&node, cx).await;
        let known = account.read_with(cx, |account, _| account.known.clone());
        let (told, mut noted) = futures::channel::mpsc::unbounded();
        let _observing = cx.update(|cx| {
            cx.observe(&known, move |known, cx| {
                if let Some(number) = known.read(cx).get().account_at(&origin) {
                    let _ = told.unbounded_send(number);
                }
            })
        });
        account.update(cx, |account, cx| {
            account.create_submit("ada".into(), cx);
            account.leave_network(cx);
        });
        on_runtime(answers_account_seven(node)).await;
        assert_eq!(noted.next().await, Some(7));
        let shown = account.read_with(cx, |account, _| account.get().account.clone());
        assert_eq!(shown, None, "shown on a network it is not of");
    }

    /// A locked key signs nothing, so the call ends; the key step must not draw it still out.
    #[gpui_kit::test]
    async fn a_key_locked_while_its_account_is_made_leaves_nothing_waiting(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
        let node = node.await.unwrap();
        let (account, _, _) = at_the_account_step(&node, cx).await;
        account.update(cx, |account, cx| {
            // With nobody at it, a locked key asks the node nothing of its own.
            account.leave_unattended();
            account.create_submit("ada".into(), cx);
            account.lock(cx);
        });
        cx.run_until_parked();
        let state = account.read_with(cx, |account, _| account.get().clone());
        assert_eq!((state.signer_key(), state.busy), ("", false));
    }

    /// The account a passkey was asked for is made before the passkey is: it stays where the passkey comes to nothing.
    #[gpui_kit::test]
    async fn an_account_stays_though_the_passkey_asked_with_it_failed(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use futures::StreamExt as _;
        cx.executor().allow_parking();
        crate::contract::testing::passkeys_for_test(Some(Ok(())));
        let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
        let node = node.await.unwrap();
        let (account, _, origin) = at_the_account_step(&node, cx).await;
        account.update(cx, |account, cx| account.passkey_create("ada".into(), cx));
        let (told, mut ended) = futures::channel::mpsc::unbounded();
        let _observing = cx.update(|cx| {
            cx.observe(&account, move |account, cx| {
                if !account.read(cx).get().passkey_waiting {
                    let _ = told.unbounded_send(account.read(cx).get().account.clone());
                }
            })
        });
        on_runtime(answers_account_seven(node)).await;
        assert_eq!(ended.next().await, Some(ada()));
        account.update(cx, |account, cx| account.create_later(cx));
        account.read_with(cx, |account, cx| {
            assert_eq!(account.get().account, ada());
            assert_eq!(account.known.read(cx).get().account_at(&origin), Some(7));
        });
        crate::contract::testing::passkeys_for_test(None);
    }

    #[gpui_kit::test]
    fn where_passkeys_do_not_work_no_account_is_made_for_one(cx: &mut gpui_kit::TestAppContext) {
        let not_here = Phrase::as_is("Not at this address.");
        crate::contract::testing::passkeys_for_test(Some(Err(not_here.clone())));
        let session = cx.update(super::super::tests::session);
        let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
        account.update(cx, |account, cx| {
            account.seed_network("http://127.0.0.1:9", "pond", "");
            let key = backend::KeySeat::Open("05".repeat(32));
            account.edit(|state| state.key = key, cx);
        });
        let step = AccountStep::Name;
        screen.update(cx, |screen, cx| screen.set(Screen::Account { step }, cx));
        account.update(cx, |account, cx| account.passkey_create("ada".into(), cx));
        cx.run_until_parked();
        let state = account.read_with(cx, |account, _| account.get().clone());
        assert_eq!((state.error, state.busy), (not_here, false));
        crate::contract::testing::passkeys_for_test(None);
    }
}
