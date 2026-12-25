//! What the process knows of itself where targets differ: its number, the local time's offset, its pages, how many are resident and the processor's time it took.
//! std's and libc's natively; in a browser a number drawn once a page and its `Date`, and none of what a page can't see.

use std::time::Duration;

#[cfg(not(target_family = "wasm"))]
pub fn id() -> u32 {
    std::process::id()
}

#[cfg(not(target_family = "wasm"))]
pub fn local_offset(wall: i64) -> i64 {
    let time = wall as libc::time_t;
    // SAFETY: `localtime_r` writes only the `tm` it is handed.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        match libc::localtime_r(&time, &mut tm).is_null() {
            true => 0,
            false => tm.tm_gmtoff as i64,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn page_size() -> Option<usize> {
    // SAFETY: sysconf reads a constant.
    usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) })
        .ok()
        .filter(|size| *size > 0)
}

#[cfg(not(target_family = "wasm"))]
pub fn resident(start: *const u8, len: usize) -> Option<u64> {
    if len == 0 {
        return Some(0);
    }
    let size = page_size()?;
    let first = start as usize / size * size;
    let end = (start as usize).checked_add(len)?.div_ceil(size) * size;
    let mut pages = vec![0u8; (end - first) / size];
    // SAFETY: mincore writes one byte per page of the range into `pages`, which holds exactly that many.
    let answered = unsafe {
        libc::mincore(
            first as *mut libc::c_void,
            end - first,
            pages.as_mut_ptr().cast(),
        )
    };
    (answered == 0)
        .then(|| pages.iter().filter(|page| **page & 1 != 0).count() as u64 * size as u64)
}

#[cfg(not(target_family = "wasm"))]
fn usage() -> Option<libc::rusage> {
    // SAFETY: a plain libc call into a zeroed, stack-local rusage.
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        (libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0).then_some(usage)
    }
}

/// The processor's time every thread of the process took, ended ones too.
#[cfg(not(target_family = "wasm"))]
pub fn processor_time() -> Option<Duration> {
    let usage = usage()?;
    let took = |time: libc::timeval| {
        Duration::from_secs(time.tv_sec as u64) + Duration::from_micros(time.tv_usec as u64)
    };
    Some(took(usage.ru_utime) + took(usage.ru_stime))
}

/// The processor's time the calling thread took.
#[cfg(not(target_family = "wasm"))]
pub fn thread_processor_time() -> Option<Duration> {
    // SAFETY: a plain libc call into a zeroed, stack-local timespec.
    let time = unsafe {
        let mut time: libc::timespec = std::mem::zeroed();
        let answered = libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time);
        (answered == 0).then_some(time)
    }?;
    Some(Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

#[cfg(not(target_family = "wasm"))]
pub fn max_rss() -> Option<u64> {
    let usage = usage()?;
    let bytes_each = if cfg!(target_vendor = "apple") {
        1
    } else {
        1024
    };
    Some(usage.ru_maxrss as u64 * bytes_each)
}

#[cfg(not(target_family = "wasm"))]
pub fn resident_pages() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    statm.split_whitespace().nth(1)?.parse::<u64>().ok()
}

#[cfg(target_family = "wasm")]
pub fn id() -> u32 {
    static DRAWN: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *DRAWN.get_or_init(|| (js_sys::Math::random() * f64::from(u32::MAX)) as u32)
}

#[cfg(target_family = "wasm")]
pub fn local_offset(wall: i64) -> i64 {
    let at = wasm_bindgen::JsValue::from_f64(wall as f64 * 1000.0);
    (-js_sys::Date::new(&at).get_timezone_offset() * 60.0) as i64
}

#[cfg(target_family = "wasm")]
pub fn page_size() -> Option<usize> {
    None
}

#[cfg(target_family = "wasm")]
pub fn resident(start: *const u8, len: usize) -> Option<u64> {
    let _ = (start, len);
    None
}

#[cfg(target_family = "wasm")]
pub fn max_rss() -> Option<u64> {
    None
}

#[cfg(target_family = "wasm")]
pub fn resident_pages() -> Option<u64> {
    None
}

#[cfg(target_family = "wasm")]
pub fn processor_time() -> Option<Duration> {
    None
}

#[cfg(target_family = "wasm")]
pub fn thread_processor_time() -> Option<Duration> {
    None
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn the_peak_is_in_bytes_on_every_system() {
        let touched = vec![1u8; 64 * 1024 * 1024];
        let peak = max_rss().expect("getrusage answers");
        assert!(peak >= touched.len() as u64, "{peak}");
        assert!(peak < 1 << 50, "{peak}");
    }

    #[test]
    fn touched_pages_read_resident() {
        let size = page_size().expect("a page size");
        let touched = vec![1u8; size * 4];
        let counted = resident(touched.as_ptr(), touched.len()).expect("mincore answers");
        assert!(counted >= (size * 4) as u64, "{counted}");
        assert_eq!(resident(touched.as_ptr(), 0), Some(0));
    }

    #[test]
    fn a_threads_time_is_its_own_and_within_the_processs() {
        let (process, thread) = (processor_time().unwrap(), thread_processor_time().unwrap());
        let mut sum = 0u64;
        while thread_processor_time().unwrap() < thread + Duration::from_millis(20) {
            sum = std::hint::black_box(sum.wrapping_add(1));
        }
        let elsewhere = std::thread::spawn(|| thread_processor_time().unwrap());
        assert!(elsewhere.join().unwrap() < Duration::from_millis(20));
        assert!(processor_time().unwrap() > process);
    }

    #[test]
    fn the_process_id_is_the_os_pid() {
        assert_eq!(id(), std::process::id());
    }
}
