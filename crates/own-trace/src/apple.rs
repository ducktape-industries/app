//! dyld's own answers: which image an address lies in and where that image starts, whose Mach-O header holds its id.

use std::ffi::{c_int, c_void};

const HEADER_BYTES: usize = 32;
const COMMANDS_AT: usize = 16;
const LC_UUID: u32 = 0x1b;
const UUID_AT: usize = 8;

/// Where the image that holds `address` starts.
fn image_of(address: *const c_void) -> Option<usize> {
    let mut found = std::mem::MaybeUninit::<libc::Dl_info>::zeroed();
    // SAFETY: `dladdr` only looks the address up, and fills `found` where it answers other than 0.
    let found = unsafe {
        match libc::dladdr(address, found.as_mut_ptr()) {
            0 => return None,
            _ => found.assume_init(),
        }
    };
    Some(found.dli_fbase as usize)
}

fn own_image() -> Option<usize> {
    image_of(own_image as *const c_void)
}

pub(crate) fn binary() -> Option<String> {
    let start = own_image()?;
    // SAFETY: dyld maps a 64-bit image's header and its load commands at its start and keeps them there as long as the
    // image is loaded; each command says its own length, and a word is read where none is aligned.
    unsafe {
        let word = |at: usize| ((start + at) as *const u32).read_unaligned();
        let mut at = HEADER_BYTES;
        for _ in 0..word(COMMANDS_AT) {
            if word(at) == LC_UUID {
                let id = ((start + at + UUID_AT) as *const [u8; 16]).read_unaligned();
                return Some(id.iter().map(|byte| format!("{byte:02x}")).collect());
            }
            at += word(at + 4) as usize;
        }
    }
    None
}

pub(crate) fn stack(most: usize) -> Vec<u64> {
    const DEEPEST: usize = 256;
    let Some(start) = own_image() else {
        return Vec::new();
    };
    let mut steps = [std::ptr::null_mut::<c_void>(); DEEPEST];
    // SAFETY: `backtrace` writes at most as many addresses as it is told `steps` holds, and answers how many.
    let count = unsafe { libc::backtrace(steps.as_mut_ptr(), DEEPEST as c_int) };
    let steps = steps.iter().take(usize::try_from(count).unwrap_or(0));
    let own = steps.filter(|step| image_of(**step) == Some(start));
    own.map(|step| (*step as usize - start) as u64)
        .take(most)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_running_binary_has_an_id_and_its_steps_lie_inside_it() {
        let id = binary().unwrap();
        assert_eq!(id.len(), 32, "{id}");
        assert!(id.bytes().all(|digit| digit.is_ascii_hexdigit()));
        let steps = stack(3);
        assert_eq!(steps.len(), 3, "{steps:?}");
        assert!(steps.iter().all(|step| *step > 0), "{steps:?}");
    }
}
