//! The node this computer runs for a person founding a network here: the latest ducktape release
//! for this platform, fetched from dl.ducktape.industries and checked against the sha256 its
//! release.json publishes, then registered once by its own `ducktape service install`.
use std::path::{Path, PathBuf};

use ducktape_host::contract::{Installed, LocalNode};
use sha2::Digest as _;

const RELEASE: &str = "https://dl.ducktape.industries/ducktape/release.json";
const INSTALLED: i32 = 0;
const NOT_A_VERB_IT_KNOWS: i32 = 2;
const OLDER_THAN_NEEDED: &str = "The ducktape in ~/.local/bin is older than this app needs. Update it (step 1 at ducktape.industries/start), or connect to the node it already runs.";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const PLATFORM: Option<&str> = Some("macos-aarch64");
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PLATFORM: Option<&str> = Some("linux-x86_64");
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const PLATFORM: Option<&str> = Some("linux-aarch64");
#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
const PLATFORM: Option<&str> = None;

/// The release's node, fetched and installed for this platform.
struct Released {
    platform: &'static str,
}

static RELEASED: Option<Released> = match PLATFORM {
    Some(platform) => Some(Released { platform }),
    None => None,
};

pub(crate) fn on_this_computer() -> Option<&'static dyn LocalNode> {
    RELEASED.as_ref().map(|released| released as &dyn LocalNode)
}

impl LocalNode for Released {
    fn fetch(&self) -> rt::Fut<'static, Result<PathBuf, String>> {
        let platform = self.platform;
        Box::pin(async move {
            let path = installed_at()?;
            let installed_before = path.exists();
            if installed_before {
                return Ok(path);
            }
            let client = reqwest::Client::new();
            let release = fetched(&client, RELEASE).await?;
            let (url, sha256) = published(&release, platform)?;
            let binary = fetched(&client, &url).await?;
            let digest = sha2::Sha256::digest(&binary);
            let held: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            let checked = held == sha256;
            if !checked {
                return Err(format!(
                    "{url} has sha256 {held}, not the published {sha256}"
                ));
            }
            let placed = rt::task::blocking(move || placed(&binary, &path)).await;
            placed.map_err(|_| "placing ducktape did not finish".to_owned())?
        })
    }

    fn install(&self, binary: PathBuf) -> rt::Fut<'static, Result<Installed, String>> {
        Box::pin(async move {
            let ran = rt::task::blocking(move || {
                std::process::Command::new(&binary)
                    .args(["service", "install"])
                    .output()
                    .map_err(|error| format!("{}: {error}", binary.display()))
            });
            let output = ran
                .await
                .map_err(|_| "ducktape service install did not finish".to_owned())??;
            let printed = String::from_utf8_lossy(&output.stdout);
            match output.status.code() {
                Some(INSTALLED) => Installed::read(&printed),
                Some(NOT_A_VERB_IT_KNOWS) => Err(OLDER_THAN_NEEDED.to_owned()),
                _ => Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
            }
        })
    }
}

async fn fetched(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let answer = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("{url}: {error}"))?;
    let body = answer
        .bytes()
        .await
        .map_err(|error| format!("{url}: {error}"))?;
    Ok(body.to_vec())
}

fn published(release: &[u8], platform: &str) -> Result<(String, String), String> {
    let release: serde_json::Value =
        serde_json::from_slice(release).map_err(|error| format!("{RELEASE}: {error}"))?;
    let binary = &release["binaries"][platform];
    let url = binary["url"].as_str();
    let sha256 = binary["sha256"].as_str();
    let (Some(url), Some(sha256)) = (url, sha256) else {
        return Err(format!("{RELEASE} publishes no ducktape for {platform}"));
    };
    Ok((url.to_owned(), sha256.to_owned()))
}

fn installed_at() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let home = home.ok_or("ducktape goes under $HOME, which is not set")?;
    Ok(PathBuf::from(home)
        .join(".local")
        .join("bin")
        .join("ducktape"))
}

fn placed(binary: &[u8], path: &Path) -> Result<PathBuf, String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let folder = path.parent().unwrap_or(Path::new("/"));
    let part = path.with_extension("part");
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o755)
                .open(&part)
        })
        .and_then(|mut file| file.write_all(binary))
        .and_then(|()| std::fs::rename(&part, path));
    written.map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_names_each_platforms_binary_and_its_sha256() {
        let release = br#"{"commit": "c", "binaries": {"macos-aarch64": {"url": "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64", "sha256": "ab12", "size": 3}}}"#;
        let named = published(release, "macos-aarch64").unwrap();
        let url = "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64";
        assert_eq!(named, (url.to_owned(), "ab12".to_owned()));
        let missing = published(release, "linux-x86_64").unwrap_err();
        assert!(missing.contains("linux-x86_64"), "{missing}");
    }
}
