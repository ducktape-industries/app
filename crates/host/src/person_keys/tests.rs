use super::*;
use p256::ecdsa::signature::Signer as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn strdup(text: *const c_char) -> *mut c_char;
}

/// The Swift side, whose sealed key is the seed of it, or the word for what comes of asking the person.
static HELD: AtomicUsize = AtomicUsize::new(0);
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

unsafe extern "C" fn a_finger() -> u8 {
    1
}

unsafe extern "C" fn a_face() -> u8 {
    2
}

unsafe extern "C" fn nobody() -> u8 {
    0
}

unsafe fn hand(bytes: &[u8], out: *mut *mut u8, length: *mut usize) {
    // SAFETY: `out` and `length` are the caller's places, as the contract says.
    unsafe {
        let copy = malloc(bytes.len().max(1)).cast::<u8>();
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), copy, bytes.len());
        (*out, *length) = (copy, bytes.len());
    }
}

unsafe extern "C" fn make<const SCHEME: u8, const SEED: u8>(
    scheme: *mut u8,
    key: *mut *mut u8,
    key_length: *mut usize,
    sealed: *mut *mut u8,
    sealed_length: *mut usize,
) -> *mut c_char {
    let public = match SCHEME {
        P256 => {
            let key = keyscheme::testkit::passkey(SEED);
            let point = key.verifying_key().to_encoded_point(false);
            point.as_bytes().to_vec()
        }
        _ => keyscheme::testkit::mldsa_key(SEED).public_key(),
    };
    // SAFETY: each is the caller's place, as the contract says.
    unsafe {
        *scheme = SCHEME;
        hand(&public, key, key_length);
        hand(&[SEED], sealed, sealed_length);
    }
    null_mut()
}

unsafe extern "C" fn makes_none(
    _: *mut u8,
    _: *mut *mut u8,
    _: *mut usize,
    _: *mut *mut u8,
    _: *mut usize,
) -> *mut c_char {
    // SAFETY: a string of this program's own.
    unsafe { strdup(c"The chip is busy.".as_ptr()) }
}

unsafe extern "C" fn checked(
    scheme: u8,
    sealed: *const u8,
    length: usize,
    why: *const c_char,
    signs: *mut *mut c_void,
    ended: *mut u8,
) -> *mut c_char {
    // SAFETY: the contract the module opens with.
    unsafe {
        let asked = CStr::from_ptr(why).to_string_lossy().into_owned();
        ASKED.lock().unwrap().push(asked);
        *ended = match std::slice::from_raw_parts(sealed, length) {
            b"refused" => 1,
            b"locked out" => 2,
            b"gone" => 3,
            b"broken" => 4,
            b"cut short" => 5,
            seed => {
                HELD.fetch_add(1, Ordering::SeqCst);
                *signs = Box::into_raw(Box::new((scheme, seed[0]))).cast();
                return null_mut();
            }
        };
        strdup(c"The sensor is wet.".as_ptr())
    }
}

unsafe extern "C" fn sign(
    signs: *mut c_void,
    message: *const u8,
    length: usize,
    signature: *mut *mut u8,
    signature_length: *mut usize,
) -> *mut c_char {
    // SAFETY: the contract the module opens with.
    unsafe {
        let (scheme, seed) = *signs.cast::<(u8, u8)>();
        let message = std::slice::from_raw_parts(message, length);
        let signed = match scheme {
            P256 => {
                let signed: p256::ecdsa::Signature =
                    keyscheme::testkit::passkey(seed).sign(message);
                signed.to_bytes().to_vec()
            }
            _ => {
                // the key frames what it signs by itself: the length of the namespace, it, and the message
                let (length, framed) = message.split_first().unwrap();
                let (namespace, message) = framed.split_at(usize::from(*length));
                keyscheme::testkit::mldsa_key(seed).sign(namespace, message)
            }
        };
        hand(&signed, signature, signature_length);
    }
    null_mut()
}

unsafe extern "C" fn let_go(signs: *mut c_void) {
    // SAFETY: from `checked`, once.
    drop(unsafe { Box::from_raw(signs.cast::<(u8, u8)>()) });
    HELD.fetch_sub(1, Ordering::SeqCst);
}

fn chip(checks: Checks, make: Make) -> Swift {
    // SAFETY: the five keep the contract the module opens with.
    unsafe { Swift::new(checks, make, checked, sign, let_go) }
}

fn now<T>(what: impl Future<Output = T>) -> T {
    rt::task::handle().block_on(what)
}

#[test]
fn a_network_takes_what_the_chip_signs_once_its_person_was_asked() {
    let kinds: [(Scheme, Make); 3] = [
        (Scheme::Secp256r1, make::<P256, 1>),
        (Scheme::Secp256r1, make::<P256, 2>),
        (Scheme::MlDsa65, make::<ML_DSA_65, 3>),
    ];
    for (scheme, make) in kinds {
        let chip = chip(a_face, make);
        let key = now(chip.make()).unwrap();
        assert_eq!(key.scheme, scheme);
        let signer = now(chip.checked(&key, "approve this as ada".into())).unwrap();
        assert_eq!((signer.scheme(), signer.public_key()), (scheme, key.public));
        let network = keyscheme::KeyScheme::from_scheme(scheme).unwrap();
        for message in [&b"one"[..], b"another"] {
            let proof = now(signer.sign(b"_FRAME", message)).unwrap();
            let takes = |message| network.verify(&signer.public_key(), b"_FRAME", message, &proof);
            assert!(takes(message));
            assert!(!takes(b"a third"));
        }
        assert_eq!(HELD.load(Ordering::SeqCst), 1);
        drop(signer);
        assert_eq!(HELD.load(Ordering::SeqCst), 0, "nothing signs unasked");
        let asked = std::mem::take(&mut *ASKED.lock().unwrap());
        let once = asked.iter().filter(|why| *why == "approve this as ada");
        assert_eq!(once.count(), 1);
    }
}

#[test]
fn a_key_that_does_not_sign_says_why() {
    let chip = chip(a_finger, makes_none);
    let failed = Unchecked::Failed("The chip is busy.".into());
    assert_eq!(now(chip.make()), Err(failed));
    let wet = Unchecked::Failed("The sensor is wet.".into());
    for (sealed, why) in [
        ("refused", Unchecked::Refused),
        ("locked out", Unchecked::LockedOut),
        ("gone", Unchecked::Gone),
        ("broken", wet),
        ("cut short", Unchecked::CutShort),
    ] {
        let key = PersonKey {
            scheme: Scheme::MlDsa65,
            public: Vec::new(),
            sealed: sealed.into(),
        };
        let checked = now(chip.checked(&key, "approve".into()));
        assert_eq!(checked.err(), Some(why));
    }
}

#[test]
fn the_check_is_the_one_the_device_has() {
    for (checks, check) in [
        (a_finger as Checks, Some(PersonCheck::Finger)),
        (a_face, Some(PersonCheck::Face)),
        (nobody, None),
    ] {
        assert_eq!(now(chip(checks, makes_none).check()), check);
    }
}
