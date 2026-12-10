//! Opening the app at login, as the OS keeps it: a LaunchAgent of the app's own on macOS, an
//! autostart entry elsewhere, each launching it with `--at-login`. The OS's record is the setting.
use std::path::{Path, PathBuf};

use ducktape_host::contract::LoginItem;

use crate::shell::AT_LOGIN;

#[cfg(target_os = "macos")]
const LABEL: &str = "industries.ducktape.app";

pub struct AtLogin;

pub static AT_LOGIN_ITEM: AtLogin = AtLogin;

impl LoginItem for AtLogin {
    fn registered(&self) -> rt::Fut<'static, Result<bool, String>> {
        Box::pin(async move {
            let entry = entry_path()?;
            rt::task::blocking(move || registered_at(&entry))
                .await
                .map_err(|_| "reading the login item did not finish".to_owned())?
        })
    }

    fn register(&self, open_at_login: bool) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(async move {
            let entry = entry_path()?;
            let launch = launch()?;
            rt::task::blocking(move || registered_as(&entry, &launch, open_at_login))
                .await
                .map_err(|_| "writing the login item did not finish".to_owned())?
        })
    }
}

fn home() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from)
        .ok_or_else(|| "the login item goes under $HOME, which is not set".to_owned())
}

fn launch() -> Result<Vec<String>, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(launched_as(&exe))
}

fn written(path: &Path, text: &str) -> Result<(), String> {
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    made.and_then(|()| std::fs::write(path, text))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn removed(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

#[cfg(target_os = "macos")]
fn entry_path() -> Result<PathBuf, String> {
    let agents = home()?.join("Library").join("LaunchAgents");
    Ok(agents.join(format!("{LABEL}.plist")))
}

#[cfg(target_os = "macos")]
fn launched_as(exe: &Path) -> Vec<String> {
    let bundle = exe
        .ancestors()
        .find(|it| it.extension() == Some("app".as_ref()));
    match bundle {
        Some(bundle) => vec![
            "/usr/bin/open".to_owned(),
            "-a".to_owned(),
            bundle.display().to_string(),
            "--args".to_owned(),
            AT_LOGIN.to_owned(),
        ],
        None => vec![exe.display().to_string(), AT_LOGIN.to_owned()],
    }
}

#[cfg(target_os = "macos")]
fn entry(launch: &[String]) -> String {
    let arguments: String = launch
        .iter()
        .map(|argument| format!("\t\t<string>{}</string>\n", escaped(argument)))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>Label</key>\n\t<string>{LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\t<array>\n{arguments}\t</array>\n\
         \t<key>RunAtLoad</key>\n\t<true/>\n\
         \t<key>ProcessType</key>\n\t<string>Interactive</string>\n\
         </dict>\n</plist>\n"
    )
}

#[cfg(target_os = "macos")]
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(target_os = "macos")]
fn registered_at(entry: &Path) -> Result<bool, String> {
    let written = entry.exists();
    if !written {
        return Ok(false);
    }
    Ok(!turned_off_in_system_settings()?)
}

#[cfg(target_os = "macos")]
fn turned_off_in_system_settings() -> Result<bool, String> {
    let printed = launchctl(&["print-disabled", &domain()?])?;
    Ok(disabled_in(&printed))
}

#[cfg(target_os = "macos")]
fn disabled_in(printed: &str) -> bool {
    let named = format!("\"{LABEL}\"");
    printed
        .lines()
        .filter(|line| line.contains(&named))
        .any(|line| line.contains("disabled") | line.contains("=> true"))
}

#[cfg(target_os = "macos")]
fn registered_as(at: &Path, launch: &[String], open_at_login: bool) -> Result<(), String> {
    match open_at_login {
        true => {
            written(at, &entry(launch))?;
            launchctl(&["enable", &format!("{}/{LABEL}", domain()?)]).map(drop)
        }
        false => removed(at),
    }
}

#[cfg(target_os = "macos")]
fn domain() -> Result<String, String> {
    // SAFETY: getuid reads this process's user id and cannot fail
    let user = unsafe { libc::getuid() };
    Ok(format!("gui/{user}"))
}

#[cfg(target_os = "macos")]
fn launchctl(arguments: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("launchctl")
        .args(arguments)
        .output()
        .map_err(|error| format!("launchctl: {error}"))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
    }
}

#[cfg(not(target_os = "macos"))]
fn entry_path() -> Result<PathBuf, String> {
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
fn registered_at(entry: &Path) -> Result<bool, String> {
    let text = match std::fs::read_to_string(entry) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("{}: {error}", entry.display())),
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
fn registered_as(at: &Path, launch: &[String], open_at_login: bool) -> Result<(), String> {
    match open_at_login {
        true => written(at, &entry(launch)),
        false => removed(at),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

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

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_in_a_bundle_opens_as_the_bundle_and_a_turned_off_item_reads_as_off() {
        let launch = launched_as(Path::new(
            "/Applications/Ducktape.app/Contents/MacOS/ducktape-app",
        ));
        assert_eq!(
            launch[..3],
            ["/usr/bin/open", "-a", "/Applications/Ducktape.app"]
        );
        let printed = "disabled services = {\n\t\"industries.ducktape.app\" => disabled\n}\n";
        assert!(disabled_in(printed));
        assert!(!disabled_in("disabled services = {\n}\n"));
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
