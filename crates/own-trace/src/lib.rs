//! Where the app's own code stands: [`binary`] names the running build, [`stack`] the steps of this thread inside
//! it, and [`ended`] how an earlier run ended by what the OS wrote down of it.

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", test))]
mod ips;

/// How a run of the app ended: the signal, and the steps of the thread it ended in, the innermost first, each counted
/// from the start of the binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub signal: String,
    pub stack: Vec<u64>,
}

/// The running binary's build id in 32 hex digits, where its symbols are kept.
pub fn binary() -> Option<String> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return apple::binary();
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    None
}

/// The steps of this thread inside the running binary, `most` of them, the innermost first, each counted from the
/// binary's start.
pub fn stack(most: usize) -> Vec<u64> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return apple::stack(most);
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    {
        let _ = most;
        Vec::new()
    }
}

/// How process `process` of the build `binary` ended, where macOS wrote a crash report of it.
pub fn ended(process: u32, binary: &str, most: usize) -> Option<Ended> {
    #[cfg(target_os = "macos")]
    return ips::ended(process, binary, most);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (process, binary, most);
        None
    }
}
