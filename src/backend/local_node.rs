//! The ducktape release this build names, on this computer: its node, checked, placed and started
//! apart from the app in a workspace of each network founded here (`nodes/<id>` under the ducktape
//! home, `local` one founded before), watched and stopped.
use std::path::{Path, PathBuf};

use borsh::BorshDeserialize;
use ducktape_host::contract::{Fetched, Kept, LocalNode, NodeEnd, Release, Started};
use ducktape_host::locale::{Phrase, phrase};
use noded_client::words::{because, failed_at};
use sha2::Digest as _;

use super::no_home;

const STOPPED: &str = "stopped-in-app";
const NODES: &str = "binaries";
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
    fn workspace(&self) -> rt::Fut<'static, Result<PathBuf, Phrase>> {
        Box::pin(async move {
            let ducktape_home = ducktape_home::root().map_err(no_home)?;
            rt::task::blocking(move || founding_workspace(&ducktape_home))
                .await
                .map_err(|_| {
                    phrase(
                        "reading the node workspaces did not finish",
                        "노드 작업 폴더 읽기를 마치지 못했습니다.",
                    )
                })?
        })
    }

    fn workspaces(&self) -> rt::Fut<'static, Result<Vec<Kept>, Phrase>> {
        Box::pin(async move {
            let ducktape_home = ducktape_home::root().map_err(no_home)?;
            rt::task::blocking(move || kept_in(&ducktape_home))
                .await
                .map_err(|_| {
                    phrase(
                        "reading the node workspaces did not finish",
                        "노드 작업 폴더 읽기를 마치지 못했습니다.",
                    )
                })?
        })
    }

    fn fetch(&self, fetching: Fetched) -> rt::Fut<'static, Result<Release, Phrase>> {
        let (platform, release) = (self.platform, self.release);
        Box::pin(async move {
            let (home, ducktape_home) = (home()?, ducktape_home::root().map_err(no_home)?);
            retired_halo(&home, &local_workspace(&ducktape_home)).await?;
            current(release, platform, &home, &fetching).await
        })
    }

    fn place(&self) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move {
            let home = home()?;
            put_in_place(&installed_at(&home)).await
        })
    }

    fn start(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>> {
        Box::pin(async move {
            let home = home()?;
            started(&installed_at(&home), &workspace, &home).await
        })
    }

    fn watch(&self, workspace: PathBuf) -> rt::Fut<'static, Result<NodeEnd, Phrase>> {
        Box::pin(async move {
            let home = home()?;
            let watched = ran_in(&installed_at(&home), &workspace, "watch", &home).await?;
            NodeEnd::read(&String::from_utf8_lossy(&watched.stdout)).map_err(misprinted)
        })
    }

    fn stop(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move {
            let home = home()?;
            stopped(&installed_at(&home), &workspace, &home).await
        })
    }

    fn keep_stopped(
        &self,
        workspace: PathBuf,
        stopped: bool,
    ) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move {
            rt::task::blocking(move || kept_stopped(&workspace, stopped))
                .await
                .map_err(|_| {
                    phrase(
                        "keeping the node's stop did not finish",
                        "노드를 멈춘 상태로 두는 작업을 마치지 못했습니다.",
                    )
                })?
        })
    }
}

async fn current(
    release: &str,
    platform: &str,
    home: &Path,
    fetching: &Fetched,
) -> Result<Release, Phrase> {
    let client = reqwest::Client::new();
    let named = fetched(&client, release).await?;
    let (url, sha256) = published(&named, release, NODES, platform)?;
    fetched_beside(&client, (&url, &sha256), &installed_at(home), fetching).await
}

async fn retired_halo(home: &Path, workspace: &Path) -> Result<(), Phrase> {
    let halo = halo_at(home);
    let halo_placed = halo.exists();
    if !halo_placed {
        return Ok(());
    }
    uninstalled(&halo, &workspace.join(HALO_WORKSPACE), home).await?;
    let named = halo.display().to_string();
    rt::task::blocking(move || {
        std::fs::remove_file(&halo).map_err(|error| failed_at(halo.display(), error))
    })
    .await
    .map_err(|_| {
        phrase(
            format!("removing {named} did not finish"),
            format!("{named} 삭제를 마치지 못했습니다."),
        )
    })??;
    Ok(())
}

async fn fetched_beside(
    client: &reqwest::Client,
    (url, sha256): (&str, &str),
    path: &Path,
    fetching: &Fetched,
) -> Result<Release, Phrase> {
    let named = path.display().to_string();
    let reading = path.to_path_buf();
    let held = rt::task::blocking(move || sha256_of(&reading))
        .await
        .map_err(|_| {
            phrase(
                format!("reading {named} did not finish"),
                format!("{named} 읽기를 마치지 못했습니다."),
            )
        })??;
    let held_is_the_release = held.as_deref() == Some(sha256);
    if held_is_the_release {
        return Ok(Release::Placed);
    }
    let binary = downloaded(client, url, fetching).await?;
    let fetched_sha256 = hex_of(&sha2::Sha256::digest(&binary));
    let checked = fetched_sha256 == sha256;
    if !checked {
        return Err(phrase(
            format!("{url} has sha256 {fetched_sha256}, not the published {sha256}"),
            format!("{url}의 sha256이 {fetched_sha256}로, 발표된 {sha256}와 다릅니다."),
        ));
    }
    let part = part_of(path);
    rt::task::blocking(move || written(&binary, &part))
        .await
        .map_err(|_| {
            phrase(
                format!("writing {named} did not finish"),
                format!("{named} 쓰기를 마치지 못했습니다."),
            )
        })??;
    Ok(Release::Fetched)
}

async fn put_in_place(path: &Path) -> Result<(), Phrase> {
    let named = path.display().to_string();
    let (part, path) = (part_of(path), path.to_path_buf());
    rt::task::blocking(move || renamed_over(&part, &path))
        .await
        .map_err(|_| {
            phrase(
                format!("placing {named} did not finish"),
                format!("{named} 설치를 마치지 못했습니다."),
            )
        })?
}

fn renamed_over(part: &Path, path: &Path) -> Result<(), Phrase> {
    std::fs::rename(part, path).map_err(|error| failed_at(path.display(), error))
}

fn part_of(path: &Path) -> PathBuf {
    path.with_extension("part")
}

fn misprinted(why: Phrase) -> Phrase {
    because(
        "The node's tool did not say what became of the node",
        "노드 도구의 출력에서 노드의 상태를 읽지 못했습니다",
        &why,
    )
}

async fn started(binary: &Path, workspace: &Path, home: &Path) -> Result<Started, Phrase> {
    let output = ran_in(binary, workspace, "start", home).await?;
    Started::read(&String::from_utf8_lossy(&output.stdout)).map_err(misprinted)
}

async fn stopped(binary: &Path, workspace: &Path, home: &Path) -> Result<(), Phrase> {
    let path = workspace.to_path_buf();
    let exists = rt::task::blocking(move || path.try_exists())
        .await
        .map_err(|_| {
            phrase(
                "checking the node workspace did not finish",
                "노드 작업 폴더 확인을 마치지 못했습니다.",
            )
        })?
        .map_err(|error| failed_at(workspace.display(), error))?;
    if !exists {
        return Ok(());
    }
    ran_in(binary, workspace, "stop", home).await.map(drop)
}

async fn ran_in(
    binary: &Path,
    workspace: &Path,
    verb: &str,
    home: &Path,
) -> Result<std::process::Output, Phrase> {
    let workspace = workspace.display().to_string();
    let output = ran(binary, &["--workspace", workspace.as_str(), verb], home).await?;
    match output.status.success() {
        true => Ok(output),
        false => Err(said(&output)),
    }
}

pub(super) async fn taken_off(workspace: PathBuf) -> Result<(), Phrase> {
    let halo = retired_halo(&home()?, &workspace).await;
    let node = ducktape_host::session::node_removed(workspace).await;
    halo.and(node)
}

pub(super) async fn left(workspace: PathBuf) -> Result<(), Phrase> {
    let home = home()?;
    let workspace = workspace.display().to_string();
    let leave = ["--workspace", workspace.as_str(), "leave"];
    let output = ran(&installed_at(&home), &leave, &home).await?;
    match output.status.success() {
        true => Ok(()),
        false => Err(said(&output)),
    }
}

async fn uninstalled(binary: &Path, workspace: &Path, home: &Path) -> Result<(), Phrase> {
    let workspace = workspace.display().to_string();
    let uninstall = ["--workspace", workspace.as_str(), "service", "uninstall"];
    let output = ran(binary, &uninstall, home).await?;
    match output.status.success() {
        true => Ok(()),
        false => Err(said(&output)),
    }
}

async fn ran(binary: &Path, verb: &[&str], home: &Path) -> Result<std::process::Output, Phrase> {
    let named = format!("{} {}", binary.display(), verb.join(" "));
    let verb: Vec<String> = verb.iter().map(|word| (*word).to_owned()).collect();
    let (binary, home) = (binary.to_path_buf(), home.to_path_buf());
    let running = rt::task::blocking(move || {
        std::process::Command::new(&binary)
            .args(&verb)
            .env("HOME", &home)
            .output()
            .map_err(|error| failed_at(binary.display(), error))
    });
    running.await.map_err(|_| {
        phrase(
            format!("{named} did not finish"),
            format!("{named}을(를) 마치지 못했습니다."),
        )
    })?
}

fn said(output: &std::process::Output) -> Phrase {
    let said = String::from_utf8_lossy(&output.stderr);
    let said = said.trim();
    phrase(
        format!("The node's tool refused: {said}"),
        format!("노드 도구가 거절했습니다: {said}"),
    )
}

async fn fetched(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, Phrase> {
    let answer = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| failed_at(url, error))?;
    let body = answer
        .bytes()
        .await
        .map_err(|error| failed_at(url, error))?;
    Ok(body.to_vec())
}

async fn downloaded(
    client: &reqwest::Client,
    url: &str,
    fetching: &Fetched,
) -> Result<Vec<u8>, Phrase> {
    let unread = |error: reqwest::Error| failed_at(url, error);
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
) -> Result<(String, String), Phrase> {
    let release: serde_json::Value =
        serde_json::from_slice(release).map_err(|error| failed_at(at, error))?;
    let binary = &release[kind][platform];
    let url = binary["url"].as_str();
    let sha256 = binary["sha256"].as_str();
    let (Some(url), Some(sha256)) = (url, sha256) else {
        return Err(phrase(
            format!("{at} publishes no {kind} for {platform}"),
            format!("{at}에 {platform}용 {kind}가 없습니다."),
        ));
    };
    Ok((url.to_owned(), sha256.to_owned()))
}

fn home() -> Result<PathBuf, Phrase> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from).ok_or_else(|| {
        phrase(
            "ducktape goes under $HOME, which is not set",
            "Ducktape는 $HOME 아래에 설치하는데, $HOME이 설정되어 있지 않습니다.",
        )
    })
}

pub(super) fn workspaces() -> Result<Vec<PathBuf>, Phrase> {
    workspaces_in(&ducktape_home::root().map_err(no_home)?)
}

pub(super) fn workspaces_in(ducktape_home: &Path) -> Result<Vec<PathBuf>, Phrase> {
    let local = local_workspace(ducktape_home);
    let local_is_there = local.is_dir();
    let made = made_workspaces(ducktape_home)?;
    Ok(local_is_there
        .then_some(local)
        .into_iter()
        .chain(made)
        .collect())
}

fn kept_in(ducktape_home: &Path) -> Result<Vec<Kept>, Phrase> {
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

pub(super) fn network_in(workspace: &Path) -> Result<Option<(String, u64)>, Phrase> {
    let descriptor = workspace.join(DESCRIPTOR);
    match std::fs::read(&descriptor) {
        Ok(bytes) => {
            let read: Descriptor = abi::decode(&bytes)
                .map_err(|refusal| failed_at(descriptor.display(), refusal.sentence))?;
            Ok(Some((read.network, read.time)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed_at(descriptor.display(), error)),
    }
}

fn kept_stopped(workspace: &Path, stopped: bool) -> Result<(), Phrase> {
    let mark = workspace.join(STOPPED);
    let kept = match stopped {
        true => std::fs::write(&mark, b""),
        false => match std::fs::remove_file(&mark) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        },
    };
    kept.map_err(|error| failed_at(mark.display(), error))
}

fn founding_workspace(ducktape_home: &Path) -> Result<PathBuf, Phrase> {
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

fn made_workspaces(ducktape_home: &Path) -> Result<Vec<PathBuf>, Phrase> {
    let folder = ducktape_home.join(WORKSPACES);
    let unread = |error: std::io::Error| failed_at(folder.display(), error);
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

fn sha256_of(path: &Path) -> Result<Option<String>, Phrase> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(hex_of(&sha2::Sha256::digest(&bytes)))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed_at(path.display(), error)),
    }
}

fn hex_of(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn written(binary: &[u8], part: &Path) -> Result<(), Phrase> {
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
    written.map_err(|error| failed_at(part.display(), error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_names_each_platforms_binary_and_its_sha256() {
        let release = br#"{"commit": "c", "binaries": {"macos-aarch64": {"url": "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64", "sha256": "ab12", "size": 3}}}"#;
        let at = "release.json";
        let named = published(release, at, NODES, "macos-aarch64").unwrap();
        let url = "https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64";
        assert_eq!(named, (url.to_owned(), "ab12".to_owned()));
        let missing = published(release, at, NODES, "linux-x86_64").unwrap_err();
        let missing = missing.of(ducktape_host::locale::Tongue::English);
        assert!(missing.contains("linux-x86_64"), "{missing}");
        assert!(missing.contains(at), "{missing}");
    }

    #[test]
    fn each_release_installs_its_own_channels_node() {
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
            for id in ["linux", "macos"] {
                assert_eq!(stamped(&jobs, id), Some(channel), "release-{channel} {id}");
            }
            let publish = job(&jobs, "publish");
            assert_eq!(publish["env"]["CHANNEL"].as_str(), Some(channel));
        }
    }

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
    fn a_fetched_release_is_put_in_place_by_renaming_it_over_the_one_placed() {
        let home = tempfile::tempdir().unwrap();
        let path = installed_at(home.path());
        written(b"old", &path).unwrap();
        written(b"new", &part_of(&path)).unwrap();
        assert_eq!(renamed_over(&part_of(&path), &path), Ok(()));
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(!part_of(&path).exists());
        let unfetched = renamed_over(&part_of(&path), &path).unwrap_err();
        let unfetched = unfetched.of(ducktape_host::locale::Tongue::English);
        assert!(unfetched.contains("ducktape"), "{unfetched}");
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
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
    fn removing_a_proposed_workspace_needs_no_binary_but_a_created_one_must_stop() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let workspace = founding_workspace(root).unwrap();
        let binary = installed_at(root);
        let stop = || rt::task::handle().block_on(stopped(&binary, &workspace, root));
        assert_eq!(stop(), Ok(()));
        assert!(!workspace.exists());
        std::fs::create_dir_all(&workspace).unwrap();
        assert!(stop().is_err());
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
}
