//! The node this computer runs for a person founding a network here: the latest ducktape release
//! for this platform, fetched from dl.ducktape.industries and checked against the sha256 its
//! release.json publishes, then registered once by its own `ducktape service install`.
use std::path::{Path, PathBuf};

use ducktape_host::contract::{Installed, LocalNode};
use sha2::Digest as _;

const RELEASE: &str = "https://dl.ducktape.industries/ducktape/release.json";
const INSTALLED: i32 = 0;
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
        Box::pin(async move { current(RELEASE, platform, &home()?).await })
    }

    fn install(&self, binary: PathBuf) -> rt::Fut<'static, Result<Installed, String>> {
        Box::pin(async move { installed(&binary, &home()?).await })
    }
}

async fn current(release: &str, platform: &str, home: &Path) -> Result<PathBuf, String> {
    let path = installed_at(home);
    let client = reqwest::Client::new();
    let release = fetched(&client, release).await?;
    let (url, sha256) = published(&release, platform)?;
    let reading = path.clone();
    let held = rt::task::blocking(move || sha256_of(&reading))
        .await
        .map_err(|_| "reading the installed ducktape did not finish".to_owned())??;
    let held_is_the_release = held.as_deref() == Some(sha256.as_str());
    if held_is_the_release {
        return Ok(path);
    }
    let binary = fetched(&client, &url).await?;
    let fetched_sha256 = hex_of(&sha2::Sha256::digest(&binary));
    let checked = fetched_sha256 == sha256;
    if !checked {
        return Err(format!(
            "{url} has sha256 {fetched_sha256}, not the published {sha256}"
        ));
    }
    let part = path.with_extension("part");
    let writing = part.clone();
    rt::task::blocking(move || written(&binary, &writing))
        .await
        .map_err(|_| "writing ducktape did not finish".to_owned())??;
    let stopped = ran(&part, &["service", "stop"], home).await?;
    if !stopped.status.success() {
        return Err(said(&stopped));
    }
    let (from, to) = (part, path.clone());
    rt::task::blocking(move || {
        std::fs::rename(&from, &to).map_err(|error| format!("{}: {error}", to.display()))
    })
    .await
    .map_err(|_| "placing ducktape did not finish".to_owned())??;
    Ok(path)
}

async fn installed(binary: &Path, home: &Path) -> Result<Installed, String> {
    let output = ran(binary, &["service", "install"], home).await?;
    match output.status.code() {
        Some(INSTALLED) => Installed::read(&String::from_utf8_lossy(&output.stdout)),
        _ => Err(said(&output)),
    }
}

async fn ran(
    binary: &Path,
    verb: &[&'static str],
    home: &Path,
) -> Result<std::process::Output, String> {
    let named = format!("ducktape {}", verb.join(" "));
    let (binary, verb, home) = (binary.to_path_buf(), verb.to_vec(), home.to_path_buf());
    let running = rt::task::blocking(move || {
        std::process::Command::new(&binary)
            .args(&verb)
            .env("HOME", &home)
            .output()
            .map_err(|error| format!("{}: {error}", binary.display()))
    });
    running
        .await
        .map_err(|_| format!("{named} did not finish"))?
}

fn said(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_owned()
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

fn home() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from)
        .ok_or_else(|| "ducktape goes under $HOME, which is not set".to_owned())
}

fn installed_at(home: &Path) -> PathBuf {
    home.join(".local").join("bin").join("ducktape")
}

fn sha256_of(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(hex_of(&sha2::Sha256::digest(&bytes)))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn hex_of(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn written(binary: &[u8], part: &Path) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let folder = part.parent().unwrap_or(Path::new("/"));
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o755)
                .open(part)
        })
        .and_then(|mut file| file.write_all(binary));
    written.map_err(|error| format!("{}: {error}", part.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonware_cryptography::{Signer as _, ed25519};
    use ducktape_host::backend::founding;
    use noded_client::wire::{Found, SetupAnswer, SetupAsk};

    const NIGHTLY: &str = "https://dl.ducktape.industries/ducktape/nightly/release.json";

    #[test]
    fn the_release_names_each_platforms_binary_and_its_sha256() {
        let release = br#"{"commit": "c", "binaries": {"macos-aarch64": {"url": "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64", "sha256": "ab12", "size": 3}}}"#;
        let named = published(release, "macos-aarch64").unwrap();
        let url = "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64";
        assert_eq!(named, (url.to_owned(), "ab12".to_owned()));
        let missing = published(release, "linux-x86_64").unwrap_err();
        assert!(missing.contains("linux-x86_64"), "{missing}");
    }

    #[test]
    fn an_installed_file_reads_as_the_sha256_a_release_publishes_and_none_reads_as_none() {
        let home = tempfile::tempdir().unwrap();
        let path = installed_at(home.path());
        assert_eq!(sha256_of(&path), Ok(None));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_of(&path), Ok(Some(abc.to_owned())));
    }

    #[test]
    #[ignore = "installs the nightly node under a home of its own and founds a network on it, which binds the UDP the pods sandbox refuses: integration.toml runs it on a Mac"]
    fn the_nightly_node_replaces_another_answers_the_apps_setup_and_founds() {
        let elsewhere = std::env::var_os("DUCKTAPE_HOME").is_some();
        assert!(
            !elsewhere,
            "DUCKTAPE_HOME would keep the node's workspace outside this home"
        );
        let platform = PLATFORM.expect("a platform the release publishes a node for");
        let home = tempfile::tempdir().unwrap();
        let other = installed_at(home.path());
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, b"a node of another release").unwrap();
        let rehearsed = rt::task::handle().block_on(rehearsed(platform, home.path().to_owned()));
        let uninstalled = std::process::Command::new(&other)
            .args(["service", "uninstall"])
            .env("HOME", home.path())
            .output()
            .unwrap();
        rehearsed.unwrap();
        assert!(uninstalled.status.success(), "{}", said(&uninstalled));
    }

    async fn rehearsed(platform: &'static str, home: PathBuf) -> Result<(), String> {
        let binary = current(NIGHTLY, platform, &home).await?;
        let kept = current(NIGHTLY, platform, &home).await?;
        assert_eq!(kept, binary);
        let installed = installed(&binary, &home).await?;
        let code = installed
            .setup_code
            .ok_or("the node waits under no setup code")?;
        let code = founding::code(&code)?;
        let endpoint = noded_client::endpoint::endpoint_origin(&installed.address)
            .ok_or("the node answers at no origin")?;
        let halo = match founding::set_up(&endpoint, &code, &SetupAsk::Facts).await? {
            SetupAnswer::Facts { halo, .. } => halo,
            other => return Err(format!("Facts answered {other:?}")),
        };
        let catalog = match founding::set_up(&endpoint, &code, &SetupAsk::Catalog).await? {
            SetupAnswer::Catalog(catalog) => catalog,
            other => return Err(format!("Catalog answered {other:?}")),
        };
        founding::onboarding(&endpoint, &code).await?;
        let founded = catalog.into_iter().filter(|offered| offered.founded);
        let founder = ed25519::PrivateKey::from_seed(41);
        let since_epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?;
        let found = Found {
            network: "rehearsal".to_owned(),
            time: since_epoch.as_millis() as u64,
            founder: founder.public_key().as_ref().to_vec(),
            halo: halo
                .first()
                .cloned()
                .ok_or("the node names no halo address")?,
            picked: founded.map(|offered| offered.id).collect(),
        };
        match founding::set_up(&endpoint, &code, &SetupAsk::Found(found)).await? {
            SetupAnswer::Founded { .. } => Ok(()),
            other => Err(format!("Found answered {other:?}")),
        }
    }
}
