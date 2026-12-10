//! `prefs.json` in the config directory. Appearance, motion, the layout and
//! the memory a view and its pictures may hold are read and written here;
//! the recent-nodes list (`endpoints`) and the notification prefs
//! (`runtime::notify`) go through [`read_prefs`] and [`edit_prefs`] too.

fn prefs_path() -> Option<std::path::PathBuf> {
    Some(super::dirs().config.join("prefs.json"))
}

/// What `prefs.json` holds. A missing file reads as `{}`; an unreadable one
/// is an error, so no write lands over keys this read could not see.
pub fn read_prefs() -> std::io::Result<serde_json::Value> {
    let _timed = crate::perf::time(crate::perf::Key::Shell, "io.read_prefs");
    #[cfg(any(test, feature = "test-support"))]
    READS.with(|reads| reads.set(reads.get() + 1));
    prefs_path().map_or_else(|| Ok(serde_json::json!({})), |path| read_prefs_at(&path))
}

/// Reads, changes and writes back `prefs.json`; written only where `change`
/// moved something. False when nothing landed, as when the file could not be
/// read.
pub fn edit_prefs(change: impl FnOnce(&mut serde_json::Value)) -> bool {
    let _timed = crate::perf::time(crate::perf::Key::Shell, "io.write_prefs");
    prefs_path().is_some_and(|path| edit_prefs_at(&path, change))
}

fn read_prefs_at(path: &std::path::Path) -> std::io::Result<serde_json::Value> {
    super::read_or_set_aside(path, |bytes| serde_json::from_slice(bytes))
        .map(|prefs| prefs.unwrap_or_else(|| serde_json::json!({})))
        .inspect_err(|error| {
            tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "prefs unreadable");
        })
}

fn edit_prefs_at(path: &std::path::Path, change: impl FnOnce(&mut serde_json::Value)) -> bool {
    let Ok(mut prefs) = read_prefs_at(path) else {
        return false;
    };
    let before = prefs.clone();
    change(&mut prefs);
    if prefs == before {
        return true;
    }
    serde_json::to_vec_pretty(&prefs).ok().is_some_and(|bytes| {
        crate::contract::os()
            .disk()
            .write(path, &bytes, false)
            .is_ok()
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

pub fn save_appearance(mode: Appearance) -> bool {
    edit_prefs(|prefs| match mode {
        Appearance::System => {
            if let Some(prefs) = prefs.as_object_mut() {
                prefs.remove("appearance");
            }
        }
        Appearance::Light => prefs["appearance"] = serde_json::json!("light"),
        Appearance::Dark => prefs["appearance"] = serde_json::json!("dark"),
    })
}

pub fn load_look() -> design::Look {
    let prefs = read_prefs().unwrap_or_default();
    let pairs = prefs["look"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, key)| Some((name.as_str(), key.as_str()?)));
    design::Look::from_pairs(pairs)
}

pub fn save_look(look: design::Look) -> bool {
    edit_prefs(|prefs| {
        let is_original = look == design::Look::default();
        match (is_original, prefs.as_object_mut()) {
            (true, Some(prefs)) => {
                prefs.remove("look");
            }
            (true, None) => {}
            (false, _) => {
                let keys = look
                    .pairs()
                    .into_iter()
                    .map(|(name, key)| (name.to_owned(), serde_json::json!(key)))
                    .collect();
                prefs["look"] = serde_json::Value::Object(keys);
            }
        }
    })
}

/// Where the programs are listed: across the top, down the side, or with no
/// main window at all, each program in a window of its own. Per device, like
/// the theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    MenuBar,
    Sidebar,
    Headless,
}

/// The layout this device picked; none until the launcher's last step
/// asked (`Screen::Layout`).
pub fn load_layout() -> Option<Layout> {
    match read_prefs().unwrap_or_default()["layout"].as_str() {
        Some("menu_bar") => Some(Layout::MenuBar),
        Some("sidebar") => Some(Layout::Sidebar),
        Some("headless") => Some(Layout::Headless),
        _ => None,
    }
}

pub fn save_layout(layout: Layout) -> bool {
    let word = match layout {
        Layout::MenuBar => "menu_bar",
        Layout::Sidebar => "sidebar",
        Layout::Headless => "headless",
    };
    edit_prefs(|prefs| prefs["layout"] = serde_json::json!(word))
}

pub fn load_launcher_shortcut() -> Option<String> {
    read_prefs().unwrap_or_default()["launcher_shortcut"]
        .as_str()
        .map(str::to_owned)
}

pub fn save_launcher_shortcut(chosen: Option<&str>) -> bool {
    edit_prefs(|prefs| match chosen {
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

pub fn save_sidebar_width(width: f32) -> bool {
    edit_prefs(|prefs| prefs["sidebar_width"] = serde_json::json!(width))
}

pub fn load_open_groups() -> Vec<String> {
    let prefs = read_prefs().unwrap_or_default();
    let listed = prefs["open_groups"].as_array().cloned().unwrap_or_default();
    listed
        .iter()
        .filter_map(|group| group.as_str().map(str::to_owned))
        .collect()
}

pub fn save_open_groups(groups: &[String]) -> bool {
    edit_prefs(|prefs| prefs["open_groups"] = serde_json::json!(groups))
}

pub fn load_halos_off() -> Vec<String> {
    let prefs = read_prefs().unwrap_or_default();
    let listed = prefs["halos_off"].as_array().cloned().unwrap_or_default();
    listed
        .iter()
        .filter_map(|chain| chain.as_str().map(str::to_owned))
        .collect()
}

pub fn save_halos_off(chains: &[String]) -> bool {
    edit_prefs(|prefs| prefs["halos_off"] = serde_json::json!(chains))
}

/// Whether the launcher's drawings move; on unless turned off.
pub fn load_motion() -> bool {
    read_prefs().unwrap_or_default()["motion"]
        .as_bool()
        .unwrap_or(true)
}

pub fn save_motion(on: bool) -> bool {
    edit_prefs(|prefs| prefs["motion"] = serde_json::json!(on))
}

/// Whether debug mode is on (the phone's App settings: the perf counters
/// on, what each program costs shown); off unless turned on.
pub fn load_debug() -> bool {
    read_prefs().unwrap_or_default()["debug"]
        .as_bool()
        .unwrap_or(false)
}

pub fn save_debug(on: bool) -> bool {
    edit_prefs(|prefs| prefs["debug"] = serde_json::json!(on))
}

/// Where a web link the app opens goes; per device, like the theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebLinks {
    /// A ducktape Browser tab, where this build has one.
    #[default]
    Ducktape,
    /// The system's default browser.
    SystemBrowser,
}

pub fn load_web_links() -> WebLinks {
    match read_prefs().unwrap_or_default()["web_links"].as_str() {
        Some("system_browser") => WebLinks::SystemBrowser,
        _ => WebLinks::Ducktape,
    }
}

pub fn save_web_links(choice: WebLinks) -> bool {
    edit_prefs(|prefs| match choice {
        WebLinks::Ducktape => {
            if let Some(prefs) = prefs.as_object_mut() {
                prefs.remove("web_links");
            }
        }
        WebLinks::SystemBrowser => prefs["web_links"] = serde_json::json!("system_browser"),
    })
}

pub fn load_text_size() -> Option<u64> {
    read_prefs().unwrap_or_default()["text_size"].as_u64()
}

pub fn save_text_size(points: Option<u64>) -> bool {
    edit_prefs(|prefs| match points {
        None => {
            if let Some(prefs) = prefs.as_object_mut() {
                prefs.remove("text_size");
            }
        }
        Some(points) => prefs["text_size"] = serde_json::json!(points),
    })
}

/// This device's public key on the network `keyring` names, hex, as last
/// seated there (`Account::unlocked`): whose notices that network's
/// notifiers run for while another is in hand (`runtime::follow`), no key
/// store asked. None before its first seat with this build.
pub fn device_key_of(keyring: &str) -> Option<String> {
    let prefs = read_prefs().ok()?;
    prefs["device_keys"][keyring].as_str().map(str::to_owned)
}

/// `key` (hex) kept as this device's public key on `keyring`'s network:
/// [`device_key_of`] from then on.
pub fn note_device_key(keyring: &str, key: &str) -> bool {
    edit_prefs(|prefs| prefs["device_keys"][keyring] = serde_json::json!(key))
}

const DEFAULT_PICTURE_BYTES: u64 = 64 << 20;
const DEFAULT_SVG_RASTER_BYTES: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryBounds {
    pub picture_bytes: u64,
    pub svg_raster_bytes: u64,
}

pub fn load_memory_bounds() -> MemoryBounds {
    let prefs = read_prefs().unwrap_or_default();
    let memory = &prefs["memory"];
    let bytes = |key: &str, default: u64| memory[key].as_u64().unwrap_or(default);
    MemoryBounds {
        picture_bytes: bytes("picture_bytes", DEFAULT_PICTURE_BYTES),
        svg_raster_bytes: bytes("svg_raster_bytes", DEFAULT_SVG_RASTER_BYTES),
    }
}

pub fn memory_bounds() -> MemoryBounds {
    static BOUNDS: std::sync::OnceLock<MemoryBounds> = std::sync::OnceLock::new();
    *BOUNDS.get_or_init(load_memory_bounds)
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

pub fn save_view_bytes(bytes: Option<u64>) -> bool {
    edit_prefs(|prefs| match bytes {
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

fn running_view_bytes() -> &'static std::sync::atomic::AtomicU64 {
    static RUNNING: std::sync::OnceLock<std::sync::atomic::AtomicU64> = std::sync::OnceLock::new();
    RUNNING.get_or_init(|| {
        std::sync::atomic::AtomicU64::new(load_view_bytes().unwrap_or_else(device_view_bytes))
    })
}

pub fn view_bytes() -> u64 {
    running_view_bytes().load(std::sync::atomic::Ordering::Relaxed)
}

pub fn seat_views_in(bytes: u64) {
    running_view_bytes().store(bytes, std::sync::atomic::Ordering::Relaxed);
}

pub fn load_verification(chain: &str, node: &str) -> bool {
    read_prefs().unwrap_or_default()["verification"][chain][node]
        .as_bool()
        .unwrap_or(false)
}

pub fn save_verification(chain: &str, node: &str, verified: bool) -> bool {
    edit_prefs(|prefs| prefs["verification"][chain][node] = verified.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_defaults_to_trust_and_is_scoped_to_chain_and_node() {
        assert!(!load_verification("trust-a#one", "https://a"));
        assert!(save_verification("trust-a#one", "https://a", true));
        assert!(load_verification("trust-a#one", "https://a"));
        assert!(!load_verification("trust-a#one", "https://b"));
        assert!(!load_verification("trust-a#two", "https://a"));
        assert!(save_verification("trust-a#one", "https://a", false));
        assert!(!load_verification("trust-a#one", "https://a"));
    }

    #[test]
    fn memory_bounds_read_each_key_and_keep_the_default_for_a_missing_one() {
        let defaults = load_memory_bounds();
        assert!(edit_prefs(|prefs| {
            prefs["memory"] = serde_json::json!({"picture_bytes": 1024, "view_bytes": 2048})
        }));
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
        assert!(edit_prefs(|prefs| {
            prefs["memory"] = serde_json::json!({"picture_bytes": 1024})
        }));
        assert!(save_view_bytes(Some(512 << 20)));
        assert_eq!(load_view_bytes(), Some(512 << 20));
        assert!(save_view_bytes(None));
        assert_eq!(load_view_bytes(), None);
        let prefs = read_prefs().expect("the prefs read");
        assert_eq!(prefs["memory"], serde_json::json!({"picture_bytes": 1024}));
        assert!(save_view_bytes(None), "no key to take is no change");
    }

    #[test]
    fn the_appearance_reads_back_as_saved_and_system_is_no_key() {
        assert_eq!(load_appearance(), Appearance::System);
        for mode in [Appearance::Dark, Appearance::Light] {
            assert!(save_appearance(mode));
            assert_eq!(load_appearance(), mode);
        }
        assert!(save_appearance(Appearance::System));
        assert_eq!(load_appearance(), Appearance::System);
        assert!(read_prefs().unwrap().get("appearance").is_none());
    }

    #[test]
    fn the_look_reads_back_as_saved_and_the_original_is_no_key() {
        assert_eq!(load_look(), design::Look::default());
        let paper = design::Look {
            preset: design::look::Preset::Paper,
            accent: design::look::Accent::Blue,
            ..design::Look::default()
        };
        assert!(save_look(paper));
        assert_eq!(load_look(), paper);
        assert!(save_look(design::Look::default()));
        assert_eq!(load_look(), design::Look::default());
        assert!(read_prefs().unwrap().get("look").is_none());
    }

    #[test]
    fn debug_mode_is_off_until_turned_on_and_reads_back_as_saved() {
        assert!(!load_debug());
        assert!(save_debug(true));
        assert!(load_debug());
        assert!(save_debug(false));
        assert!(!load_debug());
    }

    #[test]
    fn web_links_open_in_ducktape_until_the_system_browser_is_chosen_and_ducktape_is_no_key() {
        assert_eq!(load_web_links(), WebLinks::Ducktape);
        assert!(save_web_links(WebLinks::SystemBrowser));
        assert_eq!(load_web_links(), WebLinks::SystemBrowser);
        assert!(save_web_links(WebLinks::Ducktape));
        assert_eq!(load_web_links(), WebLinks::Ducktape);
        assert!(read_prefs().unwrap().get("web_links").is_none());
    }

    #[test]
    fn the_text_size_reads_back_as_saved_and_the_default_is_no_key() {
        assert_eq!(load_text_size(), None);
        assert!(save_text_size(Some(21)));
        assert_eq!(load_text_size(), Some(21));
        assert!(save_text_size(None));
        assert_eq!(load_text_size(), None);
        assert!(read_prefs().unwrap().get("text_size").is_none());
    }

    #[test]
    fn the_layout_is_none_until_chosen_and_reads_back_as_saved() {
        assert_eq!(load_layout(), None);
        assert!(save_layout(Layout::Sidebar));
        assert_eq!(load_layout(), Some(Layout::Sidebar));
        assert_eq!(read_prefs().unwrap()["layout"], "sidebar");
        assert!(save_layout(Layout::MenuBar));
        assert_eq!(load_layout(), Some(Layout::MenuBar));
        assert_eq!(read_prefs().unwrap()["layout"], "menu_bar");
    }

    #[test]
    fn the_launcher_shortcut_is_none_until_chosen_and_reads_back_as_chosen() {
        assert_eq!(load_launcher_shortcut(), None);
        assert!(save_launcher_shortcut(Some("Ctrl+Alt+K")));
        assert_eq!(load_launcher_shortcut().as_deref(), Some("Ctrl+Alt+K"));
        assert!(save_launcher_shortcut(Some("")));
        assert_eq!(load_launcher_shortcut().as_deref(), Some(""));
        assert!(save_launcher_shortcut(None));
        assert!(read_prefs().unwrap().get("launcher_shortcut").is_none());
        assert_eq!(load_launcher_shortcut(), None);
    }

    #[test]
    fn unparsable_prefs_are_set_aside_and_the_next_write_lands_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        std::fs::write(&path, br#"{"appearance": "da"#).unwrap();
        assert_eq!(read_prefs_at(&path).unwrap(), serde_json::json!({}));
        assert_eq!(
            std::fs::read(dir.path().join("prefs.json.bad")).unwrap(),
            br#"{"appearance": "da"#
        );
        assert!(!path.exists());
        let prefs = serde_json::json!({"appearance": "dark", "motion": false});
        assert!(edit_prefs_at(&path, |now| *now = prefs.clone()));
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
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!saved);
        assert_eq!(std::fs::read(&path).unwrap(), kept);
    }
}
