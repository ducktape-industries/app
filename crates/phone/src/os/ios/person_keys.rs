//! The keys this phone's security chip signs with for its person alone (`phone/ios/PersonKeys.swift`, linked into the
//! app beside this library).
#![allow(unsafe_code, reason = "the C ABI to the Swift that asks the chip")]

use ducktape_host::person_keys::{Device, Exports, Swift};
use std::ffi::{c_char, c_void};

unsafe extern "C" {
    fn ducktape_person_checks() -> u8;
    fn ducktape_person_choice() -> u8;
    fn ducktape_person_choose(choice: u8);
    fn ducktape_person_key_make(
        by_passcode: u8,
        scheme: *mut u8,
        key: *mut *mut u8,
        key_length: *mut usize,
        sealed: *mut *mut u8,
        sealed_length: *mut usize,
    ) -> *mut c_char;
    fn ducktape_person_key_checked(
        scheme: u8,
        key_by_passcode: u8,
        sealed: *const u8,
        length: usize,
        by_passcode: u8,
        stands: f64,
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
        Device::IPhone,
        Exports {
            checks: ducktape_person_checks,
            choice: ducktape_person_choice,
            choose: ducktape_person_choose,
            make: ducktape_person_key_make,
            checked: ducktape_person_key_checked,
            sign: ducktape_person_key_sign,
            let_go: ducktape_person_key_let_go,
        },
    )
};
