//! The ducktape release this build names, on this computer: its node, checked, placed and started
//! apart from the app in a workspace of each network founded here (`nodes/<id>` under the ducktape
//! home, `local` one founded before), watched and stopped; and its `halo`, which `halos` runs.
use std::path::{Path, PathBuf};

use borsh::BorshDeserialize;
use ducktape_host::contract::{Fetched, Kept, LocalNode, NodeEnd, Started};
use sha2::Digest as _;

const STOPPED: &str = "stopped-in-app";
const NODES: &str = "binaries";
const HALOS: &str = "halo";
const LOCAL: &str = "local";
const WORKSPACES: &str = "nodes";
pub(super) const DESCRIPTOR: &str = "network";
const HALO_WORKSPACE: &str = "halo";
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

#[derive(BorshDeserialize)]
struct Descriptor {
    network: String,
    time: u64,
    #[allow(dead_code)]
    block_time_ms: u64,
}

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
    fn workspace(&self) -> rt::Fut<'static, Result<PathBuf, String>> {
        Box::pin(async move {
            let ducktape_home = ducktape_home::root()?;
            rt::task::blocking(move || founding_workspace(&ducktape_home))
                .await
                .map_err(|_| "reading the node workspaces did not finish".to_owned())?
        })
    }

    fn workspaces(&self) -> rt::Fut<'static, Result<Vec<Kept>, String>> {
        Box::pin(async move {
            let ducktape_home = ducktape_home::root()?;
            rt::task::blocking(move || kept_in(&ducktape_home))
                .await
                .map_err(|_| "reading the node workspaces did not finish".to_owned())?
        })
    }

    fn fetch(&self, fetching: Fetched) -> rt::Fut<'static, Result<PathBuf, String>> {
        let (platform, release) = (self.platform, self.release);
        Box::pin(async move {
            let (home, ducktape_home) = (home()?, ducktape_home::root()?);
            retired_halo(&home, &local_workspace(&ducktape_home)).await?;
            current(release, platform, &home, &fetching).await
        })
    }

    fn start(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, String>> {
        Box::pin(async move {
            let home = home()?;
            started(&installed_at(&home), &workspace, &home).await
        })
    }

    fn watch(&self, workspace: PathBuf) -> rt::Fut<'static, Result<NodeEnd, String>> {
        Box::pin(async move {
            let home = home()?;
            let watched = ran_in(&installed_at(&home), &workspace, "watch", &home).await?;
            NodeEnd::read(&String::from_utf8_lossy(&watched.stdout))
        })
    }

    fn stop(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(async move {
            let home = home()?;
            stopped(&installed_at(&home), &workspace, &home).await
        })
    }

    fn keep_stopped(
        &self,
        workspace: PathBuf,
        stopped: bool,
    ) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(async move {
            rt::task::blocking(move || kept_stopped(&workspace, stopped))
                .await
                .map_err(|_| "keeping the node's stop did not finish".to_owned())?
        })
    }
}

async fn current(
    release: &str,
    platform: &str,
    home: &Path,
    fetching: &Fetched,
) -> Result<PathBuf, String> {
    let path = installed_at(home);
    let client = reqwest::Client::new();
    let named = fetched(&client, release).await?;
    let (url, sha256) = published(&named, release, NODES, platform)?;
    placed(&client, (&url, &sha256), &path, fetching).await?;
    Ok(path)
}

pub(crate) fn halo_release() -> Option<(&'static str, &'static str)> {
    RELEASED
        .as_ref()
        .map(|released| (released.release, released.platform))
}

pub(crate) async fn halo_placed(
    release: &str,
    platform: &str,
    path: &Path,
    fetching: &Fetched,
) -> Result<(), String> {
    let client = reqwest::Client::new();
    let named = fetched(&client, release).await?;
    let (url, sha256) = published(&named, release, HALOS, platform)?;
    placed(&client, (&url, &sha256), path, fetching).await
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
    (url, sha256): (&str, &str),
    path: &Path,
    fetching: &Fetched,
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
    let binary = downloaded(client, url, fetching).await?;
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
    let (from, to) = (part, path.to_path_buf());
    rt::task::blocking(move || {
        std::fs::rename(&from, &to).map_err(|error| format!("{}: {error}", to.display()))
    })
    .await
    .map_err(|_| format!("placing {named} did not finish"))??;
    Ok(())
}

async fn started(binary: &Path, workspace: &Path, home: &Path) -> Result<Started, String> {
    let output = ran_in(binary, workspace, "start", home).await?;
    Started::read(&String::from_utf8_lossy(&output.stdout))
}

async fn stopped(binary: &Path, workspace: &Path, home: &Path) -> Result<(), String> {
    ran_in(binary, workspace, "stop", home).await.map(drop)
}

async fn ran_in(
    binary: &Path,
    workspace: &Path,
    verb: &str,
    home: &Path,
) -> Result<std::process::Output, String> {
    let workspace = workspace.display().to_string();
    let output = ran(binary, &["--workspace", workspace.as_str(), verb], home).await?;
    match output.status.success() {
        true => Ok(output),
        false => Err(said(&output)),
    }
}

pub(super) async fn taken_off(workspace: PathBuf) -> Result<(), String> {
    retired_halo(&home()?, &workspace).await?;
    ducktape_host::session::node_removed(workspace).await
}

pub(super) async fn left(workspace: PathBuf) -> Result<(), String> {
    let home = home()?;
    let workspace = workspace.display().to_string();
    let leave = ["--workspace", workspace.as_str(), "leave"];
    let output = ran(&installed_at(&home), &leave, &home).await?;
    match output.status.success() {
        true => Ok(()),
        false => Err(said(&output)),
    }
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

async fn downloaded(
    client: &reqwest::Client,
    url: &str,
    fetching: &Fetched,
) -> Result<Vec<u8>, String> {
    let unread = |error: reqwest::Error| format!("{url}: {error}");
    let mut answer = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(unread)?;
    let length = answer.content_length().filter(|length| *length > 0);
    let mut body = Vec::new();
    let mut told = None;
    while let Some(chunk) = answer.chunk().await.map_err(unread)? {
        body.extend_from_slice(&chunk);
        let Some(length) = length else {
            continue;
        };
        let percent = (body.len() as u64).saturating_mul(100) / length;
        let percent = percent.min(100) as u8;
        if told != Some(percent) {
            told = Some(percent);
            fetching(percent);
        }
    }
    Ok(body)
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

pub(super) fn workspaces() -> Result<Vec<PathBuf>, String> {
    workspaces_in(&ducktape_home::root()?)
}

fn workspaces_in(ducktape_home: &Path) -> Result<Vec<PathBuf>, String> {
    let local = local_workspace(ducktape_home);
    let local_is_there = local.is_dir();
    let made = made_workspaces(ducktape_home)?;
    Ok(local_is_there
        .then_some(local)
        .into_iter()
        .chain(made)
        .collect())
}

fn kept_in(ducktape_home: &Path) -> Result<Vec<Kept>, String> {
    let kept = workspaces_in(ducktape_home)?.into_iter().map(|workspace| {
        let stopped = workspace.join(STOPPED).exists();
        let network = network_in(&workspace).ok().flatten();
        Kept {
            workspace,
            network,
            stopped,
        }
    });
    Ok(kept.collect())
}

pub(super) fn network_in(workspace: &Path) -> Result<Option<(String, u64)>, String> {
    let descriptor = workspace.join(DESCRIPTOR);
    match std::fs::read(&descriptor) {
        Ok(bytes) => {
            let read: Descriptor = abi::decode(&bytes)
                .map_err(|refusal| format!("{}: {}", descriptor.display(), refusal.sentence))?;
            Ok(Some((read.network, read.time)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", descriptor.display())),
    }
}

fn kept_stopped(workspace: &Path, stopped: bool) -> Result<(), String> {
    let mark = workspace.join(STOPPED);
    let kept = match stopped {
        true => std::fs::write(&mark, b""),
        false => match std::fs::remove_file(&mark) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        },
    };
    kept.map_err(|error| format!("{}: {error}", mark.display()))
}

fn founding_workspace(ducktape_home: &Path) -> Result<PathBuf, String> {
    let workspaces = workspaces_in(ducktape_home)?;
    let waiting = workspaces
        .into_iter()
        .find(|workspace| !workspace.join(DESCRIPTOR).exists());
    let fresh = || {
        ducktape_home
            .join(WORKSPACES)
            .join(format!("{:08x}", rand::random::<u32>()))
    };
    Ok(waiting.unwrap_or_else(fresh))
}

fn made_workspaces(ducktape_home: &Path) -> Result<Vec<PathBuf>, String> {
    let folder = ducktape_home.join(WORKSPACES);
    let unread = |error: std::io::Error| format!("{}: {error}", folder.display());
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(unread(error)),
    };
    let mut made = Vec::new();
    for entry in entries {
        let path = entry.map_err(unread)?.path();
        if path.is_dir() {
            made.push(path);
        }
    }
    made.sort();
    Ok(made)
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
    use abi::founding::{Input, InputKind, Reply};
    use commonware_cryptography::{Signer as _, ed25519};
    use ducktape_founding::sign_in::{self, Keyed, Wire};
    use ducktape_founding::{self as founding, Consent, Heard, Next, Said};
    use ducktape_host::backend::{self, founding::Seat};
    use noded_client::wire::Watching;
    use view_wire::methods::ModelTo;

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
        assert_eq!(stamped(&gates, "setup-wire"), Some("stable"));
        let integration = jobs_of(include_str!("../../.forge/workflows/integration.toml"));
        assert_eq!(stamped(&integration, "node"), Some("stable"));
    }

    const OUTPUT: &str = "| tee \"$OUT/";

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
    fn a_founding_installs_where_a_node_holds_no_network_yet_else_in_a_new_workspace_under_nodes() {
        let ducktape_home = tempfile::tempdir().unwrap();
        let root = ducktape_home.path();
        std::fs::create_dir_all(local_workspace(root)).unwrap();
        assert_eq!(founding_workspace(root), Ok(local_workspace(root)));
        std::fs::write(local_workspace(root).join(DESCRIPTOR), b"founded").unwrap();
        let first = founding_workspace(root).unwrap();
        assert_eq!(first.parent(), Some(root.join(WORKSPACES).as_path()));
        assert!(!first.exists());
        std::fs::create_dir_all(&first).unwrap();
        assert_eq!(founding_workspace(root), Ok(first.clone()));
        std::fs::write(first.join(DESCRIPTOR), b"founded").unwrap();
        let second = founding_workspace(root).unwrap();
        assert_ne!(second, first);
        assert_eq!(second.parent(), Some(root.join(WORKSPACES).as_path()));
    }

    #[test]
    fn the_workspaces_are_the_local_one_where_it_is_then_each_folder_under_nodes() {
        let ducktape_home = tempfile::tempdir().unwrap();
        let root = ducktape_home.path();
        assert_eq!(workspaces_in(root), Ok(Vec::new()));
        let made = [
            root.join(WORKSPACES).join("b"),
            root.join(WORKSPACES).join("a"),
        ];
        for workspace in &made {
            std::fs::create_dir_all(workspace).unwrap();
        }
        std::fs::write(root.join(WORKSPACES).join("stray"), b"").unwrap();
        let sorted = vec![made[1].clone(), made[0].clone()];
        assert_eq!(workspaces_in(root), Ok(sorted.clone()));
        std::fs::create_dir_all(local_workspace(root)).unwrap();
        let listed = [vec![local_workspace(root)], sorted].concat();
        assert_eq!(workspaces_in(root), Ok(listed));
    }

    #[test]
    fn a_stop_the_person_made_is_kept_in_its_workspace_until_they_start_it_again() {
        let ducktape_home = tempfile::tempdir().unwrap();
        let root = ducktape_home.path();
        let workspace = root.join(WORKSPACES).join("a");
        std::fs::create_dir_all(&workspace).unwrap();
        let kept = |stopped| {
            Ok(vec![Kept {
                workspace: workspace.clone(),
                network: None,
                stopped,
            }])
        };
        assert_eq!(kept_in(root), kept(false));
        kept_stopped(&workspace, true).unwrap();
        assert_eq!(kept_in(root), kept(true));
        kept_stopped(&workspace, false).unwrap();
        assert_eq!(kept_in(root), kept(false));
        kept_stopped(&workspace, false).unwrap();
    }

    #[test]
    fn a_kept_workspace_names_the_network_its_descriptor_names_and_none_where_none_reads() {
        let ducktape_home = tempfile::tempdir().unwrap();
        let root = ducktape_home.path();
        let (founded, broken) = (
            root.join(WORKSPACES).join("a"),
            root.join(WORKSPACES).join("b"),
        );
        std::fs::create_dir_all(&founded).unwrap();
        std::fs::create_dir_all(&broken).unwrap();
        let descriptor = ("duckpond".to_owned(), 7u64, 500u64);
        std::fs::write(founded.join(DESCRIPTOR), abi::encode(&descriptor)).unwrap();
        std::fs::write(broken.join(DESCRIPTOR), b"x").unwrap();
        let networks: Vec<_> = kept_in(root)
            .unwrap()
            .into_iter()
            .map(|kept| kept.network)
            .collect();
        assert_eq!(networks, vec![Some(("duckpond".to_owned(), 7)), None]);
        assert!(network_in(&broken).is_err());
    }

    #[test]
    #[ignore = "starts the released node under a home of its own, founds a network on it through every founding step and starts a second node beside it, which binds the UDP the pods sandbox refuses: integration.toml runs it on a Mac"]
    fn the_released_node_replaces_another_is_founded_and_a_second_founding_installs_beside_it() {
        let platform = PLATFORM.expect("a platform the release publishes a node for");
        let home = tempfile::tempdir().unwrap();
        let other = installed_at(home.path());
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, b"a node of another release").unwrap();
        let first = founding_workspace(&home.path().join(".ducktape")).unwrap();
        let rehearsal = rehearsed(platform, home.path().to_owned(), first.clone());
        let founded = rt::task::handle().block_on(rehearsal);
        let beside = rt::task::handle().block_on(beside(home.path().to_owned(), first));
        founded.unwrap();
        beside.unwrap();
    }

    const SETTINGS: &str = "node.toml";

    fn served_at(workspace: &Path) -> Result<Option<String>, String> {
        let reading = workspace.join(SETTINGS);
        let named = reading.display().to_string();
        let text = match std::fs::read_to_string(&reading) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{named}: {error}")),
        };
        let settings: toml::Table = text.parse().map_err(|error| format!("{named}: {error}"))?;
        let http = settings.get("http").and_then(toml::Value::as_str);
        Ok(http.map(|http| format!("http://{http}")))
    }

    async fn beside(home: PathBuf, first: PathBuf) -> Result<(), String> {
        let second = founding_workspace(&home.join(".ducktape"))?;
        let installed_beside = started(&installed_at(&home), &second, &home).await;
        let first_address = served_at(&first)?;
        let first_answers = match &first_address {
            Some(address) => answers(address).await,
            None => Err(format!("{} names no http", first.display())),
        };
        let second_cleared = stopped(&installed_at(&home), &second, &home).await;
        let first_cleared = stopped(&installed_at(&home), &first, &home).await;
        if second == first {
            return Err(format!("the second founding chose {}", first.display()));
        }
        let installed_beside = installed_beside?;
        if installed_beside.setup_code.is_none() {
            return Err("the node installed beside the first has a network already".to_owned());
        }
        let same_address = first_address.as_deref() == Some(installed_beside.address.as_str());
        if same_address {
            return Err(format!("both nodes answer at {}", installed_beside.address));
        }
        first_answers?;
        second_cleared?;
        first_cleared
    }

    async fn answers(address: &str) -> Result<(), String> {
        let endpoint = noded_client::endpoint::endpoint_origin(address)
            .ok_or("the node answers at no origin")?;
        let client = backend::rpc_client(&endpoint);
        let answering = client.answering(None).await;
        answering.map(drop).map_err(|error| error.to_string())
    }

    async fn rehearsed(
        platform: &'static str,
        home: PathBuf,
        workspace: PathBuf,
    ) -> Result<(), String> {
        let release = option_env!("DUCKTAPE_NODE_RELEASE")
            .ok_or("integration.toml builds this test with DUCKTAPE_CHANNEL")?;
        let unwatched: Fetched = std::sync::Arc::new(|_| {});
        let binary = current(release, platform, &home, &unwatched).await?;
        let kept = current(release, platform, &home, &unwatched).await?;
        assert_eq!(kept, binary);
        let installed = started(&binary, &workspace, &home).await?;
        let served = served_at(&workspace)?;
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

    fn rehearsed_reply(input: &Input) -> Result<Reply, String> {
        match &input.kind {
            InputKind::Text { .. } if input.title == "Your name" => {
                Ok(Reply::Text("Rehearsal".to_owned()))
            }
            InputKind::Text { .. } => Ok(Reply::Text(NETWORK.to_owned())),
            InputKind::Choose { choices, .. } => {
                let chosen = choices.iter().filter(|choice| choice.chosen);
                let chosen: Vec<String> = chosen.map(|choice| choice.id.clone()).collect();
                let first = choices.iter().take(1).map(|choice| choice.id.clone());
                match chosen.is_empty() {
                    true => Ok(Reply::Chosen(first.collect())),
                    false => Ok(Reply::Chosen(chosen)),
                }
            }
            InputKind::ModelAccount { node } => {
                let keyed = Keyed {
                    wire: Wire::Anthropic,
                    base: "https://api.anthropic.com".to_owned(),
                    key: String::new(),
                };
                let to = ModelTo {
                    provider: "anthropic".to_owned(),
                    name: NETWORK.to_owned(),
                    node: node.clone(),
                };
                let made = sign_in::key(keyed, to).map_err(founding::said)?;
                let account =
                    founding::founding_account("anthropic".to_owned(), NETWORK.to_owned(), made);
                Ok(Reply::ModelAccount(account))
            }
        }
    }

    async fn founded(address: &str, code: &str) -> Result<(), String> {
        let code = founding::code(code)?;
        let endpoint = noded_client::endpoint::endpoint_origin(address)
            .ok_or("the node answers at no origin")?;
        let setup = backend::rpc_client(&endpoint);
        let founder = ed25519::PrivateKey::from_seed(41);
        let key = founder.public_key().as_ref().to_vec();
        let mut consent = None;
        let mut watching = Watching {
            founding: 0,
            seen: 0,
        };
        loop {
            let Heard::State(state) = founding::watch(&setup, &code, watching).await? else {
                return Err("the node ended its founding before it said it was done".to_owned());
            };
            watching = Watching {
                founding: state.founding,
                seen: state.seen,
            };
            let said = match founding::next(&state.waiting, consent.as_ref()) {
                Next::Wait => continue,
                Next::Ask(input) => Said::Reply(rehearsed_reply(input)?),
                Next::Key { network, founded } => {
                    consent = Some(Consent {
                        network: network.to_owned(),
                        founded,
                        key: key.clone(),
                    });
                    Said::Keyed(key.clone())
                }
                Next::Sign(shown) => founding::signed(&founder, shown).await?,
                Next::Refuse(why) => return Err(why),
                Next::Done => break,
                Next::Failed(why) => return Err(why.to_owned()),
            };
            founding::tell(&setup, &code, said).await?;
        }
        backend::seat_key(NETWORK, std::sync::Arc::new(founder)).await;
        let client = backend::rpc_client(&endpoint);
        client
            .answering(None)
            .await
            .map_err(|error| error.to_string())?;
        let seat = Seat::new(client, NETWORK.to_owned())?;
        let (accounts, _) = founding::model_accounts(&seat.node(), None).await?;
        let added = (accounts.iter())
            .any(|account| account.provider == "anthropic" && account.name == NETWORK);
        match added {
            true => Ok(()),
            false => Err("model lists no account the founding added".to_owned()),
        }
    }
}
