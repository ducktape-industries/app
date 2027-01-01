//! `prefs.json` in the config directory. Appearance, motion, the layout and
//! the memory a view and its pictures may hold are read and written here;
//! the networks this device knows (`networks`), the notification prefs
//! (`runtime::notify`) and what every device of the person's shares
//! (`choices`) go through [`read_prefs`] and [`edit_prefs`] too.

use crate::disk::{self, Landing};
use crate::haptics::Haptics;
use std::sync::atomic::{AtomicU64, Ordering};

fn prefs_path() -> std::path::PathBuf {
    super::dirs().config.join("prefs.json")
}

/// What `prefs.json` holds. A missing file reads as `{}`; an unreadable one
/// is an error, so no write lands over keys this read could not see.
pub fn read_prefs() -> std::io::Result<serde_json::Value> {
    let _timed = crate::perf::time(crate::perf::Key::Shell, "io.read_prefs");
    #[cfg(any(test, feature = "test-support"))]
    READS.with(|reads| reads.set(reads.get() + 1));
    read_prefs_at(&prefs_path())
}

/// Changes `prefs.json` as the device keeps it when the change lands, whichever instance of the app wrote it last;
/// written only where `change` moved something.
pub fn edit_prefs(change: impl Fn(&mut serde_json::Value) + Send + Sync + 'static) -> Landing {
    let _timed = crate::perf::time(crate::perf::Key::Shell, "io.write_prefs");
    edit_prefs_at(&prefs_path(), change)
}

fn read_prefs_at(path: &std::path::Path) -> std::io::Result<serde_json::Value> {
    super::read_or_set_aside(path, |bytes| serde_json::from_slice(bytes))
        .map(|prefs| prefs.unwrap_or_else(|| serde_json::json!({})))
        .inspect_err(|error| {
            tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "prefs unreadable");
        })
}

fn edit_prefs_at(
    path: &std::path::Path,
    change: impl Fn(&mut serde_json::Value) + Send + Sync + 'static,
) -> Landing {
    disk::change(path, move |bytes| {
        let mut prefs = match bytes {
            Some(bytes) => serde_json::from_slice(bytes).map_err(disk::unreadable)?,
            None => serde_json::json!({}),
        };
        let before = prefs.clone();
        change(&mut prefs);
        if prefs == before {
            return Ok(bytes.map(<[u8]>::to_vec));
        }
        Ok(Some(serde_json::to_vec_pretty(&prefs)?))
    })
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this test's thread has read its prefs.
#[cfg(any(test, feature = "test-support"))]
pub fn prefs_reads() -> usize {
    READS.with(std::cell::Cell::get)
}

/// Light, dark, or as the OS says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

pub fn load_appearance() -> Appearance {
    match read_prefs().unwrap_or_default()["appearance"].as_str() {
        Some("light") => Appearance::Light,
        Some("dark") => Appearance::Dark,
        _ => Appearance::System,
    }
}

pub fn save_appearance(mode: Appearance) -> Landing {
    edit_prefs(move |prefs| match mode {
        Appearance::System => {
            if let Some(prefs) = prefs.as_object_mut() {
                prefs.remove("appearance");
            }
        }
        Appearance::Light => prefs["appearance"] = serde_json::json!("light"),
        Appearance::Dark => prefs["appearance"] = serde_json::json!("dark"),
    })
}

/// How the app sits on screen, as a person chooses it: a column down the side
/// of one window, or no main window at all, each program in a window of its
/// own. Per device, like the theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Sidebar,
    Headless,
}

/// The layouts this device offers: a window for each program takes a device
/// whose panes leave for windows of their own (`OsFacts::floats`).
pub fn layouts() -> &'static [Layout] {
    match crate::contract::os().facts().floats {
        true => &[Layout::Sidebar, Layout::Headless],
        false => &[Layout::Sidebar],
    }
}

/// The layout this device picked; none until the launcher's last step
/// asked (`Screen::Layout`), or where it kept one it does not offer. The menu
/// bar an earlier build kept is read as the sidebar (docs/moves.md).
pub fn load_layout() -> Option<Layout> {
    let kept = match read_prefs().unwrap_or_default()["layout"].as_str() {
        Some("sidebar" | "menu_bar") => Some(Layout::Sidebar),
        Some("headless") => Some(Layout::Headless),
        _ => None,
    };
    kept.filter(|layout| layouts().contains(layout))
}

pub fn save_layout(layout: Layout) -> Landing {
    let word = match layout {
        Layout::Sidebar => "sidebar",
        Layout::Headless => "headless",
    };
    edit_prefs(move |prefs| prefs["layout"] = serde_json::json!(word))
}

pub fn load_launcher_shortcut() -> Option<String> {
    read_prefs().unwrap_or_default()["launcher_shortcut"]
        .as_str()
        .map(str::to_owned)
}

pub fn save_launcher_shortcut(chosen: Option<&str>) -> Landing {
    let chosen = chosen.map(str::to_owned);
    edit_prefs(move |prefs| match &chosen {
        None => {
            if let Some(prefs) = prefs.as_object_mut() {
                prefs.remove("launcher_shortcut");
            }
        }
        Some(chord) => prefs["launcher_shortcut"] = serde_json::json!(chord),
    })
}

pub fn load_sidebar_width() -> Option<f32> {
    read_prefs().unwrap_or_default()["sidebar_width"]
        .as_f64()
        .map(|width| width as f32)
}

pub fn save_sidebar_width(width: f32) -> Landing {
    edit_prefs(move |prefs| prefs["sidebar_width"] = serde_json::json!(width))
}

pub fn load_open_groups() -> Vec<String> {
    let prefs = read_prefs().unwrap_or_default();
    let listed = prefs["open_groups"].as_array().cloned().unwrap_or_default();
    listed
        .iter()
        .filter_map(|group| group.as_str().map(str::to_owned))
        .collect()
}

pub fn save_group_open(group: &str, open: bool) -> Landing {
    listed_in("open_groups", group, open)
}

fn listed_in(list: &'static str, name: &str, listed: bool) -> Landing {
    let name = name.to_owned();
    edit_prefs(move |prefs| {
        let mut names = prefs[list].as_array().cloned().unwrap_or_default();
        names.retain(|it| it != name.as_str());
        if listed {
            names.push(name.as_str().into());
        }
        prefs[list] = names.into();
    })
}

pub fn load_login_asked() -> bool {
    let prefs = read_prefs().unwrap_or_default();
    prefs["login_asked"].as_bool().unwrap_or(false)
}

pub fn save_login_asked(asked: bool) -> Landing {
    edit_prefs(move |prefs| prefs["login_asked"] = serde_json::json!(asked))
}

/// Whether the intro still waits for this device's first person: nobody has gone past it, and no
/// network was ever kept here. Prefs that do not read are no first install.
pub fn load_intro_waits() -> bool {
    read_prefs().is_ok_and(|prefs| {
        prefs["intro_passed"].as_bool() != Some(true) && !super::networks::ever_kept(&prefs)
    })
}

pub fn save_intro_passed() -> Landing {
    edit_prefs(|prefs| prefs["intro_passed"] = serde_json::json!(true))
}

/// Whether the launcher's drawings move; on unless turned off.
pub fn load_motion() -> bool {
    read_prefs().unwrap_or_default()["motion"]
        .as_bool()
        .unwrap_or(true)
}

pub fn save_motion(on: bool) -> Landing {
    edit_prefs(move |prefs| prefs["motion"] = serde_json::json!(on))
}

/// Whether debug mode is on (the phone's App settings: the perf counters
/// on, what each program costs shown); off unless turned on.
pub fn load_debug() -> bool {
    read_prefs().unwrap_or_default()["debug"]
        .as_bool()
        .unwrap_or(false)
}

pub fn save_debug(on: bool) -> Landing {
    edit_prefs(move |prefs| prefs["debug"] = serde_json::json!(on))
}

/// Whether this device asked its person, once, how it is to check them.
pub fn has_asked_how_it_checks() -> bool {
    read_prefs().unwrap_or_default()["asked_how_it_checks"]
        .as_bool()
        .unwrap_or(false)
}

pub fn asked_how_it_checks() -> Landing {
    edit_prefs(|prefs| prefs["asked_how_it_checks"] = serde_json::json!(true))
}

pub fn load_haptics() -> Haptics {
    let prefs = read_prefs().unwrap_or_default();
    let first = Haptics::default();
    Haptics {
        on: prefs["haptics"].as_bool().unwrap_or(first.on),
        murmur: prefs["haptics_murmur"].as_bool().unwrap_or(first.murmur),
    }
}

pub fn save_haptics(haptics: Haptics) -> Landing {
    edit_prefs(move |prefs| {
        prefs["haptics"] = serde_json::json!(haptics.on);
        prefs["haptics_murmur"] = serde_json::json!(haptics.murmur);
    })
}

pub fn load_openh264() -> bool {
    read_prefs().unwrap_or_default()["openh264"]
        .as_bool()
        .unwrap_or(true)
}

pub fn save_openh264(on: bool) -> Landing {
    edit_prefs(move |prefs| prefs["openh264"] = serde_json::json!(on))
}

pub fn load_text_size() -> Option<u64> {
    read_prefs().unwrap_or_default()["text_size"].as_u64()
}

pub fn save_text_size(points: Option<u64>) -> Landing {
    edit_prefs(move |prefs| match points {
        None => {
            if let Some(prefs) = prefs.as_object_mut() {
                prefs.remove("text_size");
            }
        }
        Some(points) => prefs["text_size"] = serde_json::json!(points),
    })
}

const DEFAULT_PICTURE_BYTES: u64 = 64 << 20;
const DEFAULT_PICTURE_DECODE_BYTES: u64 = 256 << 20;
const DEFAULT_SVG_RASTER_BYTES: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryBounds {
    pub picture_bytes: u64,
    pub picture_decode_bytes: u64,
    pub svg_raster_bytes: u64,
}

pub fn load_memory_bounds() -> MemoryBounds {
    let prefs = read_prefs().unwrap_or_default();
    let memory = &prefs["memory"];
    let bytes = |key: &str, default: u64| memory[key].as_u64().unwrap_or(default);
    MemoryBounds {
        picture_bytes: bytes("picture_bytes", DEFAULT_PICTURE_BYTES),
        picture_decode_bytes: bytes("picture_decode_bytes", DEFAULT_PICTURE_DECODE_BYTES),
        svg_raster_bytes: bytes("svg_raster_bytes", DEFAULT_SVG_RASTER_BYTES),
    }
}

#[cfg(not(test))]
pub fn memory_bounds() -> MemoryBounds {
    static BOUNDS: std::sync::OnceLock<MemoryBounds> = std::sync::OnceLock::new();
    *BOUNDS.get_or_init(load_memory_bounds)
}

/// A test's bounds are its own thread's, as its prefs are.
#[cfg(test)]
pub fn memory_bounds() -> MemoryBounds {
    thread_local! {
        static BOUNDS: MemoryBounds = load_memory_bounds();
    }
    BOUNDS.with(|bounds| *bounds)
}

/// The picture memory of a test whose pictures are small, set before it first looks at one.
#[cfg(test)]
pub fn hold_pictures_in(bytes: u64) {
    let set = edit_prefs(move |prefs| prefs["memory"]["picture_bytes"] = serde_json::json!(bytes));
    assert!(set.stands());
    assert_eq!(memory_bounds().picture_bytes, bytes);
}

pub fn device_view_bytes() -> u64 {
    static DEVICE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *DEVICE.get_or_init(|| device_view_bytes_under(crate::contract::os().memory_limit()))
}

fn device_view_bytes_under(device_memory_limit: Option<u64>) -> u64 {
    let wasm32_memory = view_meter::WASM32_MEMORY_BYTES;
    device_memory_limit.map_or(wasm32_memory, |limit| limit.min(wasm32_memory))
}

pub fn load_view_bytes() -> Option<u64> {
    read_prefs().unwrap_or_default()["memory"]["view_bytes"].as_u64()
}

pub fn save_view_bytes(bytes: Option<u64>) -> Landing {
    edit_prefs(move |prefs| match bytes {
        None => {
            let memory = prefs
                .get_mut("memory")
                .and_then(serde_json::Value::as_object_mut);
            if let Some(memory) = memory {
                memory.remove("view_bytes");
            }
        }
        Some(bytes) => prefs["memory"]["view_bytes"] = serde_json::json!(bytes),
    })
}

fn kept_view_bytes() -> AtomicU64 {
    AtomicU64::new(load_view_bytes().unwrap_or_else(device_view_bytes))
}

#[cfg(not(any(test, feature = "test-support")))]
fn running_view_bytes() -> &'static AtomicU64 {
    static RUNNING: std::sync::OnceLock<AtomicU64> = std::sync::OnceLock::new();
    RUNNING.get_or_init(kept_view_bytes)
}

/// A test's setting is its own thread's, as its prefs are.
#[cfg(any(test, feature = "test-support"))]
fn running_view_bytes() -> &'static AtomicU64 {
    thread_local! {
        static RUNNING: &'static AtomicU64 = Box::leak(Box::new(kept_view_bytes()));
    }
    RUNNING.with(|running| *running)
}

pub fn view_bytes() -> u64 {
    running_view_bytes().load(Ordering::Relaxed)
}

pub fn seat_views_in(bytes: u64) {
    running_view_bytes().store(bytes, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_bounds_read_each_key_and_keep_the_default_for_a_missing_one() {
        let defaults = load_memory_bounds();
        assert!(
            edit_prefs(|prefs| {
                prefs["memory"] = serde_json::json!({"picture_bytes": 1024, "view_bytes": 2048})
            })
            .stands()
        );
        assert_eq!(
            load_memory_bounds(),
            MemoryBounds {
                picture_bytes: 1024,
                ..defaults
            }
        );
        assert_eq!(load_view_bytes(), Some(2048));
    }

    #[test]
    fn a_view_holds_a_whole_wasm32_memory_unless_the_device_holds_less() {
        let wasm32_memory = 1 << 32;
        assert_eq!(view_meter::WASM32_MEMORY_BYTES, wasm32_memory);
        assert_eq!(device_view_bytes_under(None), wasm32_memory);
        assert_eq!(
            device_view_bytes_under(Some(2 << 30)),
            2 << 30,
            "a process limit the OS sets"
        );
        assert_eq!(
            device_view_bytes_under(Some(3 << 30)),
            3 << 30,
            "a 3 GiB phone's physical memory"
        );
        assert_eq!(device_view_bytes_under(Some(16 << 30)), wasm32_memory);
        assert_eq!(
            device_view_bytes(),
            64 << 20,
            "the test host's process limit"
        );
    }

    #[test]
    fn the_view_memory_reads_back_as_saved_and_the_device_default_is_no_key() {
        assert_eq!(load_view_bytes(), None);
        assert!(
            edit_prefs(|prefs| { prefs["memory"] = serde_json::json!({"picture_bytes": 1024}) })
                .stands()
        );
        assert!(save_view_bytes(Some(512 << 20)).stands());
        assert_eq!(load_view_bytes(), Some(512 << 20));
        assert!(save_view_bytes(None).stands());
        assert_eq!(load_view_bytes(), None);
        let prefs = read_prefs().expect("the prefs read");
        assert_eq!(prefs["memory"], serde_json::json!({"picture_bytes": 1024}));
        assert!(
            save_view_bytes(None).stands(),
            "no key to take is no change"
        );
    }

    #[test]
    fn the_appearance_reads_back_as_saved_and_system_is_no_key() {
        assert_eq!(load_appearance(), Appearance::System);
        for mode in [Appearance::Dark, Appearance::Light] {
            assert!(save_appearance(mode).stands());
            assert_eq!(load_appearance(), mode);
        }
        assert!(save_appearance(Appearance::System).stands());
        assert_eq!(load_appearance(), Appearance::System);
        assert!(read_prefs().unwrap().get("appearance").is_none());
    }

    #[test]
    fn haptics_are_on_and_the_murmur_off_until_chosen_and_read_back_as_saved() {
        assert_eq!(load_haptics(), Haptics::default());
        let quiet = Haptics {
            on: false,
            murmur: true,
        };
        assert!(save_haptics(quiet).stands());
        assert_eq!(load_haptics(), quiet);
    }

    #[test]
    fn debug_mode_is_off_until_turned_on_and_reads_back_as_saved() {
        assert!(!load_debug());
        assert!(save_debug(true).stands());
        assert!(load_debug());
        assert!(save_debug(false).stands());
        assert!(!load_debug());
    }

    #[test]
    fn the_text_size_reads_back_as_saved_and_the_default_is_no_key() {
        assert_eq!(load_text_size(), None);
        assert!(save_text_size(Some(21)).stands());
        assert_eq!(load_text_size(), Some(21));
        assert!(save_text_size(None).stands());
        assert_eq!(load_text_size(), None);
        assert!(read_prefs().unwrap().get("text_size").is_none());
    }

    #[test]
    fn the_intro_waits_on_a_device_with_no_network_until_someone_goes_past_it() {
        assert!(load_intro_waits(), "a first install");
        assert!(save_debug(true).stands());
        assert!(load_intro_waits(), "another key says nothing of it");
        assert!(save_intro_passed().stands());
        assert!(!load_intro_waits(), "and it is kept");
    }

    #[test]
    fn the_intro_never_waits_on_a_device_that_kept_a_network_even_once_it_is_gone() {
        let node = "http://127.0.0.1:1";
        assert!(load_intro_waits());
        crate::backend::note_endpoint(
            crate::backend::RecentEndpoint {
                url: node.to_owned(),
                network: "garden".to_owned(),
                ..Default::default()
            },
            None,
        );
        assert!(!load_intro_waits());
        crate::backend::forget_endpoint(node);
        assert!(crate::backend::networks().is_empty());
        assert!(!load_intro_waits());
        assert!(read_prefs().unwrap().get("intro_passed").is_none());
    }

    #[test]
    fn the_layout_is_none_until_chosen_and_reads_back_as_saved() {
        assert_eq!(load_layout(), None);
        assert!(save_layout(Layout::Sidebar).stands());
        assert_eq!(load_layout(), Some(Layout::Sidebar));
        assert_eq!(read_prefs().unwrap()["layout"], "sidebar");
        assert!(save_layout(Layout::Headless).stands());
        assert_eq!(load_layout(), Some(Layout::Headless));
        assert_eq!(read_prefs().unwrap()["layout"], "headless");
    }

    #[test]
    fn a_menu_bar_an_earlier_build_kept_opens_as_the_sidebar_with_nothing_asked() {
        let kept = edit_prefs(|prefs| prefs["layout"] = serde_json::json!("menu_bar"));
        assert!(kept.stands());
        assert_eq!(load_layout(), Some(Layout::Sidebar));
    }

    #[test]
    fn a_device_of_one_window_has_the_sidebar_alone_whatever_it_kept() {
        assert!(layouts().contains(&Layout::Headless));
        assert!(save_layout(Layout::Headless).stands());
        assert_eq!(load_layout(), Some(Layout::Headless));
        crate::contract::testing::floats_for_test(false);
        assert_eq!(layouts(), [Layout::Sidebar]);
        assert_eq!(load_layout(), None);
        assert!(save_layout(Layout::Sidebar).stands());
        assert_eq!(load_layout(), Some(Layout::Sidebar));
    }

    #[test]
    fn the_launcher_shortcut_is_none_until_chosen_and_reads_back_as_chosen() {
        assert_eq!(load_launcher_shortcut(), None);
        assert!(save_launcher_shortcut(Some("Ctrl+Alt+K")).stands());
        assert_eq!(load_launcher_shortcut().as_deref(), Some("Ctrl+Alt+K"));
        assert!(save_launcher_shortcut(Some("")).stands());
        assert_eq!(load_launcher_shortcut().as_deref(), Some(""));
        assert!(save_launcher_shortcut(None).stands());
        assert!(read_prefs().unwrap().get("launcher_shortcut").is_none());
        assert_eq!(load_launcher_shortcut(), None);
    }

    #[test]
    fn unparsable_prefs_are_set_aside_and_the_next_write_lands_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        std::fs::write(&path, br#"{"appearance": "da"#).unwrap();
        assert_eq!(read_prefs_at(&path).unwrap(), serde_json::json!({}));
        noded_client::fs::settled();
        assert_eq!(
            std::fs::read(dir.path().join("prefs.json.bad")).unwrap(),
            br#"{"appearance": "da"#
        );
        assert!(!path.exists());
        let prefs = serde_json::json!({"appearance": "dark", "motion": false});
        let whole = prefs.clone();
        assert!(edit_prefs_at(&path, move |now| *now = whole.clone()).stands());
        assert_eq!(read_prefs_at(&path).unwrap(), prefs);
    }

    #[test]
    fn unreadable_prefs_refuse_a_save_and_keep_every_key() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let kept = br#"{"appearance": "dark", "endpoints": []}"#;
        std::fs::write(&path, kept).unwrap();
        if !crate::backend::unreadable_for_test(&path) {
            return;
        }
        assert!(read_prefs_at(&path).is_err());
        let saved = edit_prefs_at(&path, |prefs| prefs["motion"] = serde_json::json!(false));
        assert!(!saved.stands());
        assert!(disk::unkept().borrow().contains_key(&path), "not said");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(edit_prefs_at(&path, |prefs| prefs["debug"] = serde_json::json!(true)).stands());
        assert_eq!(
            read_prefs_at(&path).unwrap(),
            serde_json::json!({"appearance": "dark", "endpoints": [], "motion": false, "debug": true}),
            "the refused save lands with the next, over the keys kept"
        );
    }

    #[test]
    fn a_save_keeps_what_another_instance_wrote_since_this_one_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        assert!(edit_prefs_at(&path, |prefs| prefs["motion"] = false.into()).stands());
        assert_eq!(
            read_prefs_at(&path).unwrap(),
            serde_json::json!({"motion": false})
        );
        std::fs::write(&path, br#"{"motion": false, "endpoints": ["theirs"]}"#).unwrap();
        assert!(edit_prefs_at(&path, |prefs| prefs["debug"] = true.into()).stands());
        assert_eq!(
            read_prefs_at(&path).unwrap(),
            serde_json::json!({"motion": false, "endpoints": ["theirs"], "debug": true})
        );
    }

    #[test]
    fn a_name_listed_twice_stands_once_and_one_taken_out_leaves_the_rest() {
        assert!(save_group_open("work", true).stands());
        assert!(save_group_open("play", true).stands());
        assert!(save_group_open("work", true).stands());
        assert_eq!(load_open_groups(), ["play", "work"]);
        assert!(save_group_open("play", false).stands());
        assert_eq!(load_open_groups(), ["work"]);
    }

    #[test]
    fn a_save_is_made_off_the_callers_thread_and_reads_back_before_the_disk_takes_it() {
        let (tell, made_on) = std::sync::mpsc::channel();
        let made = edit_prefs(move |_| {
            let _ = tell.send(std::thread::current().id());
        });
        assert!(made.stands());
        assert_ne!(made_on.recv().unwrap(), std::thread::current().id());

        let path = prefs_path();
        let other_instance = crate::contract::os()
            .disk()
            .hold(&disk::beside(&path, "lock"));
        let other_instance = futures::executor::block_on(other_instance).unwrap();
        let saved = save_appearance(Appearance::Dark);
        assert_eq!(load_appearance(), Appearance::Dark);
        assert!(!path.exists(), "written past the instance that holds it");
        drop(other_instance);
        assert!(saved.stands());
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept["appearance"], "dark");
    }

    #[test]
    fn overlapping_edits_each_land() {
        const EDITS: usize = 24;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let both = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for writer in 0..2 {
                let (path, both) = (&path, &both);
                scope.spawn(move || {
                    both.wait();
                    for at in 0..EDITS {
                        let saved = edit_prefs_at(path, move |prefs| {
                            prefs[format!("{writer}-{at}")] = true.into();
                        });
                        assert!(saved.stands());
                    }
                });
            }
        });
        let kept = read_prefs_at(&path).unwrap();
        assert_eq!(kept.as_object().unwrap().len(), 2 * EDITS);
    }
}
