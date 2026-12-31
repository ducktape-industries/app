//! What the page's own module answers in a worker: the worker makes an instance of it by hand, without the page's
//! bindings, so nothing it imports is there and what runs in it only computes. A worker started so asks the node for no
//! file, which matters to a page left open: its node may hold another by now.
//! The calling convention is a kept module's (`kept.js`): the worker writes its input where `alloc` says and reads the
//! answer where the packed pointer and length do, before its next call.

use std::cell::RefCell;

thread_local! {
    static ANSWER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
extern "C" fn alloc(len: u32) -> *mut u8 {
    let room: Box<[u8]> = vec![0; len as usize].into();
    Box::into_raw(room).cast()
}

/// Runs `answer` on what the worker wrote, for an export of the page's module.
///
/// # Safety
/// `ptr` is what this module's `alloc(len)` answered, and nothing else holds it any more.
pub unsafe fn answered(ptr: *mut u8, len: u32, answer: impl FnOnce(Vec<u8>) -> Vec<u8>) -> u64 {
    let input = std::ptr::slice_from_raw_parts_mut(ptr, len as usize);
    let input = unsafe { Box::from_raw(input) };
    let answer = answer(input.into_vec());
    ANSWER.with_borrow_mut(|kept| {
        *kept = answer;
        view_wire::abi::pack(kept.as_ptr() as u32, kept.len() as u32)
    })
}
