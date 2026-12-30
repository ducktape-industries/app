//! The keys this phone's security chip signs with for its person alone (`phone/ios/PersonKeys.swift`, linked into the
//! app beside this library).
#![allow(unsafe_code, reason = "the C ABI to the Swift that asks the chip")]

use ducktape_host::person_keys::Swift;
use std::ffi::{c_char, c_void};

unsafe extern "C" {
    fn ducktape_person_checks() -> u8;
    fn ducktape_person_key_make(
        scheme: *mut u8,
        key: *mut *mut u8,
        key_length: *mut usize,
        sealed: *mut *mut u8,
        sealed_length: *mut usize,
    ) -> *mut c_char;
    fn ducktape_person_key_checked(
        scheme: u8,
        sealed: *const u8,
        length: usize,
        why: *const c_char,
        signs: *mut *mut c_void,
        ended: *mut u8,
    ) -> *mut c_char;
    fn ducktape_person_key_sign(
        signs: *mut c_void,
        message: *const u8,
        length: usize,
        signature: *mut *mut u8,
        signature_length: *mut usize,
    ) -> *mut c_char;
    fn ducktape_person_key_let_go(signs: *mut c_void);
}

// SAFETY: `PersonKeys.swift` keeps the contract `ducktape_host::person_keys` states.
pub(in crate::os) static PERSON_KEYS: Swift = unsafe {
    Swift::new(
        ducktape_person_checks,
        ducktape_person_key_make,
        ducktape_person_key_checked,
        ducktape_person_key_sign,
        ducktape_person_key_let_go,
    )
};
