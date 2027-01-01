//! The library in a Mac's bundle that asks macOS what only Swift can (`packaging/widgets/project.yml`, Shelf): its widgets
//! (`src/widgets.rs`), and the keys its security chip signs with for its person alone ([`person_keys`]). It is loaded here
//! and never linked: an app without one, and one on a macOS older than it is built for, starts as ever and has neither.

#![allow(unsafe_code, reason = "the C ABI to the Swift library in the bundle")]

use std::ffi::{CStr, CString, c_void};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use ducktape_host::person_keys::{
    Checked, Checks, Choice, Choose, Device, Exports, LetGo, Make, Sign, Swift,
};

pub(crate) struct Shelf(*mut c_void);

// SAFETY: a library that stays loaded, asked for its functions by name on any thread.
unsafe impl Send for Shelf {}
// SAFETY: as above.
unsafe impl Sync for Shelf {}

/// The bundle's; none in an app that is no bundle, or whose library does not load here.
pub(crate) fn shelf() -> Option<&'static Shelf> {
    static SHELF: LazyLock<Option<Shelf>> = LazyLock::new(|| {
        let opened = Shelf::open(&library()?);
        opened
            .inspect_err(|error| {
                tracing::warn!(target: "ducktape::app", %error, "this Mac's app has no widgets and checks nobody");
            })
            .ok()
    });
    SHELF.as_ref()
}

/// Those of this Mac's security chip; none where there is no library, and a chip that checks nobody says so itself.
pub(crate) fn person_keys() -> Option<&'static Swift> {
    static KEYS: LazyLock<Option<Swift>> = LazyLock::new(|| {
        let keys = shelf()?.person_keys();
        keys.inspect_err(|error| {
            tracing::warn!(target: "ducktape::app", %error, "this Mac's app checks nobody");
        })
        .ok()
    });
    KEYS.as_ref()
}

/// Where the bundle has it.
fn library() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?;
    let contents = binary.parent()?.parent()?;
    let library = contents.join("Frameworks/libducktape_shelf.dylib");
    (cfg!(target_os = "macos") && library.is_file()).then_some(library)
}

fn refused() -> String {
    // SAFETY: null, or a string of the loader's own that stands until this thread's next call of it.
    let why = unsafe { libc::dlerror() };
    match why.is_null() {
        true => "no reason given".to_owned(),
        // SAFETY: as above.
        false => unsafe { CStr::from_ptr(why) }
            .to_string_lossy()
            .into_owned(),
    }
}

impl Shelf {
    fn open(library: &Path) -> Result<Self, String> {
        let path = CString::new(library.as_os_str().as_bytes()).map_err(|nul| nul.to_string())?;
        // SAFETY: `path` lives for the call. The library is the bundle's own, and stays loaded.
        let loaded = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        match loaded.is_null() {
            true => Err(refused()),
            false => Ok(Self(loaded)),
        }
    }

    /// The function it exports under `name`, for the caller to give its type.
    pub(crate) fn named(&self, name: &CStr) -> Result<*mut c_void, String> {
        // SAFETY: an open library, and `name` lives for the call.
        let found = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        (!found.is_null()).then_some(found).ok_or_else(refused)
    }

    fn person_keys(&self) -> Result<Swift, String> {
        let checks = self.named(c"ducktape_person_checks")?;
        let choice = self.named(c"ducktape_person_choice")?;
        let choose = self.named(c"ducktape_person_choose")?;
        let make = self.named(c"ducktape_person_key_make")?;
        let checked = self.named(c"ducktape_person_key_checked")?;
        let sign = self.named(c"ducktape_person_key_sign")?;
        let let_go = self.named(c"ducktape_person_key_let_go")?;
        // SAFETY: `PersonKeys.swift` exports each under this name with this type, by the contract
        // `ducktape_host::person_keys` states, and the library stays loaded.
        Ok(unsafe {
            Swift::new(
                Device::Mac,
                Exports {
                    checks: std::mem::transmute::<*mut c_void, Checks>(checks),
                    choice: std::mem::transmute::<*mut c_void, Choice>(choice),
                    choose: std::mem::transmute::<*mut c_void, Choose>(choose),
                    make: std::mem::transmute::<*mut c_void, Make>(make),
                    checked: std::mem::transmute::<*mut c_void, Checked>(checked),
                    sign: std::mem::transmute::<*mut c_void, Sign>(sign),
                    let_go: std::mem::transmute::<*mut c_void, LetGo>(let_go),
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_that_is_not_there_is_said_and_an_app_that_is_no_bundle_looks_for_none() {
        assert!(Shelf::open(Path::new("/nowhere/libducktape_shelf.dylib")).is_err());
        assert_eq!(library(), None);
        assert!(person_keys().is_none());
    }

    #[test]
    fn the_library_of_the_bundle_holds_what_is_asked_of_it_here() {
        let shelf = include_str!("../packaging/widgets/project.yml");
        let (_, shelf) = shelf.split_once("\n  Shelf:\n").unwrap();
        assert!(shelf.contains("- ../../phone/ios/PersonKeys.swift\n"));
        let exports = include_str!("../phone/ios/PersonKeys.swift");
        for name in [
            "checks",
            "choice",
            "choose",
            "key_make",
            "key_checked",
            "key_sign",
            "key_let_go",
        ] {
            let export = format!("@_cdecl(\"ducktape_person_{name}\")");
            assert!(exports.contains(&export), "{export}");
        }
    }
}
