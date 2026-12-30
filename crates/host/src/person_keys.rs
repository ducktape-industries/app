//! [`PersonKeys`] as `phone/ios/PersonKeys.swift` has them of the security chip, in the iPhone's app and in the library a
//! Mac's app loads, over the C functions it exports. Each may wait for the chip or for the person, so it runs on a thread
//! of its own:
//! - `checks()`: what the chip checks its person by: 1 a finger, 2 a face, 0 neither.
//! - `make(scheme, key, key length, sealed, sealed length)`: `*scheme` is `abi::Scheme`'s number. A P-256 key comes as its
//!   uncompressed point.
//! - `checked(scheme, sealed, length, why, signs, ended)`: asks the person. `*signs` then signs until it is let go, or
//!   `*ended` says why nothing does: 1 they were not checked, 2 the device checks nobody for now, 3 the chip has the key
//!   no more, 4 anything else, 5 the system ended the question itself.
//! - `sign(signs, message, length, signature, signature length)`: a P-256 key signs the message's SHA-256 and answers 64
//!   bytes, R then S.
//! - `let_go(signs)`, once.
//! - each but the first and the last answers null when done, else a sentence from `strdup` that the caller frees with
//!   `free`; what it hands over is from `malloc`, and the caller frees it.
#![allow(unsafe_code, reason = "the C ABI to the Swift that asks the chip")]

use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::null_mut;
use std::sync::Arc;

use abi::Scheme;
use base64::Engine as _;
use noded_client::{SignError, Signer};
use sha2::{Digest as _, Sha256};
use view_wire::methods::PersonCheck;

use crate::contract::{PersonKey, PersonKeys, Unchecked};

pub type Checks = unsafe extern "C" fn() -> u8;
pub type Make = unsafe extern "C" fn(
    *mut u8,
    *mut *mut u8,
    *mut usize,
    *mut *mut u8,
    *mut usize,
) -> *mut c_char;
pub type Checked = unsafe extern "C" fn(
    u8,
    *const u8,
    usize,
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

#[derive(Clone, Copy)]
pub struct Swift {
    checks: Checks,
    make: Make,
    checked: Checked,
    sign: Sign,
    let_go: LetGo,
}

impl Swift {
    /// # Safety
    /// The five keep the contract above for as long as this, or a signer of its, is used.
    pub const unsafe fn new(
        checks: Checks,
        make: Make,
        checked: Checked,
        sign: Sign,
        let_go: LetGo,
    ) -> Self {
        Self {
            checks,
            make,
            checked,
            sign,
            let_go,
        }
    }

    fn made(&self) -> Result<PersonKey, Unchecked> {
        let mut scheme = 0;
        let (mut key, mut sealed) = (Handed::none(), Handed::none());
        // SAFETY: each pointer is a place of this call's own.
        said(unsafe {
            (self.make)(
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
        })
    }

    fn asked(&self, key: &PersonKey, why: String) -> Result<Held, Unchecked> {
        let why = CString::new(why).map_err(|nul| Unchecked::Failed(nul.to_string()))?;
        let (mut signs, mut ended) = (null_mut(), 0);
        let (sealed, length) = (key.sealed.as_ptr(), key.sealed.len());
        // SAFETY: `sealed` and `why` live for the call, and the other two are places of this call's own.
        let refused = said(unsafe {
            (self.checked)(
                key.scheme as u8,
                sealed,
                length,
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
            _ => Unchecked::Failed(why),
        })?;
        Ok(Held {
            signs,
            sign: self.sign,
            let_go: self.let_go,
        })
    }
}

const P256: u8 = Scheme::Secp256r1 as u8;
const ML_DSA_65: u8 = Scheme::MlDsa65 as u8;

impl PersonKeys for Swift {
    fn check(&self) -> rt::Fut<'static, Option<PersonCheck>> {
        let checks = self.checks;
        Box::pin(async move {
            // SAFETY: as `new` was promised.
            let checks = rt::task::blocking(move || unsafe { checks() }).await;
            match checks {
                Ok(1) => Some(PersonCheck::Finger),
                Ok(2) => Some(PersonCheck::Face),
                _ => None,
            }
        })
    }

    fn make(&self) -> rt::Fut<'static, Result<PersonKey, Unchecked>> {
        let chip = *self;
        Box::pin(async move {
            let made = rt::task::blocking(move || chip.made()).await;
            made.unwrap_or_else(|lost| Err(Unchecked::Failed(lost.to_string())))
        })
    }

    fn checked(
        &self,
        key: &PersonKey,
        why: String,
    ) -> rt::Fut<'static, Result<Arc<dyn Signer>, Unchecked>> {
        let (chip, key) = (*self, key.clone());
        Box::pin(async move {
            let (scheme, public) = (key.scheme, key.public.clone());
            let held = rt::task::blocking(move || chip.asked(&key, why)).await;
            let held = held.unwrap_or_else(|lost| Err(Unchecked::Failed(lost.to_string())))?;
            let signer: Arc<dyn Signer> = Arc::new(ThePerson {
                scheme,
                public,
                held: Arc::new(held),
            });
            Ok(signer)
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
