//! What a Mac's widgets (`packaging/widgets`) need of the app. macOS draws them from an extension of their own, with the
//! app open or not, and that extension asks each network by itself, as this device's reader. Which networks those are,
//! the reader's key on each and what stands unread here, the registrar keeps where the extension reads them
//! (`crates/push`): a Mac takes no push, so its [`Device`] has no address and only reads. What opens the unread words
//! that were said sealed is kept there too, as the views lend it ([`lend`]). macOS asks the extension once an hour; the
//! app has them read again once anything it keeps for them has moved, and as the person leaves it for the desktop.
//!
//! WidgetKit speaks Swift alone, so the app's side of it is a library in the bundle (`packaging/widgets/Shelf.swift`),
//! loaded here and never linked: an app without one, on a macOS whose desktop has no widgets, or not signed into the
//! keychain group it shares with them (a bundle built here), starts as ever and keeps nothing. Nor does an app under
//! another config folder: its own list of networks is not this Mac's, and what it kept would take the other's place.

#![allow(unsafe_code, reason = "the C ABI to the Swift library in the bundle")]

use crate::shell::entities::Entities;
use ducktape_host::contract::Lent;
use ducktape_host::locale::{Phrase, Tongue};
use gpui_kit::{App, Entity};
use push::{Address, Allowed, Device, Kept, Kind, Registrar, RelayAt, Woken};
use std::ffi::{CStr, CString, c_void};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use wake::Store;
use wake::swift::{Get, Set, Swift};

/// What the widgets read, where this Mac has any.
static KEPT: OnceLock<Kept> = OnceLock::new();

/// The registrar that keeps what they read, for as long as the app runs.
pub(crate) fn init(app: &Entities, cx: &mut App) -> Option<Entity<Registrar>> {
    let library = library().filter(|_| crate::backend::config_is_default())?;
    match Mac::load(&library) {
        Ok(mac) => {
            let mac = mac?;
            KEPT.set(mac.items.clone()).ok();
            Some(Registrar::start(Clone::clone(app), Arc::new(mac), cx))
        }
        Err(error) => {
            tracing::warn!(target: "ducktape::app", %error, "this Mac's widgets have nothing to read");
            None
        }
    }
}

/// Keeps `lent` where the widgets read it; nothing on a device that has none.
pub(crate) async fn lend(lent: Lent) -> Result<(), Phrase> {
    match KEPT.get() {
        Some(items) => push::lend(&**items, lent).await,
        None => Ok(()),
    }
}

/// Where the bundle has it; none in an app that is no bundle.
fn library() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?;
    let contents = binary.parent()?.parent()?;
    let library = contents.join("Frameworks/libducktape_shelf.dylib");
    (cfg!(target_os = "macos") && library.is_file()).then_some(library)
}

/// What the widgets read, which macOS has them read again once an item of it was kept.
struct Shown<S> {
    kept: S,
    read_again: Box<dyn Fn() + Send + Sync>,
}

impl<S: Store> Store for Shown<S> {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
        self.kept.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
        self.kept.set(name, value)?;
        (self.read_again)();
        Ok(())
    }
}

/// This Mac as the registrar needs it, over the library in the bundle.
struct Mac {
    items: Kept,
    /// Wakes once per return of the app to the front.
    in_front: async_channel::Receiver<()>,
}

impl Device for Mac {
    fn kind(&self) -> Option<Kind> {
        None
    }

    fn address(&self, _: RelayAt) -> rt::Fut<'static, Option<Address>> {
        Box::pin(std::future::ready(None))
    }

    fn allowed(&self) -> Allowed {
        Allowed::Yes
    }

    fn moved(&self) -> async_channel::Receiver<()> {
        self.in_front.clone()
    }

    fn items(&self) -> Kept {
        self.items.clone()
    }

    fn reads_unwoken(&self) -> bool {
        true
    }

    fn shows_unread(&self) -> bool {
        true
    }

    fn show(&self, _: Woken) {}

    fn allow(&self) -> Option<Box<dyn Fn()>> {
        None
    }
}

static IN_FRONT: OnceLock<async_channel::Sender<()>> = OnceLock::new();

extern "C" fn came_in_front() {
    if let Some(in_front) = IN_FRONT.get() {
        in_front.try_send(()).ok();
    }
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

impl Mac {
    /// None where this macOS has no widgets on its desktop.
    fn load(library: &Path) -> Result<Option<Mac>, String> {
        let path = CString::new(library.as_os_str().as_bytes()).map_err(|nul| nul.to_string())?;
        // SAFETY: `path` lives for the call. The library is the bundle's own, and stays loaded.
        let loaded = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if loaded.is_null() {
            return Err(refused());
        }
        let named = |name: &CStr| {
            // SAFETY: `loaded` is an open library, and `name` lives for the call.
            let found = unsafe { libc::dlsym(loaded, name.as_ptr()) };
            (!found.is_null()).then_some(found).ok_or_else(refused)
        };
        let get = named(c"ducktape_wake_item_get")?;
        let set = named(c"ducktape_wake_item_set")?;
        let start = named(c"ducktape_widgets_start")?;
        let again = named(c"ducktape_widgets_read_again")?;
        type Start = unsafe extern "C" fn(extern "C" fn()) -> bool;
        type Again = unsafe extern "C" fn();
        // SAFETY: `Shelf.swift` and `WakeStore.swift` export the four under these names with these types.
        let (get, set, start, again) = unsafe {
            (
                std::mem::transmute::<*mut c_void, Get>(get),
                std::mem::transmute::<*mut c_void, Set>(set),
                std::mem::transmute::<*mut c_void, Start>(start),
                std::mem::transmute::<*mut c_void, Again>(again),
            )
        };
        let (sender, in_front) = async_channel::bounded(1);
        let first = IN_FRONT.set(sender).is_ok();
        // SAFETY: called once, on the main thread, as `Shelf.swift` asks, with a function that stands as long as the app.
        if !first || !unsafe { start(came_in_front) } {
            return Ok(None);
        }
        // SAFETY: the two keep `wake::swift`'s contract, and the library stays loaded.
        let kept = unsafe { Swift::new(get, set) };
        kept.get("push-networks")
            .map_err(|refused| refused.of(Tongue::English).to_string())?;
        let items = Shown {
            kept,
            // SAFETY: takes nothing, on any thread.
            read_again: Box::new(move || unsafe { again() }),
        };
        Ok(Some(Mac {
            items: Arc::new(wake::OneByOne::new(items)),
            in_front,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::locale::Both;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    const GROUP: &str = "industries.ducktape.mobile.wake";

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

    impl Store for Memory {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
            match name {
                "locked" => Err(Both::new("locked", "잠겨 있습니다").into()),
                _ => Ok(self.0.lock().unwrap().get(name).cloned()),
            }
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
            self.0.lock().unwrap().insert(name.into(), value.into());
            Ok(())
        }
    }

    #[test]
    fn the_widgets_are_read_again_once_an_item_they_read_was_kept_and_for_nothing_else() {
        let kept = Memory::default();
        let read: Arc<Mutex<Vec<_>>> = Arc::default();
        let (stands, reads) = (kept.clone(), read.clone());
        let read_again = move || reads.lock().unwrap().push(stands.get("talks").unwrap());
        let items = wake::OneByOne::new(Shown {
            kept,
            read_again: Box::new(read_again),
        });
        let change = |name: &str, next: Option<&'static [u8]>| {
            let change =
                wake::Items::change(&items, name, Box::new(move |_| Ok(next.map(Vec::from))));
            futures::executor::block_on(change)
        };
        assert_eq!(change("talks", Some(b"one")), Ok(()));
        assert_eq!(change("talks", None), Ok(()), "it stands as it was");
        assert!(change("locked", Some(b"two")).is_err());
        assert_eq!(*read.lock().unwrap(), [Some(b"one".to_vec())]);
    }

    #[test]
    fn a_library_that_is_not_there_is_said_and_an_app_that_is_no_bundle_looks_for_none() {
        assert!(Mac::load(Path::new("/nowhere/libducktape_shelf.dylib")).is_err());
        assert_eq!(library(), None);
    }

    #[test]
    fn the_app_and_its_widgets_are_signed_into_the_one_group_both_read_and_no_other() {
        let signing = include_str!("../ops/sign-app-macos.sh");
        assert!(signing.contains(&format!("\nwidgets_group={GROUP}\n")));
        let app = r#"app "$entitlements" "$device_key_group" "$widgets_group""#;
        let widgets = r#"widgets "$widgets_entitlements" "$widgets_group""#;
        assert!(signing.contains(&format!("{app}\n")));
        assert!(signing.contains(&format!("{widgets}\n")));
        let bundling = include_str!("../ops/bundle-app-macos.sh");
        assert!(bundling.contains(&format!(
            "Add :WakeAccessGroup string $APPLE_TEAM.{GROUP}\""
        )));
        let extension = include_str!("../packaging/widgets/Info.plist");
        let named = format!("<string>$(AppIdentifierPrefix){GROUP}</string>");
        assert!(extension.contains(&format!("<key>WakeAccessGroup</key>\n\t{named}")));
    }

    #[test]
    fn every_picture_the_widgets_draw_has_one_for_a_macs_screens() {
        let folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("phone/ios/Widgets/Assets.xcassets");
        let sets = std::fs::read_dir(folder).unwrap();
        let sets = sets.map(|entry| entry.unwrap().path());
        let sets: Vec<PathBuf> = sets.filter(|path| path.is_dir()).collect();
        assert!(!sets.is_empty());
        for set in sets {
            let said = std::fs::read(set.join("Contents.json")).unwrap();
            let said: serde_json::Value = serde_json::from_slice(&said).unwrap();
            let images = said["images"].as_array().unwrap();
            let drawn = images.iter().any(|image| image["scale"] != "3x");
            assert!(drawn, "Xcode leaves {} out of the Mac's", set.display());
        }
    }
}
