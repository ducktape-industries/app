//! The node this computer runs for a person founding a network here: the ducktape release this build names,
//! checked against release.json's sha256 and installed as a service in the app's own workspace,
//! `local` under the ducktape home, where the node runs the founder's halo; set aside whole to start over.
use std::path::{Path, PathBuf};

use ducktape_host::contract::{Installed, LocalNode};
use sha2::Digest as _;

const INSTALLED: i32 = 0;
const NODES: &str = "binaries";
const SETTINGS: &str = "node.toml";
const LOCAL: &str = "local";
const HALO_WORKSPACE: &str = "halo";
const SET_ASIDE: &str = "local-set-aside-";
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
    release: &'static str,
}

static RELEASED: Option<Released> = match (PLATFORM, option_env!("DUCKTAPE_NODE_RELEASE")) {
    (Some(platform), Some(release)) => Some(Released { platform, release }),
    _ => None,
};

pub(crate) fn on_this_computer() -> Option<&'static dyn LocalNode> {
    RELEASED.as_ref().map(|released| released as &dyn LocalNode)
}

impl LocalNode for Released {
    fn fetch(&self) -> rt::Fut<'static, Result<PathBuf, String>> {
        let (platform, release) = (self.platform, self.release);
        Box::pin(async move { current(release, platform, &home()?, &workspace()?).await })
    }

    fn install(&self, binary: PathBuf) -> rt::Fut<'static, Result<Installed, String>> {
        Box::pin(async move { installed(&binary, &workspace()?, &home()?).await })
    }

    fn set_aside(&self) -> rt::Fut<'static, Result<PathBuf, String>> {
        Box::pin(async move { set_aside(&home()?, &workspace()?).await })
    }

    fn address(&self) -> rt::Fut<'static, Result<Option<String>, String>> {
        Box::pin(async move { served_at(&workspace()?).await })
    }
}

async fn served_at(workspace: &Path) -> Result<Option<String>, String> {
    let reading = workspace.join(SETTINGS);
    let named = reading.display().to_string();
    let text = rt::task::blocking(move || match std::fs::read_to_string(&reading) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", reading.display())),
    })
    .await
    .map_err(|_| format!("reading {named} did not finish"))??;
    let Some(text) = text else {
        return Ok(None);
    };
    let settings: toml::Table = text.parse().map_err(|error| format!("{named}: {error}"))?;
    let http = settings.get("http").and_then(toml::Value::as_str);
    Ok(http.map(|http| format!("http://{http}")))
}

async fn current(
    release: &str,
    platform: &str,
    home: &Path,
    workspace: &Path,
) -> Result<PathBuf, String> {
    retired_halo(home, workspace).await?;
    let path = installed_at(home);
    let client = reqwest::Client::new();
    let named = fetched(&client, release).await?;
    let (url, sha256) = published(&named, release, NODES, platform)?;
    let workspace = workspace.display().to_string();
    let stop = ["--workspace", workspace.as_str(), "service", "stop"];
    placed(&client, &url, &sha256, &path, &stop, home).await?;
    Ok(path)
}

async fn retired_halo(home: &Path, workspace: &Path) -> Result<(), String> {
    let halo = halo_at(home);
    let halo_placed = halo.exists();
    if !halo_placed {
        return Ok(());
    }
    uninstalled(&halo, &workspace.join(HALO_WORKSPACE), home).await?;
    let named = halo.display().to_string();
    rt::task::blocking(move || {
        std::fs::remove_file(&halo).map_err(|error| format!("{}: {error}", halo.display()))
    })
    .await
    .map_err(|_| format!("removing {named} did not finish"))??;
    Ok(())
}

async fn placed(
    client: &reqwest::Client,
    url: &str,
    sha256: &str,
    path: &Path,
    stop: &[&str],
    home: &Path,
) -> Result<(), String> {
    let named = path.display().to_string();
    let reading = path.to_path_buf();
    let held = rt::task::blocking(move || sha256_of(&reading))
        .await
        .map_err(|_| format!("reading {named} did not finish"))??;
    let held_is_the_release = held.as_deref() == Some(sha256);
    if held_is_the_release {
        return Ok(());
    }
    let binary = fetched(client, url).await?;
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
        .map_err(|_| format!("writing {named} did not finish"))??;
    let stopped = ran(&part, stop, home).await?;
    if !stopped.status.success() {
        return Err(said(&stopped));
    }
    let (from, to) = (part, path.to_path_buf());
    rt::task::blocking(move || {
        std::fs::rename(&from, &to).map_err(|error| format!("{}: {error}", to.display()))
    })
    .await
    .map_err(|_| format!("placing {named} did not finish"))??;
    Ok(())
}

async fn installed(binary: &Path, workspace: &Path, home: &Path) -> Result<Installed, String> {
    let workspace = workspace.display().to_string();
    let install = ["--workspace", workspace.as_str(), "service", "install"];
    let output = ran(binary, &install, home).await?;
    match output.status.code() {
        Some(INSTALLED) => Installed::read(&String::from_utf8_lossy(&output.stdout)),
        _ => Err(said(&output)),
    }
}

async fn set_aside(home: &Path, workspace: &Path) -> Result<PathBuf, String> {
    retired_halo(home, workspace).await?;
    uninstalled(&installed_at(home), workspace, home).await?;
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    let aside = workspace.with_file_name(format!("{SET_ASIDE}{}", since_epoch.as_millis()));
    let (from, to) = (workspace.to_path_buf(), aside.clone());
    rt::task::blocking(move || {
        std::fs::rename(&from, &to).map_err(|error| format!("{}: {error}", to.display()))
    })
    .await
    .map_err(|_| format!("setting {} aside did not finish", workspace.display()))??;
    Ok(aside)
}

async fn uninstalled(binary: &Path, workspace: &Path, home: &Path) -> Result<(), String> {
    let workspace = workspace.display().to_string();
    let uninstall = ["--workspace", workspace.as_str(), "service", "uninstall"];
    let output = ran(binary, &uninstall, home).await?;
    match output.status.success() {
        true => Ok(()),
        false => Err(said(&output)),
    }
}

async fn ran(binary: &Path, verb: &[&str], home: &Path) -> Result<std::process::Output, String> {
    let named = format!("{} {}", binary.display(), verb.join(" "));
    let verb: Vec<String> = verb.iter().map(|word| (*word).to_owned()).collect();
    let (binary, home) = (binary.to_path_buf(), home.to_path_buf());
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

fn published(
    release: &[u8],
    at: &str,
    kind: &str,
    platform: &str,
) -> Result<(String, String), String> {
    let release: serde_json::Value =
        serde_json::from_slice(release).map_err(|error| format!("{at}: {error}"))?;
    let binary = &release[kind][platform];
    let url = binary["url"].as_str();
    let sha256 = binary["sha256"].as_str();
    let (Some(url), Some(sha256)) = (url, sha256) else {
        return Err(format!("{at} publishes no {kind} for {platform}"));
    };
    Ok((url.to_owned(), sha256.to_owned()))
}

fn home() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from)
        .ok_or_else(|| "ducktape goes under $HOME, which is not set".to_owned())
}

fn workspace() -> Result<PathBuf, String> {
    Ok(local_workspace(&ducktape_home::root()?))
}

fn local_workspace(ducktape_home: &Path) -> PathBuf {
    ducktape_home.join(LOCAL)
}

fn installed_at(home: &Path) -> PathBuf {
    home.join(".local").join("bin").join("ducktape")
}

fn halo_at(home: &Path) -> PathBuf {
    home.join(".local").join("bin").join("halo")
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
    use ducktape_founding as founding;
    use ducktape_founding::sign_in::{Keyed, Wire};
    use ducktape_host::backend::{self, founding::Seat};
    use noded_client::wire::Found;

    const NETWORK: &str = "rehearsal";

    #[test]
    fn the_release_names_each_platforms_binary_and_its_sha256() {
        let release = br#"{"commit": "c", "binaries": {"macos-aarch64": {"url": "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64", "sha256": "ab12", "size": 3}}}"#;
        let at = "release.json";
        let named = published(release, at, NODES, "macos-aarch64").unwrap();
        let url = "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64";
        assert_eq!(named, (url.to_owned(), "ab12".to_owned()));
        let missing = published(release, at, NODES, "linux-x86_64").unwrap_err();
        assert!(missing.contains("linux-x86_64"), "{missing}");
        assert!(missing.contains(at), "{missing}");
    }

    #[test]
    fn each_release_builds_installs_and_checks_its_own_channels_node() {
        let releases = [
            (
                "stable",
                include_str!("../../.forge/workflows/release-stable.toml"),
            ),
            (
                "nightly",
                include_str!("../../.forge/workflows/release-nightly.toml"),
            ),
            (
                "development",
                include_str!("../../.forge/workflows/release-development.toml"),
            ),
        ];
        for (channel, workflow) in releases {
            let jobs = jobs_of(workflow);
            for id in ["linux", "macos", "setup-wire"] {
                assert_eq!(stamped(&jobs, id), Some(channel), "release-{channel} {id}");
            }
            let publish = job(&jobs, "publish");
            assert_eq!(publish["env"]["CHANNEL"].as_str(), Some(channel));
            let needs = publish["needs"].as_array().unwrap();
            assert!(needs.iter().any(|need| need.as_str() == Some("setup-wire")));
        }
        for (channel, workflow) in releases {
            let jobs = jobs_of(workflow);
            let steps = job(&jobs, "setup-wire")["steps"].as_array().unwrap();
            let kept = |step: &toml::Value| step.as_str().is_some_and(|step| step.contains(OUTPUT));
            assert!(
                steps.iter().any(kept),
                "release-{channel} setup-wire keeps an output"
            );
        }
        let gates = jobs_of(include_str!("../../.forge/workflows/gates.toml"));
        assert_eq!(stamped(&gates, "setup-wire"), Some("nightly"));
        let integration = jobs_of(include_str!("../../.forge/workflows/integration.toml"));
        assert_eq!(stamped(&integration, "node"), Some("nightly"));
    }

    const OUTPUT: &str = "> \"$OUT/";

    fn jobs_of(workflow: &str) -> Vec<toml::Value> {
        let workflow: toml::Table = workflow.parse().unwrap();
        workflow["jobs"].as_array().unwrap().clone()
    }

    fn job<'a>(jobs: &'a [toml::Value], id: &str) -> &'a toml::Value {
        let found = jobs.iter().find(|job| job["id"].as_str() == Some(id));
        found.unwrap_or_else(|| panic!("no {id} job"))
    }

    fn stamped<'a>(jobs: &'a [toml::Value], id: &str) -> Option<&'a str> {
        job(jobs, id).get("env")?.get("DUCKTAPE_CHANNEL")?.as_str()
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
    fn the_local_node_answers_at_the_http_its_node_toml_names_and_none_without_one() {
        let workspace = tempfile::tempdir().unwrap();
        let read = |dir: &Path| rt::task::handle().block_on(served_at(dir));
        assert_eq!(read(workspace.path()), Ok(None));
        let settings =
            "listen = \"127.0.0.1:4100\"\nhttp = \"127.0.0.1:8545\"\nhalo = \"0.0.0.0:4101\"\n";
        std::fs::write(workspace.path().join(SETTINGS), settings).unwrap();
        let served = Some("http://127.0.0.1:8545".to_owned());
        assert_eq!(read(workspace.path()), Ok(served));
    }

    #[test]
    #[ignore = "installs the released node under a home of its own and founds a network on it through every founding step, which binds the UDP the pods sandbox refuses: integration.toml runs it on a Mac"]
    fn the_released_node_replaces_another_is_founded_through_every_step_and_starts_over() {
        let platform = PLATFORM.expect("a platform the release publishes a node for");
        let home = tempfile::tempdir().unwrap();
        let other = installed_at(home.path());
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, b"a node of another release").unwrap();
        let founded = rt::task::handle().block_on(rehearsed(platform, home.path().to_owned()));
        let started_over = rt::task::handle().block_on(started_over(home.path().to_owned()));
        founded.unwrap();
        started_over.unwrap();
    }

    async fn started_over(home: PathBuf) -> Result<(), String> {
        let workspace = local_workspace(&home.join(".ducktape"));
        let aside = set_aside(&home, &workspace).await?;
        let founded_network_moved = aside.join("network").exists();
        let installed_again = installed(&installed_at(&home), &workspace, &home).await;
        let cleared = set_aside(&home, &workspace).await;
        if !founded_network_moved {
            return Err(format!("{} holds no founded network", aside.display()));
        }
        let waits_to_be_set_up = installed_again?.setup_code.is_some();
        if !waits_to_be_set_up {
            return Err("the node installed after setting aside has a network already".to_owned());
        }
        cleared.map(drop)
    }

    async fn rehearsed(platform: &'static str, home: PathBuf) -> Result<(), String> {
        let workspace = local_workspace(&home.join(".ducktape"));
        let release = option_env!("DUCKTAPE_NODE_RELEASE")
            .ok_or("integration.toml builds this test with DUCKTAPE_CHANNEL")?;
        let binary = current(release, platform, &home, &workspace).await?;
        let kept = current(release, platform, &home, &workspace).await?;
        assert_eq!(kept, binary);
        let installed = installed(&binary, &workspace, &home).await?;
        let served = served_at(&workspace).await?;
        if served.as_deref() != Some(installed.address.as_str()) {
            return Err(format!(
                "node.toml names {served:?}, the install printed {}",
                installed.address
            ));
        }
        let code = installed
            .setup_code
            .ok_or("the node waits under no setup code")?;
        founded(&installed.address, &code).await
    }

    async fn founded(address: &str, code: &str) -> Result<(), String> {
        let code = founding::code(code)?;
        let endpoint = noded_client::endpoint::endpoint_origin(address)
            .ok_or("the node answers at no origin")?;
        let setup = backend::rpc_client(&endpoint);
        let facts = founding::facts(&setup, &code).await?;
        let catalog = founding::catalog(&setup, &code).await?;
        let onboarding = founding::onboarding(&setup, &code).await?;
        let picked = catalog
            .into_iter()
            .filter(|offered| offered.founded || offered.id == "compute")
            .map(|offered| offered.id)
            .collect();
        let founder = ed25519::PrivateKey::from_seed(41);
        let since_epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?;
        let found = Found {
            network: NETWORK.to_owned(),
            time: since_epoch.as_millis() as u64,
            founder: founder.public_key().as_ref().to_vec(),
            halo: facts
                .halo
                .first()
                .cloned()
                .ok_or("the node names no halo address")?,
            picked,
        };
        let founded = founding::found(&setup, &code, found).await?;
        backend::seat_key(NETWORK, std::sync::Arc::new(founder)).await;
        let client = backend::rpc_client(&endpoint);
        client
            .answering(None)
            .await
            .map_err(|error| error.to_string())?;
        let seat = Seat::new(client, NETWORK.to_owned())?;
        let node = seat.node();
        let (account, named) = founding::account(&node, "Rehearsal").await?;
        if named != "Rehearsal" {
            return Err(format!("the founder's account is named {named}"));
        }
        founding::vote(&node, account, &founded.node).await?;
        founding::hold_codes(&node).await?;
        founding::place(&node, &founded.halo, "model", None).await?;
        let keyed = Keyed {
            wire: Wire::Anthropic,
            base: "https://api.anthropic.com".to_owned(),
            key: String::new(),
        };
        let to = ("anthropic".to_owned(), NETWORK.to_owned());
        founding::keyed(&node, account, keyed, to).await?;
        let (accounts, _) = founding::model_accounts(&node, None).await?;
        let added = (accounts.iter())
            .any(|account| account.provider == "anthropic" && account.name == NETWORK);
        if !added {
            return Err("model lists no account the founder added".to_owned());
        }
        let at = founding::Where {
            network: NETWORK,
            node: &founded.halo,
            reached: "",
            read: &founded.read,
        };
        let team = founding::team_accounts(&node, account, &onboarding).await?;
        let wanted = founding::team_files(&onboarding, &team, ("anthropic", NETWORK), &at);
        founding::configure_team(&node, account, &team, &wanted).await?;
        founding::open_rooms(&node, &onboarding.rooms).await?;
        let greeter = team.first().ok_or("the team has no members")?;
        founding::greet(&node, account, greeter, &onboarding.room)
            .await
            .map(drop)
    }
}
