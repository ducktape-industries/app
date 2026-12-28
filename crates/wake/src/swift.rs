//! The wake items as `phone/ios/WakeStore.swift` keeps them, read and written over the C functions it exports:
//! - `get(name, value, length)`: `*value` is from `malloc` and the caller frees it, null where nothing is kept.
//! - `set(name, value, length)`: `value` is the caller's.
//! - each answers null when done, else a sentence from `strdup` that the caller frees with `free`.
#![allow(unsafe_code, reason = "the C ABI to the Swift store")]

use crate::Store;
use ducktape_locale::{Phrase, phrase};
use std::ffi::{CStr, CString, c_char, c_void};

pub type Get = unsafe extern "C" fn(*const c_char, *mut *mut u8, *mut usize) -> *mut c_char;
pub type Set = unsafe extern "C" fn(*const c_char, *const u8, usize) -> *mut c_char;

unsafe extern "C" {
    fn free(pointer: *mut c_void);
}

pub struct Swift {
    get: Get,
    set: Set,
}

impl Swift {
    /// # Safety
    /// `get` and `set` keep the contract above for as long as this is used.
    pub const unsafe fn new(get: Get, set: Set) -> Self {
        Self { get, set }
    }
}

impl Store for Swift {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
        let name = c_string(name)?;
        let mut value: *mut u8 = std::ptr::null_mut();
        let mut length = 0usize;
        // SAFETY: `name` lives for the call; Swift writes `value` and `length` once.
        said(unsafe { (self.get)(name.as_ptr(), &mut value, &mut length) })?;
        if value.is_null() {
            return Ok(None);
        }
        // SAFETY: non-null, `length` bytes from `malloc`, ours to read and free.
        let kept = unsafe { std::slice::from_raw_parts(value, length) }.to_vec();
        // SAFETY: allocated by `malloc`, freed once, here.
        unsafe { free(value.cast()) };
        Ok(Some(kept))
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
        let name = c_string(name)?;
        // SAFETY: `name` and `value` live for the call, and `length` is `value`'s.
        said(unsafe { (self.set)(name.as_ptr(), value.as_ptr(), value.len()) })
    }
}

fn c_string(name: &str) -> Result<CString, Phrase> {
    CString::new(name).map_err(|error| refused(&error.to_string()))
}

fn refused(why: &str) -> Phrase {
    phrase(
        format!("this device's store refused: {why}"),
        format!("이 기기의 저장소가 거부했습니다: {why}"),
    )
}

fn said(error: *mut c_char) -> Result<(), Phrase> {
    if error.is_null() {
        return Ok(());
    }
    // SAFETY: non-null, from `strdup`: NUL-terminated and ours to free.
    let sentence = unsafe { CStr::from_ptr(error) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: allocated by `strdup` (malloc), freed once, here.
    unsafe { free(error.cast()) };
    Err(refused(&sentence))
}

#[cfg(test)]
#[expect(
    clippy::unwrap_used,
    reason = "a test fails where one of these is none"
)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use std::sync::Mutex;

    unsafe extern "C" {
        fn malloc(size: usize) -> *mut c_void;
        fn strdup(text: *const c_char) -> *mut c_char;
    }

    static KEPT: Mutex<Option<Vec<u8>>> = Mutex::new(None);

    unsafe extern "C" fn get(
        name: *const c_char,
        value: *mut *mut u8,
        length: *mut usize,
    ) -> *mut c_char {
        // SAFETY: the contract this module opens with, whose Swift side this plays.
        unsafe {
            if CStr::from_ptr(name) == c"locked" {
                return strdup(c"the keychain is locked".as_ptr());
            }
            if let Some(kept) = KEPT.lock().unwrap().as_ref() {
                let copy = malloc(kept.len().max(1)).cast::<u8>();
                std::ptr::copy_nonoverlapping(kept.as_ptr(), copy, kept.len());
                (*value, *length) = (copy, kept.len());
            }
        }
        null_mut()
    }

    unsafe extern "C" fn set(_: *const c_char, value: *const u8, length: usize) -> *mut c_char {
        // SAFETY: as above.
        let value = unsafe { std::slice::from_raw_parts(value, length) };
        *KEPT.lock().unwrap() = Some(value.to_vec());
        null_mut()
    }

    #[test]
    fn an_item_comes_back_as_it_was_kept_and_a_refusal_as_swift_said_it() {
        // SAFETY: the two keep the contract, for as long as the process runs.
        let items = unsafe { Swift::new(get, set) };
        assert_eq!(items.get("push-networks"), Ok(None));
        for value in [&b"[1, 2]"[..], b""] {
            assert_eq!(items.set("push-networks", value), Ok(()));
            assert_eq!(items.get("push-networks"), Ok(Some(value.to_vec())));
        }
        let locked = refused("the keychain is locked");
        assert_eq!(items.get("locked"), Err(locked));
        assert!(items.get("no\0name").is_err());
    }
}
