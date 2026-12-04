//! Where the app keeps what is ITS OWN — its preferences, its log, its
//! caches — as distinct from a network's files, which live in that network's
//! workspace under the ducktape home. The one thing of the app's under the
//! home is a network's key directory, `remotes/<name>` (`Dirs::remotes`, bound by `noded_client::keyring::bind`),
//! so two networks on one machine share no key, and the app's state outlives
//! any one of them.
//!
//! The platform's own conventions, no library: XDG on Linux
//! (`$XDG_CONFIG_HOME`, `$XDG_STATE_HOME`, `$XDG_CACHE_HOME`, else
//! `~/.config`, `~/.local/state`, `~/.cache`) and `~/Library/Application
//! Support`, `~/Library/Logs`, `~/Library/Caches` on macOS. An XDG variable
//! set explicitly wins on EVERY platform: that is how a rig or a test points
//! the app at a scratch directory without touching the real one.

use ducktape_host::backend::app_log::Launches;
use std::ffi::OsString;
use std::path::PathBuf;

const APP: &str = "ducktape";
const CONFIG: [&str; 3] = ["XDG_CONFIG_HOME", ".config", "Library/Application Support"];
const PROFILES: &str = "profiles";
const PREFS: &str = "prefs.json";

static PROFILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(crate) fn name_profile(name: &str) -> Result<(), String> {
    a_profile(name)?;
    PROFILE
        .set(name.to_owned())
        .map_err(|_| "this launch has named its profile already".to_owned())
}

fn a_profile(name: &str) -> Result<(), String> {
    match a_profile_name(name) {
        true => Ok(()),
        false => Err(format!(
            "{name:?} is no profile name: letters, digits, '-', '_' and '.', and no '.' first"
        )),
    }
}

fn a_profile_name(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    !name.is_empty() && !name.starts_with('.') && name.chars().all(allowed)
}

pub(crate) fn profile_named() -> Option<&'static str> {
    PROFILE.get().map(String::as_str)
}

pub(crate) fn under_profile(dir: PathBuf) -> PathBuf {
    profiled(dir, profile_named())
}

fn profiled(dir: PathBuf, profile: Option<&str>) -> PathBuf {
    match profile {
        Some(name) => dir.join(PROFILES).join(name),
        None => dir,
    }
}

pub(crate) fn config_dir() -> Result<PathBuf, String> {
    install_config_dir().map(under_profile)
}

pub(crate) fn install_config_dir() -> Result<PathBuf, String> {
    let [var, linux, macos] = CONFIG;
    platform_dir(var, linux, macos)
}

pub(crate) fn config_dir_of(profile: &str) -> Result<PathBuf, String> {
    a_profile(profile)?;
    Ok(profiled(install_config_dir()?, Some(profile)))
}

pub(crate) fn original_prefs() -> Option<serde_json::Value> {
    let bytes = std::fs::read(install_config_dir().ok()?.join(PREFS)).ok()?;
    let mut prefs: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    prefs.as_object_mut()?.remove("endpoints");
    Some(prefs)
}

pub(crate) fn config_is_default() -> bool {
    let [var, linux, macos] = CONFIG;
    let default = resolve_override_or_platform_home(
        None,
        std::env::var_os("HOME"),
        var,
        platform_default(linux, macos),
    );
    config_dir().ok() == default.ok()
}

pub(crate) fn data_dir() -> Result<PathBuf, String> {
    install_data_dir().map(under_profile)
}

pub(crate) fn install_data_dir() -> Result<PathBuf, String> {
    platform_dir(
        "XDG_DATA_HOME",
        ".local/share",
        "Library/Application Support",
    )
}

pub(crate) fn state_dir() -> Result<PathBuf, String> {
    install_state_dir().map(under_profile)
}

fn install_state_dir() -> Result<PathBuf, String> {
    platform_dir("XDG_STATE_HOME", ".local/state", "Library/Logs")
}

pub(crate) fn cache_dir() -> Result<PathBuf, String> {
    install_cache_dir().map(under_profile)
}

fn install_cache_dir() -> Result<PathBuf, String> {
    platform_dir("XDG_CACHE_HOME", ".cache", "Library/Caches")
}

pub(crate) fn profile_dirs(profile: &str) -> Result<Vec<PathBuf>, String> {
    a_profile(profile)?;
    let installs = [
        install_config_dir()?,
        install_data_dir()?,
        install_state_dir()?,
        install_cache_dir()?,
    ];
    Ok(profiles_of(installs, profile))
}

fn profiles_of(installs: [PathBuf; 4], profile: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in installs.map(|dir| profiled(dir, Some(profile))) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

pub fn app_log_files() -> Result<Launches, String> {
    Ok(Launches::in_dir(&state_dir()?))
}

pub fn app_log_path() -> Result<PathBuf, String> {
    Ok(app_log_files()?.path().to_path_buf())
}

fn platform_dir(
    xdg_var: &str,
    linux_default: &str,
    macos_default: &str,
) -> Result<PathBuf, String> {
    resolve_override_or_platform_home(
        std::env::var_os(xdg_var),
        std::env::var_os("HOME"),
        xdg_var,
        platform_default(linux_default, macos_default),
    )
}

fn platform_default<'a>(linux_default: &'a str, macos_default: &'a str) -> &'a str {
    match cfg!(target_os = "macos") {
        true => macos_default,
        false => linux_default,
    }
}

fn resolve_override_or_platform_home(
    explicit: Option<OsString>,
    home: Option<OsString>,
    xdg_var: &str,
    default: &str,
) -> Result<PathBuf, String> {
    if let Some(base) = explicit.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(base).join(APP));
    }
    let home = home
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("cannot resolve the app directory — set ${xdg_var} or $HOME"))?;
    Ok(PathBuf::from(home).join(default).join(APP))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_xdg_variable_wins_and_an_empty_one_is_unset() {
        let explicit = resolve_override_or_platform_home(
            Some("/scratch/cfg".into()),
            Some("/home/op".into()),
            "XDG_CONFIG_HOME",
            ".config",
        );
        assert_eq!(explicit.unwrap(), PathBuf::from("/scratch/cfg/ducktape"));
        let empty = resolve_override_or_platform_home(
            Some("".into()),
            Some("/home/op".into()),
            "XDG_CONFIG_HOME",
            ".config",
        );
        assert_eq!(empty.unwrap(), PathBuf::from("/home/op/.config/ducktape"));
        let homeless = resolve_override_or_platform_home(None, None, "XDG_CONFIG_HOME", ".config")
            .unwrap_err();
        assert!(homeless.contains("XDG_CONFIG_HOME"), "{homeless}");
    }

    #[test]
    fn a_profile_moves_a_folder_under_profiles_and_no_profile_keeps_it() {
        let base = PathBuf::from("/home/op/.config/ducktape");
        assert_eq!(
            profiled(base.clone(), Some("duckpond-725bcad1")),
            PathBuf::from("/home/op/.config/ducktape/profiles/duckpond-725bcad1")
        );
        assert_eq!(profiled(base.clone(), None), base);
    }

    #[test]
    fn a_profiles_folders_are_each_install_folders_once() {
        let support = PathBuf::from("/Users/p/Library/Application Support/ducktape");
        let logs = PathBuf::from("/Users/p/Library/Logs/ducktape");
        let caches = PathBuf::from("/Users/p/Library/Caches/ducktape");
        let installs = [
            support.clone(),
            support.clone(),
            logs.clone(),
            caches.clone(),
        ];
        let profile = |dir: &PathBuf| dir.join("profiles").join("home-net-3f2a");
        assert_eq!(
            profiles_of(installs, "home-net-3f2a"),
            vec![profile(&support), profile(&logs), profile(&caches)]
        );
    }

    #[test]
    fn a_profile_name_is_one_plain_folder_name() {
        assert!(a_profile_name("duckpond-725bcad1"));
        for refused in ["", ".", "..", ".hidden", "a/b", "a b"] {
            assert!(!a_profile_name(refused), "{refused:?}");
        }
    }

    #[test]
    fn no_folder_is_named_for_a_name_no_profile_takes() {
        let refused = config_dir_of("duckpond#725bcad1").unwrap_err();
        assert!(refused.contains("is no profile name"), "{refused}");
    }
}
