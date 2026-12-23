//! Opening the app at login, as the OS keeps it: a LaunchAgent of the app's own on macOS, naming
//! the app's bundle so System Settings lists it as the app, an autostart entry elsewhere, each
//! launching it with `--at-login`. The OS's record is the setting.
use std::path::{Path, PathBuf};

use ducktape_host::contract::LoginItem;
use ducktape_host::locale::{Phrase, phrase};
use noded_client::words::failed_at;

use crate::shell::AT_LOGIN;

pub struct AtLogin;

pub static AT_LOGIN_ITEM: AtLogin = AtLogin;

impl LoginItem for AtLogin {
    fn registered(&self) -> rt::Fut<'static, Result<bool, Phrase>> {
        Box::pin(async move {
            let entry = entry_path()?;
            rt::task::blocking(move || registered_at(&entry))
                .await
                .map_err(|_| {
                    phrase(
                        "reading the login item did not finish",
                        "로그인 항목 읽기를 마치지 못했습니다.",
                    )
                })?
        })
    }

    fn register(&self, open_at_login: bool) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move {
            let entry = entry_path()?;
            let launch = launch()?;
            rt::task::blocking(move || registered_as(&entry, &launch, open_at_login))
                .await
                .map_err(|_| {
                    phrase(
                        "writing the login item did not finish",
                        "로그인 항목 쓰기를 마치지 못했습니다.",
                    )
                })?
        })
    }
}

fn home() -> Result<PathBuf, Phrase> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from).ok_or_else(|| {
        phrase(
            "the login item goes under $HOME, which is not set",
            "로그인 항목은 $HOME 아래에 두는데, $HOME이 설정되어 있지 않습니다.",
        )
    })
}

fn launch() -> Result<Vec<String>, Phrase> {
    let exe = std::env::current_exe().map_err(|error| {
        phrase(
            format!("Where the app itself is could not be read: {error}"),
            format!("앱이 있는 위치를 읽지 못했습니다: {error}"),
        )
    })?;
    Ok(launched_as(&exe))
}

fn written(path: &Path, text: &str) -> Result<(), Phrase> {
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    made.and_then(|()| std::fs::write(path, text))
        .map_err(|error| failed_at(path.display(), error))
}

fn removed(path: &Path) -> Result<(), Phrase> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(failed_at(path.display(), error)),
    }
}

#[cfg(any(target_os = "macos", test))]
mod launchd {
    use ducktape_host::locale::Phrase;
    use noded_client::words::failed_at;
    use std::path::{Path, PathBuf};

    pub(super) const LABEL: &str = "industries.ducktape.app.at-login";
    pub(super) const EARLIER_LABEL: &str = "industries.ducktape.app";

    pub(super) fn entry_path(home: &Path, label: &str) -> PathBuf {
        let agents = home.join("Library").join("LaunchAgents");
        agents.join(format!("{label}.plist"))
    }

    pub(super) fn launched_as(exe: &Path, at_login: &str) -> Vec<String> {
        let bundle = exe
            .ancestors()
            .find(|it| it.extension() == Some("app".as_ref()));
        match bundle {
            Some(bundle) => vec![
                "/usr/bin/open".to_owned(),
                "-a".to_owned(),
                bundle.display().to_string(),
                "--args".to_owned(),
                at_login.to_owned(),
            ],
            None => vec![exe.display().to_string(), at_login.to_owned()],
        }
    }

    fn arguments(launch: &[String]) -> String {
        launch
            .iter()
            .map(|argument| format!("\t\t<string>{}</string>\n", escaped(argument)))
            .collect()
    }

    pub(super) fn entry(launch: &[String], bundle_identifier: Option<&str>) -> String {
        let arguments = arguments(launch);
        let associated = bundle_identifier.map_or(String::new(), |identifier| {
            format!(
                "\t<key>AssociatedBundleIdentifiers</key>\n\t<array>\n\
                 \t\t<string>{}</string>\n\t</array>\n",
                escaped(identifier)
            )
        });
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n\
             \t<key>Label</key>\n\t<string>{LABEL}</string>\n\
             \t<key>ProgramArguments</key>\n\t<array>\n{arguments}\t</array>\n\
             \t<key>RunAtLoad</key>\n\t<true/>\n\
             \t<key>ProcessType</key>\n\t<string>Interactive</string>\n\
             {associated}\
             </dict>\n</plist>\n"
        )
    }

    fn escaped(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    pub(super) fn disabled_in(printed: &str, label: &str) -> bool {
        let named = format!("\"{label}\"");
        printed
            .lines()
            .filter(|line| line.contains(&named))
            .any(|line| line.contains("disabled") | line.contains("=> true"))
    }

    pub(super) fn carried_over(
        home: &Path,
        earlier_turned_off: bool,
        entry: &str,
    ) -> Result<bool, Phrase> {
        let stays_on = !earlier_turned_off;
        if stays_on {
            super::written(&entry_path(home, LABEL), entry)?;
        }
        super::removed(&entry_path(home, EARLIER_LABEL))?;
        Ok(stays_on)
    }

    pub(super) fn refreshed(home: &Path, launch: &[String], entry: &str) -> Result<bool, Phrase> {
        let current = entry_path(home, LABEL);
        let kept = match std::fs::read_to_string(&current) {
            Ok(kept) => kept,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(failed_at(current.display(), error)),
        };
        let launches_this_app = kept.contains(&arguments(launch));
        let written_by_another_build = kept != entry;
        let rewritten = launches_this_app && written_by_another_build;
        if rewritten {
            super::written(&current, entry)?;
        }
        Ok(rewritten)
    }
}

#[cfg(target_os = "macos")]
fn entry_path() -> Result<PathBuf, Phrase> {
    Ok(launchd::entry_path(&home()?, launchd::LABEL))
}

#[cfg(target_os = "macos")]
fn launched_as(exe: &Path) -> Vec<String> {
    launchd::launched_as(exe, AT_LOGIN)
}

#[cfg(target_os = "macos")]
fn bundle_identifier() -> Option<String> {
    // SAFETY: reading the main bundle's identifier is valid on any thread.
    let identifier = unsafe { objc2_foundation::NSBundle::mainBundle().bundleIdentifier() };
    identifier.map(|identifier| identifier.to_string())
}

#[cfg(target_os = "macos")]
fn registered_at(entry: &Path) -> Result<bool, Phrase> {
    let written = entry.exists();
    if !written {
        return Ok(false);
    }
    Ok(!turned_off_in_system_settings(launchd::LABEL)?)
}

#[cfg(target_os = "macos")]
fn turned_off_in_system_settings(label: &str) -> Result<bool, Phrase> {
    let printed = launchctl(&["print-disabled", &domain()?])?;
    Ok(launchd::disabled_in(&printed, label))
}

#[cfg(target_os = "macos")]
fn registered_as(at: &Path, launch: &[String], open_at_login: bool) -> Result<(), Phrase> {
    match open_at_login {
        true => {
            written(at, &launchd::entry(launch, bundle_identifier().as_deref()))?;
            enabled()
        }
        false => removed(at),
    }
}

#[cfg(target_os = "macos")]
fn enabled() -> Result<(), Phrase> {
    let service = format!("{}/{}", domain()?, launchd::LABEL);
    launchctl(&["enable", &service]).map(drop)
}

#[cfg(target_os = "macos")]
pub(crate) fn carry_over() {
    let carried = earlier_carried_over().and_then(|()| current_refreshed());
    if let Err(error) = carried {
        let error = error.of(ducktape_host::locale::Tongue::English);
        tracing::warn!(target: "ducktape::app", event = "login_item_not_carried_over", %error, "the earlier release's login item stays as it was");
    }
}

#[cfg(target_os = "macos")]
fn earlier_carried_over() -> Result<(), Phrase> {
    let home = home()?;
    let earlier_written = launchd::entry_path(&home, launchd::EARLIER_LABEL).exists();
    if !earlier_written {
        return Ok(());
    }
    let earlier_turned_off = turned_off_in_system_settings(launchd::EARLIER_LABEL)?;
    let entry = launchd::entry(&launch()?, bundle_identifier().as_deref());
    match launchd::carried_over(&home, earlier_turned_off, &entry)? {
        true => enabled(),
        false => Ok(()),
    }
}

#[cfg(target_os = "macos")]
fn current_refreshed() -> Result<(), Phrase> {
    let launch = launch()?;
    let entry = launchd::entry(&launch, bundle_identifier().as_deref());
    launchd::refreshed(&home()?, &launch, &entry).map(drop)
}

#[cfg(target_os = "macos")]
fn domain() -> Result<String, Phrase> {
    // SAFETY: getuid reads this process's user id and cannot fail
    let user = unsafe { libc::getuid() };
    Ok(format!("gui/{user}"))
}

#[cfg(target_os = "macos")]
fn launchctl(arguments: &[&str]) -> Result<String, Phrase> {
    let output = std::process::Command::new("launchctl")
        .args(arguments)
        .output()
        .map_err(|error| failed_at("launchctl", error))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(failed_at(
            "launchctl",
            String::from_utf8_lossy(&output.stderr).trim(),
        )),
    }
}

#[cfg(not(target_os = "macos"))]
fn entry_path() -> Result<PathBuf, Phrase> {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|config| !config.is_empty());
    let config = match config {
        Some(config) => PathBuf::from(config),
        None => home()?.join(".config"),
    };
    Ok(config
        .join("autostart")
        .join("industries.ducktape.app.desktop"))
}

#[cfg(not(target_os = "macos"))]
fn launched_as(exe: &Path) -> Vec<String> {
    vec![exe.display().to_string(), AT_LOGIN.to_owned()]
}

#[cfg(not(target_os = "macos"))]
fn entry(launch: &[String]) -> String {
    let exec: Vec<String> = launch.iter().map(|word| quoted(word)).collect();
    format!(
        "[Desktop Entry]\nType=Application\nName=Ducktape\nExec={}\n\
         X-GNOME-Autostart-enabled=true\n",
        exec.join(" ")
    )
}

#[cfg(not(target_os = "macos"))]
fn quoted(word: &str) -> String {
    let escaped = word
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$");
    format!("\"{escaped}\"")
}

#[cfg(not(target_os = "macos"))]
fn registered_at(entry: &Path) -> Result<bool, Phrase> {
    let text = match std::fs::read_to_string(entry) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(failed_at(entry.display(), error)),
    };
    Ok(!turned_off_in(&text))
}

#[cfg(not(target_os = "macos"))]
fn turned_off_in(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim();
        let hidden = line == "Hidden=true";
        let disabled = line == "X-GNOME-Autostart-enabled=false";
        hidden | disabled
    })
}

#[cfg(not(target_os = "macos"))]
fn registered_as(at: &Path, launch: &[String], open_at_login: bool) -> Result<(), Phrase> {
    match open_at_login {
        true => written(at, &entry(launch)),
        false => removed(at),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn bundle_identifier_in(plist: &str) -> &str {
        let after_key = plist
            .split("<key>CFBundleIdentifier</key><string>")
            .nth(1)
            .unwrap();
        after_key.split("</string>").next().unwrap()
    }

    fn product_bundle_identifier_in(project: &str) -> &str {
        project
            .lines()
            .find_map(|line| line.trim().strip_prefix("PRODUCT_BUNDLE_IDENTIFIER: "))
            .unwrap()
    }

    const MAC_INFO_PLIST: &str = include_str!("../../packaging/Info.plist");

    #[test]
    fn the_mac_app_is_the_iphone_app_to_apple_so_a_mac_shows_a_mirrored_notice_once() {
        let mac = bundle_identifier_in(MAC_INFO_PLIST);
        let iphone = product_bundle_identifier_in(include_str!("../../phone/ios/project.yml"));
        assert_eq!(mac, iphone);
    }

    #[test]
    fn an_earlier_builds_entry_for_this_app_is_rewritten_and_another_apps_is_left() {
        let launch = launchd::launched_as(
            Path::new("/Applications/Ducktape.app/Contents/MacOS/ducktape-app"),
            AT_LOGIN,
        );
        let entry = launchd::entry(&launch, Some(bundle_identifier_in(MAC_INFO_PLIST)));
        let home = tempfile::tempdir().unwrap();
        let current = launchd::entry_path(home.path(), launchd::LABEL);
        assert!(!launchd::refreshed(home.path(), &launch, &entry).unwrap());
        assert!(!current.exists());
        written(&current, &launchd::entry(&launch, Some("dev.ducktape.app"))).unwrap();
        assert!(launchd::refreshed(home.path(), &launch, &entry).unwrap());
        assert_eq!(std::fs::read_to_string(&current).unwrap(), entry);
        assert!(!launchd::refreshed(home.path(), &launch, &entry).unwrap());
        let elsewhere = launchd::launched_as(
            Path::new("/Users/p/Ducktape.app/Contents/MacOS/ducktape-app"),
            AT_LOGIN,
        );
        let another_apps = launchd::entry(&elsewhere, Some("dev.ducktape.app"));
        written(&current, &another_apps).unwrap();
        assert!(!launchd::refreshed(home.path(), &launch, &entry).unwrap());
        assert_eq!(std::fs::read_to_string(&current).unwrap(), another_apps);
    }

    #[test]
    fn the_launch_agent_names_the_apps_bundle_so_the_os_lists_it_as_the_app() {
        let launch = launchd::launched_as(
            Path::new("/Applications/Ducktape.app/Contents/MacOS/ducktape-app"),
            AT_LOGIN,
        );
        assert_eq!(
            launch,
            [
                "/usr/bin/open",
                "-a",
                "/Applications/Ducktape.app",
                "--args",
                AT_LOGIN
            ]
        );
        let bundled = launchd::entry(&launch, Some("dev.ducktape.app"));
        assert!(bundled.contains(
            "<key>AssociatedBundleIdentifiers</key>\n\t<array>\n\t\t<string>dev.ducktape.app</string>\n\t</array>\n</dict>"
        ));
        assert!(bundled.contains(&format!("<string>{}</string>", launchd::LABEL)));
        assert_ne!(launchd::LABEL, launchd::EARLIER_LABEL);
        let unbundled = launchd::entry(&launch, None);
        assert!(!unbundled.contains("AssociatedBundleIdentifiers"));
    }

    #[test]
    fn an_item_turned_off_in_system_settings_reads_as_off_under_its_own_label() {
        let printed = format!(
            "disabled services = {{\n\t\"{}\" => disabled\n}}\n",
            launchd::LABEL
        );
        assert!(launchd::disabled_in(&printed, launchd::LABEL));
        assert!(!launchd::disabled_in(&printed, launchd::EARLIER_LABEL));
        assert!(!launchd::disabled_in(
            "disabled services = {\n}\n",
            launchd::LABEL
        ));
    }

    #[test]
    fn an_earlier_item_is_carried_over_as_the_person_left_it_and_never_left_behind() {
        let launch = launchd::launched_as(Path::new("/Applications/Ducktape.app"), AT_LOGIN);
        let entry = launchd::entry(&launch, Some("dev.ducktape.app"));
        for earlier_turned_off in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let earlier = launchd::entry_path(home.path(), launchd::EARLIER_LABEL);
            let current = launchd::entry_path(home.path(), launchd::LABEL);
            written(&earlier, "<plist/>").unwrap();
            let stays_on = launchd::carried_over(home.path(), earlier_turned_off, &entry).unwrap();
            assert_eq!(stays_on, !earlier_turned_off);
            assert!(!earlier.exists());
            assert_eq!(current.exists(), !earlier_turned_off);
            if stays_on {
                assert_eq!(std::fs::read_to_string(&current).unwrap(), entry);
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_entry_launches_this_app_at_login_and_is_the_setting_both_ways() {
        let home = tempfile::tempdir().unwrap();
        let entry = home.path().join("item");
        let launch = launched_as(Path::new("/opt/Ducktape/ducktape-app"));
        assert_eq!(launch.last().map(String::as_str), Some(AT_LOGIN));
        written(&entry, &super::entry(&launch)).unwrap();
        assert!(std::fs::read_to_string(&entry).unwrap().contains(AT_LOGIN));
        removed(&entry).unwrap();
        assert!(!entry.exists());
        removed(&entry).unwrap();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn an_entry_hidden_or_switched_off_by_the_desktop_reads_as_off() {
        let launch = launched_as(Path::new("/opt/duck tape/ducktape-app"));
        let entry = super::entry(&launch);
        assert!(entry.contains("Exec=\"/opt/duck tape/ducktape-app\" \"--at-login\""));
        assert!(!turned_off_in(&entry));
        assert!(turned_off_in(&format!("{entry}Hidden=true\n")));
        let switched_off = entry.replace("enabled=true", "enabled=false");
        assert!(turned_off_in(&switched_off));
    }
}
