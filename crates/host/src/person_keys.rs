//! [`PersonKeys`] as `phone/ios/PersonKeys.swift` has them of the security chip, in the iPhone's app and in the library a
//! Mac's app loads, over the C functions it exports. Each may wait for the chip or for the person, so it runs on a thread
//! of its own:
//! - `checks()`: the sum of what the device checks its person by: 1 a finger, 2 a face, 4 its passcode; 8 where it has
//!   no passcode yet.
//! - `choice()`: what they chose of it, and `choose(choice)` keeps another: the sum of 1 they chose, 2 the passcode is
//!   asked for first, 4 the passcode opens no key made from now on, and 8 the app opens without asking. `choice` adds 16
//!   where somebody was found here before.
//! - `make(by passcode, scheme, key, key length, sealed, sealed length)`: `*scheme` is `abi::Scheme`'s number. A P-256 key
//!   comes as its uncompressed point.
//! - `checked(scheme, key by passcode, sealed, length, by passcode, stands, why, signs, ended)`: asks the person, unless
//!   they were found within `stands` seconds; the passcode straight away where the second `by passcode` says so. `*signs`
//!   then signs until it is let go, or `*ended` says why nothing does: 1 it was not them, 2 the device checks nobody for
//!   now, 3 the chip has the key no more, 4 anything else, 5 the system ended the question itself, 6 they let it be. A
//!   null `sealed` asks for nothing to sign, and `*signs` stays null.
//! - `sign(signs, message, length, signature, signature length)`: a P-256 key signs the message's SHA-256 and answers 64
//!   bytes, R then S.
//! - `let_go(signs)`, once.
//! - `make`, `checked` and `sign` answer null when done, else a sentence from `strdup` that the caller frees with
//!   `free`; what it hands over is from `malloc`, and the caller frees it.
#![allow(unsafe_code, reason = "the C ABI to the Swift that asks the chip")]

use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;

use crate::contract::{
    CheckChosen, CheckHere, CheckWay, PersonKey, PersonKeys, Question, Unchecked,
};
use abi::Scheme;
use base64::Engine as _;
use noded_client::{SignError, Signer};
use sha2::{Digest as _, Sha256};

pub type Checks = unsafe extern "C" fn() -> u8;
pub type Choice = unsafe extern "C" fn() -> u8;
pub type Choose = unsafe extern "C" fn(u8);
pub type Make = unsafe extern "C" fn(
    u8,
    *mut u8,
    *mut *mut u8,
    *mut usize,
    *mut *mut u8,
    *mut usize,
) -> *mut c_char;
pub type Checked = unsafe extern "C" fn(
    u8,
    u8,
    *const u8,
    usize,
    u8,
    f64,
    *const c_char,
    *mut *mut c_void,
    *mut u8,
) -> *mut c_char;
pub type Sign =
    unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut *mut u8, *mut usize) -> *mut c_char;
pub type LetGo = unsafe extern "C" fn(*mut c_void);

unsafe extern "C" {
    fn free(pointer: *mut c_void);
}

/// The functions, as the contract above has them.
#[derive(Clone, Copy)]
pub struct Exports {
    pub checks: Checks,
    pub choice: Choice,
    pub choose: Choose,
    pub make: Make,
    pub checked: Checked,
    pub sign: Sign,
    pub let_go: LetGo,
}

/// The device they run on.
#[derive(Clone, Copy)]
pub enum Device {
    /// Whose launcher has a lock over the app.
    IPhone,
    Mac,
}

#[derive(Clone, Copy)]
pub struct Swift {
    device: Device,
    c: Exports,
}

impl Swift {
    /// # Safety
    /// The functions keep the contract above for as long as this, or a signer of its, is used.
    pub const unsafe fn new(device: Device, c: Exports) -> Self {
        Self { device, c }
    }

    fn now(&self) -> CheckHere {
        // SAFETY: as `new` was promised.
        let (checks, choice) = unsafe { ((self.c.checks)(), (self.c.choice)()) };
        let body = match checks {
            checks if checks & FACE != 0 => Some(CheckWay::Face),
            checks if checks & FINGER != 0 => Some(CheckWay::Finger),
            _ => None,
        };
        let passcode = (checks & PASSCODE != 0).then_some(CheckWay::Passcode);
        let first = body.filter(|_| choice & BY_PASSCODE == 0);
        let chosen = CheckChosen {
            way: first.unwrap_or_default(),
            // what a face alone opens is for a device that has one to look at
            passcode_approves: first.is_none() || choice & BODY_ALONE == 0,
            at_open: match self.device {
                Device::IPhone => Some(choice & OPENS_UNASKED == 0),
                Device::Mac => None,
            },
        };
        CheckHere {
            ways: body.into_iter().chain(passcode).collect(),
            wants_passcode: checks & WANTS_PASSCODE != 0,
            device: match self.device {
                Device::IPhone => "iPhone",
                Device::Mac => "Mac",
            }
            .to_owned(),
            chosen,
            is_chosen: choice & CHOSEN != 0,
            has_found: choice & HAS_FOUND != 0,
            keys: Vec::new(),
        }
    }

    fn chose(&self, chosen: &CheckChosen) {
        let bits = [
            (CHOSEN, true),
            (BY_PASSCODE, chosen.way == CheckWay::Passcode),
            (BODY_ALONE, !chosen.passcode_approves),
            (OPENS_UNASKED, chosen.at_open == Some(false)),
        ];
        let choice = (bits.iter()).fold(0, |sum, (bit, is_on)| sum | if *is_on { *bit } else { 0 });
        // SAFETY: as `new` was promised.
        unsafe { (self.c.choose)(choice) };
    }

    fn made(&self, by_passcode: bool) -> Result<PersonKey, Unchecked> {
        let mut scheme = 0;
        let (mut key, mut sealed) = (Handed::none(), Handed::none());
        // SAFETY: each pointer is a place of this call's own.
        said(unsafe {
            (self.c.make)(
                u8::from(by_passcode),
                &mut scheme,
                &mut key.bytes,
                &mut key.length,
                &mut sealed.bytes,
                &mut sealed.length,
            )
        })
        .map_err(Unchecked::Failed)?;
        let (key, sealed) = (key.read(), sealed.read());
        let made = match scheme {
            P256 => compressed(&key).map(|public| (Scheme::Secp256r1, public)),
            ML_DSA_65 => Some((Scheme::MlDsa65, key)),
            _ => None,
        };
        let (scheme, public) = made.ok_or_else(|| {
            let kind = format!("The chip made a key of a kind this app does not know ({scheme}).");
            Unchecked::Failed(kind)
        })?;
        Ok(PersonKey {
            scheme,
            public,
            sealed,
            by_passcode,
        })
    }

    /// What signs with `key` once the person was found, and nothing where there is none.
    fn asked(
        &self,
        key: Option<&PersonKey>,
        question: Question,
    ) -> Result<Option<Held>, Unchecked> {
        let why = CString::new(question.why).map_err(|nul| Unchecked::Failed(nul.to_string()))?;
        let (mut signs, mut ended) = (null_mut(), 0);
        let (sealed, length) =
            key.map_or((null(), 0), |key| (key.sealed.as_ptr(), key.sealed.len()));
        // SAFETY: `sealed` and `why` live for the call, and the last two are places of this call's own.
        let refused = said(unsafe {
            (self.c.checked)(
                key.map_or(0, |key| key.scheme as u8),
                key.map_or(0, |key| u8::from(key.by_passcode)),
                sealed,
                length,
                u8::from(question.by_passcode),
                question.stands.as_secs_f64(),
                why.as_ptr(),
                &mut signs,
                &mut ended,
            )
        });
        refused.map_err(|why| match ended {
            1 => Unchecked::Refused,
            2 => Unchecked::LockedOut,
            3 => Unchecked::Gone,
            5 => Unchecked::CutShort,
            6 => Unchecked::LetBe,
            _ => Unchecked::Failed(why),
        })?;
        Ok((!signs.is_null()).then(|| Held {
            signs,
            sign: self.c.sign,
            let_go: self.c.let_go,
        }))
    }
}

const FINGER: u8 = 1;
const FACE: u8 = 2;
const PASSCODE: u8 = 4;
const WANTS_PASSCODE: u8 = 8;

const CHOSEN: u8 = 1;
const BY_PASSCODE: u8 = 2;
const BODY_ALONE: u8 = 4;
const OPENS_UNASKED: u8 = 8;
const HAS_FOUND: u8 = 16;

const P256: u8 = Scheme::Secp256r1 as u8;
const ML_DSA_65: u8 = Scheme::MlDsa65 as u8;

impl PersonKeys for Swift {
    fn now(&self) -> rt::Fut<'static, CheckHere> {
        let chip = *self;
        Box::pin(async move {
            let now = rt::task::blocking(move || chip.now()).await;
            now.unwrap_or_default()
        })
    }

    fn choose(&self, chosen: CheckChosen) -> rt::Fut<'static, ()> {
        let chip = *self;
        Box::pin(async move {
            // a thread that is gone keeps nothing, and the app goes on as it was chosen before
            let _ = rt::task::blocking(move || chip.chose(&chosen)).await;
        })
    }

    fn make(&self, by_passcode: bool) -> rt::Fut<'static, Result<PersonKey, Unchecked>> {
        let chip = *self;
        Box::pin(async move {
            let made = rt::task::blocking(move || chip.made(by_passcode)).await;
            made.unwrap_or_else(|lost| Err(Unchecked::Failed(lost.to_string())))
        })
    }

    fn checked(
        &self,
        key: &PersonKey,
        question: Question,
    ) -> rt::Fut<'static, Result<Arc<dyn Signer>, Unchecked>> {
        let (chip, key) = (*self, key.clone());
        Box::pin(async move {
            let (scheme, public) = (key.scheme, key.public.clone());
            let held = rt::task::blocking(move || chip.asked(Some(&key), question)).await;
            let held = held.unwrap_or_else(|lost| Err(Unchecked::Failed(lost.to_string())));
            let none = || Unchecked::Failed("The chip handed nothing over to sign with.".into());
            let signer: Arc<dyn Signer> = Arc::new(ThePerson {
                scheme,
                public,
                held: Arc::new(held?.ok_or_else(none)?),
            });
            Ok(signer)
        })
    }

    fn finds(&self, question: Question) -> rt::Fut<'static, Result<(), Unchecked>> {
        let chip = *self;
        Box::pin(async move {
            let asked = rt::task::blocking(move || chip.asked(None, question)).await;
            let asked = asked.unwrap_or_else(|lost| Err(Unchecked::Failed(lost.to_string())));
            asked.map(drop)
        })
    }
}

/// What signs once the person was checked, until nobody holds it.
struct Held {
    signs: *mut c_void,
    sign: Sign,
    let_go: LetGo,
}

// SAFETY: Swift's object holds the chip's key and the check that opened it, both of which any thread may use.
unsafe impl Send for Held {}
// SAFETY: as above.
unsafe impl Sync for Held {}

impl Held {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        let mut signature = Handed::none();
        // SAFETY: `signs` is held until `drop`, `message` lives for the call, and the rest is a place of this call's own.
        said(unsafe {
            (self.sign)(
                self.signs,
                message.as_ptr(),
                message.len(),
                &mut signature.bytes,
                &mut signature.length,
            )
        })?;
        Ok(signature.read())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: handed over by `checked`, let go once, here.
        unsafe { (self.let_go)(self.signs) };
    }
}

struct ThePerson {
    scheme: Scheme,
    public: Vec<u8>,
    held: Arc<Held>,
}

impl Signer for ThePerson {
    fn scheme(&self) -> Scheme {
        self.scheme
    }

    fn public_key(&self) -> Vec<u8> {
        self.public.clone()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        let asked = match self.scheme {
            Scheme::Secp256r1 => Asked::assertion(namespace, message),
            _ => Asked::plain(namespace, message),
        };
        let held = self.held.clone();
        Box::pin(async move {
            let signed = rt::task::blocking(move || {
                let signature = held.sign(&asked.signed);
                signature.map(|signature| asked.proof(signature))
            });
            let signed = signed.await.unwrap_or_else(|lost| Err(lost.to_string()));
            signed.map_err(|why| SignError(phrase!(this_device_could_not_check_you, why)))
        })
    }
}

/// What the chip signs, and for a P-256 key what a network reads beside it: the scheme is a passkey's, whose proof is a
/// browser's assertion.
struct Asked {
    signed: Vec<u8>,
    assertion: Option<([u8; 37], String)>,
}

impl Asked {
    fn plain(namespace: &[u8], message: &[u8]) -> Self {
        Self {
            signed: commonware_utils::union_unique(namespace, message),
            assertion: None,
        }
    }

    fn assertion(namespace: &[u8], message: &[u8]) -> Self {
        // no site asked, so none is named; then that the person is there and was checked, and a count nobody keeps
        const THERE_AND_CHECKED: u8 = 0b101;
        let mut authenticator = [0; 37];
        authenticator[32] = THERE_AND_CHECKED;
        let challenge = keyscheme::webauthn_challenge(namespace, message);
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(challenge);
        let client = format!(r#"{{"type":"webauthn.get","challenge":"{challenge}"}}"#);
        Self {
            signed: [&authenticator[..], &Sha256::digest(&client)].concat(),
            assertion: Some((authenticator, client)),
        }
    }

    fn proof(&self, signature: Vec<u8>) -> Vec<u8> {
        match &self.assertion {
            Some((authenticator, client)) => {
                keyscheme::webauthn_proof(authenticator, client.as_bytes(), &signature)
            }
            None => signature,
        }
    }
}

/// The point as a network names it: its first half, and whether the second is odd.
fn compressed(point: &[u8]) -> Option<Vec<u8>> {
    let [4, halves @ ..] = point else {
        return None;
    };
    let (x, y) = halves.split_at_checked(32)?;
    let is_a_half = y.len() == 32;
    let odd = y.last().filter(|_| is_a_half)? & 1;
    Some([&[2 | odd], x].concat())
}

struct Handed {
    bytes: *mut u8,
    length: usize,
}

impl Handed {
    fn none() -> Self {
        Self {
            bytes: null_mut(),
            length: 0,
        }
    }

    fn read(&self) -> Vec<u8> {
        match self.bytes.is_null() {
            true => Vec::new(),
            // SAFETY: non-null, `length` bytes that Swift wrote and this owns.
            false => unsafe { std::slice::from_raw_parts(self.bytes, self.length) }.to_vec(),
        }
    }
}

impl Drop for Handed {
    fn drop(&mut self) {
        // SAFETY: null, or allocated by `malloc` and freed once, here.
        unsafe { free(self.bytes.cast()) };
    }
}

fn said(why: *mut c_char) -> Result<(), String> {
    if why.is_null() {
        return Ok(());
    }
    // SAFETY: non-null, from `strdup`: NUL-terminated and this call's to free.
    let sentence = unsafe { CStr::from_ptr(why) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: allocated by `strdup` (malloc), freed once, here.
    unsafe { free(why.cast()) };
    Err(sentence)
}

#[cfg(test)]
mod tests;
