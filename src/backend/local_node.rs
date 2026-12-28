//! The ducktape nodes the app runs on this computer, each in a workspace (`nodes/<id>` under the ducktape home, `local`
//! founded before, or a link there to a folder its person started a node in and had the app take over) and by that
//! workspace's own `bin/ducktape`, a signed release exchanged here only as its person asks; and the nodes it does not run.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use ducktape_host::contract::{
    Apart, Door, Fetched, Founded, Kept, LocalNode, NodeEnd, Release, Stands, Started,
};
use ducktape_host::locale::{Both, Phrase, Words, phrase};
use ducktape_teardown::Found;
use ducktape_updater::node::{NodeBinary, node_binary};
use ducktape_updater::{Refusal, Sha, TrustedKeys};
use node_home::{End, Keeping, Phase, Place};
use noded_client::hex::hex_decode;
use noded_client::words::{because, failed_at, own};

use super::no_home;

const STOPPED: &str = "stopped-in-app";
const KEY_UNTOLD: &str = "key-untold";
const SIGNED_RELEASE: &str = "release.signed.json";
const ON_THE_SHARED_ONE: Both<&str> = Both::new(
    "its node still runs on the ducktape every network here shared, which cannot say",
    "그 노드는 아직 이 컴퓨터의 네트워크들이 함께 쓰던 ducktape로 돌고 있어 답할 수 없습니다",
);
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

enum Verb {
    Founded,
    Identity,
    Invite { hours: u64 },
    Leave,
    Start,
    Stop,
    Watch,
}

impl Verb {
    fn line(&self) -> String {
        match self {
            Verb::Founded => "founded".to_owned(),
            Verb::Identity => "identity".to_owned(),
            Verb::Invite { hours } => format!("invite --hours {hours}"),
            Verb::Leave => "leave".to_owned(),
            Verb::Start => "start".to_owned(),
            Verb::Stop => "stop".to_owned(),
            Verb::Watch => "watch".to_owned(),
        }
    }
}

/// The node release as an app that was itself released takes it, for this computer's platform.
struct Released {
    platform: &'static str,
}

/// A node release: the signed file it is published as, and the `ducktape` that file names for this computer.
struct Published {
    file: Vec<u8>,
    binary: NodeBinary,
}

static RELEASED: Option<Released> = match PLATFORM {
    Some(platform) if crate::update::PUBLISHED => Some(Released { platform }),
    _ => None,
};

pub(crate) fn on_this_computer() -> Option<&'static dyn LocalNode> {
    RELEASED.as_ref().map(|released| released as &dyn LocalNode)
}

impl LocalNode for Released {
    fn workspace(&self) -> rt::Fut<'static, Result<PathBuf, Phrase>> {
        Box::pin(async move {
            let ducktape_home = ducktape_home::root().map_err(no_home)?;
            let mut held = held().await?;
            held.retain(|held| is_made_in(&ducktape_home, &held.workspace));
            let waiting = held.into_iter().find(|held| held.network == Ok(None));
            Ok(waiting.map_or_else(|| fresh_in(&ducktape_home), |held| held.workspace))
        })
    }

    fn workspaces(&self) -> rt::Fut<'static, Result<Vec<Kept>, Phrase>> {
        Box::pin(async move { Ok(held().await?.into_iter().map(kept).collect()) })
    }

    fn apart(&self) -> rt::Fut<'static, Vec<Result<Apart, Phrase>>> {
        Box::pin(async move {
            let reading = rt::task::blocking(|| match ducktape_home::root() {
                Ok(home) => apart_in(&home, run_by_their_folder()),
                Err(why) => vec![Err(no_home(why))],
            });
            let unread = phrase(
                "reading this computer's nodes did not finish",
                "이 컴퓨터의 노드 읽기를 마치지 못했습니다.",
            );
            reading.await.unwrap_or_else(|_| vec![Err(unread)])
        })
    }

    fn take_over(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        let renewing = self.renew(workspace.clone(), fetching);
        Box::pin(async move {
            let release = renewing.await?;
            let ducktape_home = ducktape_home::root().map_err(no_home)?;
            let taken = workspace.clone();
            in_the_workspace(&workspace, move || {
                keep_its_address(&taken)?;
                link(&ducktape_home, &taken)
            })
            .await?;
            Ok(release)
        })
    }

    fn fetch(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        let platform = self.platform;
        Box::pin(async move {
            let client = reqwest::Client::new();
            let published = published(&client, platform).await?;
            let held = own_sha256(&workspace).await?;
            let is_the_release = held == Some(published.binary.sha256);
            if is_the_release {
                return Ok(Release::Held);
            }
            let binary = checked(&client, &published.binary, &fetching).await?;
            made(&workspace).await?;
            put(&binary, &published.file, &workspace).await?;
            Ok(Release::Placed)
        })
    }

    fn give_each_its_own(&self) -> rt::Fut<'static, Result<Vec<PathBuf>, Phrase>> {
        let platform = self.platform;
        Box::pin(async move {
            let without: Vec<PathBuf> = workspaces()?
                .into_iter()
                .filter(|workspace| !own_binary(workspace).exists())
                .collect();
            if without.is_empty() {
                return Ok(without);
            }
            let client = reqwest::Client::new();
            let published = published(&client, platform).await?;
            let unheard: Fetched = std::sync::Arc::new(|_| {});
            let binary = checked(&client, &published.binary, &unheard).await?;
            for workspace in &without {
                put(&binary, &published.file, workspace).await?;
            }
            Ok(without)
        })
    }

    fn renew(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        let platform = self.platform;
        Box::pin(async move {
            let client = reqwest::Client::new();
            let published = published(&client, platform).await?;
            let held = own_sha256(&workspace).await?;
            let kept = kept_release(&workspace, platform).await?;
            match newer(held, kept.as_ref(), &published.binary) {
                false => Ok(Release::Held),
                true => {
                    let binary = checked(&client, &published.binary, &fetching).await?;
                    put(&binary, &published.file, &workspace).await?;
                    Ok(Release::Placed)
                }
            }
        })
    }

    fn start(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>> {
        Box::pin(async move {
            Started::read(&answered(&workspace, Verb::Start).await?).map_err(misprinted)
        })
    }

    fn watch(&self, workspace: PathBuf) -> rt::Fut<'static, Result<NodeEnd, Phrase>> {
        Box::pin(async move {
            NodeEnd::read(&answered(&workspace, Verb::Watch).await?).map_err(misprinted)
        })
    }

    fn stop(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move { stopped(&workspace).await })
    }

    fn keep_stopped(
        &self,
        workspace: PathBuf,
        stopped: bool,
    ) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move {
            rt::task::blocking(move || marked(&workspace, STOPPED, stopped))
                .await
                .map_err(|_| {
                    phrase(
                        "keeping the node's stop did not finish",
                        "노드를 멈춘 상태로 두는 작업을 마치지 못했습니다.",
                    )
                })?
        })
    }

    fn keep_key_untold(
        &self,
        workspace: PathBuf,
        untold: bool,
    ) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move {
            rt::task::blocking(move || marked(&workspace, KEY_UNTOLD, untold))
                .await
                .map_err(|_| {
                    phrase(
                        "keeping what the node's key is owed did not finish",
                        "노드 키의 사본을 권할지 남기는 작업을 마치지 못했습니다.",
                    )
                })?
        })
    }

    fn node_key(&self, workspace: &Path) -> PathBuf {
        node_home::Workspace::at(workspace).identity_path()
    }

    fn door(&self, address: String, settled: bool) -> rt::Fut<'static, Option<Door>> {
        Box::pin(async move {
            let node = ducktape_host::backend::address_client(address);
            Door::said(node.halo_door(settled).await.ok()??)
        })
    }
}

/// Each node in `registered`, the folders the service manager keeps one in, or in the ducktape home itself that the app
/// does not run, by the spelling its service entry goes by.
fn apart_in(
    ducktape_home: &Path,
    registered: Result<Vec<PathBuf>, String>,
) -> Vec<Result<Apart, Phrase>> {
    let made = match workspaces_in(ducktape_home) {
        Ok(made) => made,
        Err(why) => return vec![Err(why)],
    };
    let (registered, unread) = match registered {
        Ok(registered) => (registered, None),
        Err(why) => (Vec::new(), Some(Err(own(why)))),
    };
    let mut seen: BTreeSet<PathBuf> = made.iter().map(|made| real(made)).collect();
    let candidates = registered.into_iter().chain([ducktape_home.to_path_buf()]);
    let candidates = candidates.filter(|workspace| seen.insert(real(workspace)));
    let apart = candidates.filter_map(|workspace| apart(workspace).transpose());
    apart.chain(unread).collect()
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The workspaces of the nodes the service manager keeps, but for one whose key is kept elsewhere: its folder alone
/// does not run it.
fn run_by_their_folder() -> Result<Vec<PathBuf>, String> {
    let registered = node_home::service::registered()?.into_iter();
    let whole = registered.filter(|kept| kept.keys.is_none());
    Ok(whole.map(|kept| kept.workspace).collect())
}

/// The node in `workspace`, where it holds a network, its own key and an address: the one it last answered at, which a
/// flag may have named over its settings, else the one its settings name.
fn apart(workspace: PathBuf) -> Result<Option<Apart>, Phrase> {
    let node = node_home::Workspace::at(&workspace);
    let is_a_node = node.joined() & node.identity_path().exists();
    if !is_a_node {
        return Ok(None);
    }
    let unread = |error: node_home::Error| failed_at(workspace.display(), error);
    let named = match node.http() {
        Ok(answered) => Some(answered),
        Err(_) => node.settings().map_err(unread)?.http.map(Place::at),
    };
    let Some(at) = named else {
        return Ok(None);
    };
    let holds = node.descriptor().map_err(unread)?;
    let down = |said| Stands::Down {
        said,
        log: Some(workspace.join(node_home::service::LOG)).filter(|log| log.exists()),
    };
    let stands = match node.keeping().map_err(unread)? {
        Keeping::Kept(Some(record)) if record.phase == Phase::Serving => Stands::Runs,
        Keeping::Kept(_) => Stands::Starts,
        Keeping::Free(Some(record)) => down(ended_on(record.end)),
        Keeping::Free(None) if may_answer(at) => Stands::Runs,
        Keeping::Free(None) => down(ended_on(None)),
    };
    let network = (holds.network, holds.time);
    Ok(Some(Apart {
        workspace,
        network,
        at,
        stands,
    }))
}

fn ended_on(end: Option<End>) -> Option<Phrase> {
    match end {
        Some(End::Asked) => None,
        Some(End::Failed { said } | End::Lost { said }) => Some(own(said)),
        Some(End::Outdated { version }) => Some(phrase(
            format!("Its network moved to protocol {version}, which this node does not run."),
            format!(
                "네트워크가 프로토콜 {version}로 옮겨 갔는데 이 노드는 그것을 돌리지 못합니다."
            ),
        )),
        Some(End::Unknown) | None => Some(phrase(
            "It ended without saying why, as it does when the computer is turned off.",
            "컴퓨터를 껐을 때처럼, 까닭을 남기지 않고 꺼졌습니다.",
        )),
    }
}

/// Whether something may answer at `at`: a node from before workspaces had a hold leaves no record even while it runs.
fn may_answer(at: std::net::SocketAddr) -> bool {
    let is_here = at.ip().is_loopback() | at.ip().is_unspecified();
    let refuses = || match std::net::TcpStream::connect(at) {
        Err(error) => error.kind() == std::io::ErrorKind::ConnectionRefused,
        Ok(_) => false,
    };
    !(is_here && refuses())
}

/// Has the node in `workspace` answer from its next start where it last did.
fn keep_its_address(workspace: &Path) -> Result<(), Phrase> {
    let node = node_home::Workspace::at(workspace);
    let Ok(answered) = node.http() else {
        return Ok(());
    };
    let kept = node.keep_http(answered);
    kept.map_err(|error| failed_at(workspace.display(), error))
}

/// Lists the folder `workspace`, left where it is, among those whose nodes the app runs.
fn link(ducktape_home: &Path, workspace: &Path) -> Result<(), Phrase> {
    let is_linked = !links_to(ducktape_home, workspace)?.is_empty();
    if is_linked {
        return Ok(());
    }
    let nodes = ducktape_home::nodes(ducktape_home);
    let link = fresh_in(ducktape_home);
    let linked =
        std::fs::create_dir_all(&nodes).and_then(|()| std::os::unix::fs::symlink(workspace, &link));
    linked.map_err(|error| failed_at(link.display(), error))
}

fn links_to(ducktape_home: &Path, workspace: &Path) -> Result<Vec<PathBuf>, Phrase> {
    let nodes = ducktape_home::nodes(ducktape_home);
    let entries = match std::fs::read_dir(&nodes) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read.map_err(|error| failed_at(nodes.display(), error))?,
    };
    let mut links = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| failed_at(nodes.display(), error))?
            .path();
        let leads_there = std::fs::read_link(&path).is_ok_and(|to| nodes.join(to) == workspace);
        if leads_there {
            links.push(path);
        }
    }
    Ok(links)
}

/// Whether the app made `workspace`, so it goes with its network; any other is its person's own folder.
fn is_made_in(ducktape_home: &Path, workspace: &Path) -> bool {
    let nodes = ducktape_home::nodes(ducktape_home);
    let is_local = workspace == ducktape_home::local_workspace(ducktape_home);
    is_local | (workspace.parent() == Some(nodes.as_path()))
}

pub(super) fn stays(workspace: &Path) -> bool {
    let ducktape_home = ducktape_home::root();
    !ducktape_home.is_ok_and(|ducktape_home| is_made_in(&ducktape_home, workspace))
}

/// Takes `workspace` off the list of those whose nodes the app runs, its folder left as it is: whether it was on it.
pub(super) fn let_go(workspace: &Path) -> Result<bool, Phrase> {
    unlinked(&ducktape_home::root().map_err(no_home)?, workspace)
}

fn unlinked(ducktape_home: &Path, workspace: &Path) -> Result<bool, Phrase> {
    let links = links_to(ducktape_home, workspace)?;
    for link in &links {
        std::fs::remove_file(link).map_err(|error| failed_at(link.display(), error))?;
    }
    Ok(!links.is_empty())
}

/// A workspace whose node the app runs, and the network its `ducktape` says it holds, or why it could not say.
pub(super) struct Held {
    pub(super) workspace: PathBuf,
    pub(super) network: Result<Option<(String, u64)>, Phrase>,
}

/// Each workspace whose node the app runs, asked what it holds.
pub(super) async fn held() -> Result<Vec<Held>, Phrase> {
    let mut held = Vec::new();
    for workspace in workspaces()? {
        let network = network_of(&workspace).await;
        held.push(Held { workspace, network });
    }
    Ok(held)
}

async fn network_of(workspace: &Path) -> Result<Option<(String, u64)>, Phrase> {
    let has_its_own = own_binary(workspace).exists();
    if !has_its_own {
        return Err(ON_THE_SHARED_ONE.into());
    }
    let printed = answered(workspace, Verb::Founded).await?;
    let founded = Founded::read(&printed).map_err(misprinted)?;
    Ok(founded.network)
}

/// The workspace that holds `network`, or every one that cannot say what it holds, each with why, where none that says
/// so does.
pub(super) fn workspace_of(workspaces: Vec<Held>, network: &(String, u64)) -> Found {
    let mut unsaid = Vec::new();
    for held in workspaces {
        match held.network {
            Ok(Some(of)) if of == *network => return Found::Here(held.workspace),
            Ok(_) => {}
            Err(why) => unsaid.push((held.workspace, why)),
        }
    }
    match unsaid.is_empty() {
        true => Found::Nowhere,
        false => Found::Unsaid(unsaid),
    }
}

/// The key the node in `workspace` signs with.
pub(super) async fn key_of(workspace: &Path) -> Result<Vec<u8>, Phrase> {
    let printed = answered(workspace, Verb::Identity).await?;
    hex_decode(printed.trim()).map_err(|error| failed_at(workspace.display(), error))
}

/// An invite to `network`, signed by the validator node this computer runs of it; `None` where it runs none.
pub(super) async fn invite(network: &(String, u64), hours: u64) -> Result<Option<String>, Phrase> {
    let here = match workspace_of(held().await?, network) {
        Found::Here(workspace) => workspace,
        Found::Nowhere => return Ok(None),
        Found::Unsaid(unsaid) => {
            return Err(Phrase::each(|tongue| {
                let each = unsaid.iter().map(|(workspace, why)| {
                    let (at, why) = (workspace.display(), why.of(tongue));
                    tongue.says(
                        format!("the node in {at} may be one of it: {why}"),
                        format!("{at}의 노드가 그 네트워크의 것일 수 있습니다: {why}"),
                    )
                });
                Words::joined(each, "\n")
            }));
        }
    };
    let invite = answered(&here, Verb::Invite { hours }).await?;
    Ok(Some(invite.trim().to_owned()))
}

fn kept(held: Held) -> Kept {
    let Held { workspace, network } = held;
    Kept {
        stopped: workspace.join(STOPPED).exists(),
        key_untold: workspace.join(KEY_UNTOLD).exists(),
        network,
        workspace,
    }
}

async fn published(client: &reqwest::Client, platform: &str) -> Result<Published, Phrase> {
    let at = format!("{}/{SIGNED_RELEASE}", publisher::NODE_RELEASE);
    let file = fetched(client, &at).await?;
    let binary = named_in(&file, platform).map_err(|refusal| {
        phrase(
            format!("{at} names no ducktape for {platform}: {refusal}"),
            format!("{at}에 {platform}용 ducktape가 없습니다: {refusal}"),
        )
    })?;
    Ok(Published { file, binary })
}

fn named_in(file: &[u8], platform: &str) -> Result<NodeBinary, Refusal> {
    let built = crate::update::own_sequence();
    node_binary(file, &TrustedKeys::published(), built, platform)
}

async fn kept_release(workspace: &Path, platform: &str) -> Result<Option<NodeBinary>, Phrase> {
    let file = read(own_release(workspace), |file| file).await?;
    Ok(file.and_then(|file| named_in(&file, platform).ok()))
}

fn newer(held: Option<Sha>, kept: Option<&NodeBinary>, released: &NodeBinary) -> bool {
    let is_the_release = held == Some(released.sha256);
    if is_the_release {
        return false;
    }
    let came_in = kept.filter(|kept| held == Some(kept.sha256));
    came_in.is_none_or(|kept| kept.time < released.time)
}

async fn own_sha256(workspace: &Path) -> Result<Option<Sha>, Phrase> {
    read(own_binary(workspace), |binary| Sha::digest(&binary)).await
}

async fn read<T: Send + 'static>(path: PathBuf, of: fn(Vec<u8>) -> T) -> Result<Option<T>, Phrase> {
    let named = path.display().to_string();
    rt::task::blocking(move || Ok(found(&path)?.map(of)))
        .await
        .map_err(|_| {
            phrase(
                format!("reading {named} did not finish"),
                format!("{named} 읽기를 마치지 못했습니다."),
            )
        })?
}

async fn checked(
    client: &reqwest::Client,
    released: &NodeBinary,
    fetching: &Fetched,
) -> Result<std::sync::Arc<Vec<u8>>, Phrase> {
    let NodeBinary { url, sha256, .. } = released;
    let binary = downloaded(client, url, fetching).await?;
    let fetched = Sha::digest(&binary);
    match fetched == *sha256 {
        true => Ok(std::sync::Arc::new(binary)),
        false => Err(phrase(
            format!("{url} has sha256 {fetched}, not the signed release's {sha256}"),
            format!("{url}의 sha256이 {fetched}로, 서명된 릴리스의 {sha256}와 다릅니다."),
        )),
    }
}

async fn made(workspace: &Path) -> Result<(), Phrase> {
    let path = workspace.to_path_buf();
    in_the_workspace(workspace, move || {
        std::fs::create_dir_all(&path).map_err(|error| failed_at(path.display(), error))
    })
    .await
}

async fn put(
    binary: &std::sync::Arc<Vec<u8>>,
    release: &[u8],
    workspace: &Path,
) -> Result<(), Phrase> {
    let (binary, release) = (binary.clone(), release.to_vec());
    let path = workspace.to_path_buf();
    in_the_workspace(workspace, move || {
        written(&binary, 0o755, &own_binary(&path))?;
        written(&release, 0o644, &own_release(&path))
    })
    .await
}

async fn in_the_workspace(
    workspace: &Path,
    write: impl FnOnce() -> Result<(), Phrase> + Send + 'static,
) -> Result<(), Phrase> {
    let named = workspace.display();
    rt::task::blocking(write).await.map_err(|_| {
        phrase(
            format!("writing in {named} did not finish"),
            format!("{named}에 쓰기를 마치지 못했습니다."),
        )
    })?
}

fn misprinted(why: Phrase) -> Phrase {
    because(
        "The node's tool did not say what became of the node",
        "노드 도구의 출력에서 노드의 상태를 읽지 못했습니다",
        &why,
    )
}

async fn stopped(workspace: &Path) -> Result<(), Phrase> {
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
    answered(workspace, Verb::Stop).await.map(drop)
}

pub(super) async fn taken_off(workspace: PathBuf) -> Result<(), Phrase> {
    ducktape_host::session::node_removed(workspace).await
}

pub(super) async fn left(workspace: PathBuf) -> Result<(), Phrase> {
    answered(&workspace, Verb::Leave).await.map(drop)
}

/// What the workspace's `ducktape` printed for `verb`, once it ended. Its stdin is a pipe held here until then, so a
/// `watch` ends when this app does.
async fn answered(workspace: &Path, verb: Verb) -> Result<String, Phrase> {
    let home = home()?;
    let binary = binary_of(workspace, &home);
    let line = verb.line();
    let named = format!("{} {line}", binary.display());
    let mut command = Command::new(&binary);
    command
        .arg("--workspace")
        .arg(workspace)
        .args(line.split(' '))
        .env("HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let running = rt::task::blocking(move || {
        let mut child = command.spawn()?;
        let stdin = child.stdin.take();
        let output = child.wait_with_output();
        drop(stdin);
        output
    });
    let output = running
        .await
        .map_err(|_| {
            phrase(
                format!("{named} did not finish"),
                format!("{named}을(를) 마치지 못했습니다."),
            )
        })?
        .map_err(|error| failed_at(&named, error))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(said(&output)),
    }
}

fn said(output: &Output) -> Phrase {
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

fn home() -> Result<PathBuf, Phrase> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from).ok_or_else(|| {
        phrase(
            "ducktape goes under $HOME, which is not set",
            "Ducktape는 $HOME 아래에 설치하는데, $HOME이 설정되어 있지 않습니다.",
        )
    })
}

fn workspaces() -> Result<Vec<PathBuf>, Phrase> {
    workspaces_in(&ducktape_home::root().map_err(no_home)?)
}

fn workspaces_in(ducktape_home: &Path) -> Result<Vec<PathBuf>, Phrase> {
    ducktape_home::made_workspaces(ducktape_home)
        .map_err(|error| failed_at(ducktape_home::nodes(ducktape_home).display(), error))
}

fn marked(workspace: &Path, mark: &str, holds: bool) -> Result<(), Phrase> {
    let mark = workspace.join(mark);
    let kept = match holds {
        true => std::fs::write(&mark, b""),
        false => match std::fs::remove_file(&mark) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        },
    };
    kept.map_err(|error| failed_at(mark.display(), error))
}

fn fresh_in(ducktape_home: &Path) -> PathBuf {
    ducktape_home::nodes(ducktape_home).join(format!("{:08x}", rand::random::<u32>()))
}

fn own_binary(workspace: &Path) -> PathBuf {
    workspace.join("bin").join("ducktape")
}

fn own_release(workspace: &Path) -> PathBuf {
    workspace.join("bin").join(SIGNED_RELEASE)
}

/// The `ducktape` that runs `workspace`: its own, else the one every node here ran on before each had its own.
fn binary_of(workspace: &Path, home: &Path) -> PathBuf {
    let own = own_binary(workspace);
    match own.exists() {
        true => own,
        false => home.join(".local").join("bin").join("ducktape"),
    }
}

fn found(path: &Path) -> Result<Option<Vec<u8>>, Phrase> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed_at(path.display(), error)),
    }
}

fn written(bytes: &[u8], mode: u32, path: &Path) -> Result<(), Phrase> {
    let part = path.with_extension(format!("{:08x}.part", rand::random::<u32>()));
    let folder = path.parent().unwrap_or(Path::new("/"));
    let written = there(folder)
        .and_then(|()| filled(&part, bytes, mode))
        .and_then(|()| std::fs::rename(&part, path));
    written.map_err(|error| {
        let _ = std::fs::remove_file(&part);
        failed_at(path.display(), error)
    })
}

fn there(folder: &Path) -> std::io::Result<()> {
    match std::fs::create_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        made => made,
    }
}

fn filled(part: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(part)?;
    file.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_channels_app_is_built_to_found_networks_here_and_published_on_its_channel() {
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

    #[test]
    fn the_node_is_taken_from_the_one_folder_the_mirror_publishes_it_in() {
        let mirror = include_str!("../../ops/signer/ducktape-mirror.sh");
        let folders: Vec<_> = mirror
            .lines()
            .filter_map(|line| line.trim_start().split_once("folder=")?.1.split(' ').next())
            .collect();
        let taken_from = publisher::NODE_RELEASE.rsplit('/').next().unwrap();
        assert_eq!(folders, [taken_from]);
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
    fn a_kept_node_is_asked_only_what_the_first_core_that_follows_votes_answers() {
        let every = [
            Verb::Founded,
            Verb::Identity,
            Verb::Invite { hours: 72 },
            Verb::Leave,
            Verb::Start,
            Verb::Stop,
            Verb::Watch,
        ];
        let answered_by_fa33b9b9 = |verb: &Verb| match verb {
            Verb::Founded => "founded",
            Verb::Identity => "identity",
            Verb::Invite { .. } => "invite --hours 72",
            Verb::Leave => "leave",
            Verb::Start => "start",
            Verb::Stop => "stop",
            Verb::Watch => "watch",
        };
        for verb in every {
            assert_eq!(verb.line(), answered_by_fa33b9b9(&verb));
        }
    }

    fn sha256_of(path: &Path) -> Option<Sha> {
        found(path).unwrap().map(|bytes| Sha::digest(&bytes))
    }

    #[test]
    fn a_binary_is_put_whole_at_its_place_in_place_of_the_one_there_with_its_release_beside_it() {
        let home = tempfile::tempdir().unwrap();
        let workspace = home.path();
        assert_eq!(sha256_of(&own_binary(workspace)), None);
        let give = |binary: &[u8], release: &[u8]| {
            let binary = std::sync::Arc::new(binary.to_vec());
            let given = put(&binary, release, workspace);
            rt::task::handle().block_on(given).unwrap();
        };
        give(b"old", b"the release before");
        give(b"new", b"the release");
        assert_eq!(sha256_of(&own_binary(workspace)), Some(Sha::digest(b"new")));
        let release = found(&own_release(workspace)).unwrap();
        assert_eq!(release.as_deref(), Some(b"the release".as_slice()));
        let left: Vec<_> = std::fs::read_dir(workspace.join("bin")).unwrap().collect();
        assert_eq!(left.len(), 2);
    }

    #[test]
    fn a_removed_workspace_is_not_made_again_by_a_binary_that_came_late() {
        let home = tempfile::tempdir().unwrap();
        let workspace = home.path().join("removed");
        let binary = std::sync::Arc::new(b"late".to_vec());
        let given = rt::task::handle().block_on(put(&binary, b"its release", &workspace));
        assert!(given.is_err());
        assert!(!workspace.exists());
    }

    fn release(binary: &[u8], time: u64) -> NodeBinary {
        NodeBinary {
            url: "https://downloads.test/ducktape".to_owned(),
            sha256: Sha::digest(binary),
            time,
        }
    }

    #[test]
    fn a_ducktape_is_exchanged_for_a_later_release_and_never_for_the_one_it_is_or_an_earlier() {
        let held = Some(Sha::digest(b"held"));
        let kept = release(b"held", 20);
        let newer = |released: &NodeBinary| newer(held, Some(&kept), released);
        assert!(newer(&release(b"later", 21)));
        assert!(!newer(&release(b"earlier", 19)));
        assert!(!newer(&release(b"another of that time", 20)));
        assert!(!newer(&release(b"held", 21)));
    }

    #[test]
    fn a_ducktape_that_is_missing_or_not_of_the_release_kept_beside_it_is_exchanged() {
        let kept = release(b"given", 20);
        let earlier = release(b"earlier", 19);
        let by_hand = Some(Sha::digest(b"put there by hand"));
        assert!(newer(by_hand, Some(&kept), &earlier));
        assert!(newer(by_hand, None, &earlier));
        assert!(newer(None, Some(&kept), &earlier));
    }

    #[test]
    fn a_workspace_runs_on_its_own_ducktape_and_one_from_before_on_the_shared_one() {
        let home = tempfile::tempdir().unwrap();
        let workspace = ducktape_home::nodes(home.path()).join("a");
        let shared = home.path().join(".local/bin/ducktape");
        assert_eq!(binary_of(&workspace, home.path()), shared);
        std::fs::create_dir_all(&workspace).unwrap();
        written(b"own", 0o755, &own_binary(&workspace)).unwrap();
        assert_eq!(binary_of(&workspace, home.path()), own_binary(&workspace));
        assert!(!shared.exists());
    }

    const REFUSES: &str = "the protocol trust record could not be read or installed";
    const AT: &str = "127.0.0.1:62409";

    /// A node of `home-net` in `workspace` that last answered at `AT`.
    fn a_node_in(workspace: &Path) -> node_home::Workspace {
        std::fs::create_dir_all(workspace).unwrap();
        std::fs::write(workspace.join("identity.key"), b"").unwrap();
        let node = node_home::Workspace::at(workspace);
        node.write_http(AT.parse().unwrap()).unwrap();
        let descriptor = node_home::Descriptor {
            network: "home-net".to_owned(),
            time: 7,
            block_time_ms: 1000,
        };
        let unanchored = None::<&node_home::Descriptor>;
        node.mark_founded(&descriptor, unanchored).unwrap();
        node
    }

    fn failed_in(workspace: &Path) {
        let hold = a_node_in(workspace).hold(node_home::Holder::Run).unwrap();
        let said = REFUSES.to_owned();
        hold.ended(End::Failed { said }).unwrap();
    }

    fn read_in(ducktape_home: &Path, registered: &[&Path]) -> Vec<Apart> {
        let registered = registered.iter().map(|path| path.to_path_buf()).collect();
        let read = apart_in(ducktape_home, Ok(registered));
        read.into_iter().map(Result::unwrap).collect()
    }

    fn down_in(workspace: &Path, said: &str) -> Apart {
        Apart {
            workspace: workspace.to_path_buf(),
            network: ("home-net".to_owned(), 7),
            at: AT.parse().unwrap(),
            stands: Stands::Down {
                said: Some(Phrase::as_is(said.to_owned())),
                log: None,
            },
        }
    }

    #[test]
    fn a_node_in_the_home_itself_or_a_registered_folder_is_found_down_with_its_last_error() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("home");
        assert_eq!(read_in(&home, &[]), Vec::new());
        assert!(!home.exists(), "looking made a folder");
        let elsewhere = folder.path().join("pond");
        let gone = folder.path().join("gone");
        for workspace in [&home, &elsewhere] {
            failed_in(workspace);
        }
        failed_in(&ducktape_home::nodes(&home).join("a"));
        let found = read_in(&home, &[&elsewhere, &gone]);
        assert_eq!(
            found,
            [down_in(&elsewhere, REFUSES), down_in(&home, REFUSES)]
        );
        assert!(!gone.exists(), "looking made a folder");
        std::fs::write(home.join(node_home::service::LOG), b"").unwrap();
        let log = Some(home.join(node_home::service::LOG));
        let [found] = &read_in(&home, &[])[..] else {
            panic!("the home's node alone")
        };
        assert!(matches!(&found.stands, Stands::Down { log: read, .. } if *read == log));
    }

    #[test]
    fn a_node_is_down_only_once_no_process_keeps_its_workspace() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        let stands = || read_in(home, &[]).remove(0).stands;
        let hold = a_node_in(home).hold(node_home::Holder::Run).unwrap();
        assert_eq!(stands(), Stands::Starts);
        hold.serving().unwrap();
        assert_eq!(stands(), Stands::Runs);
        drop(hold);
        assert!(matches!(stands(), Stands::Down { said: Some(_), .. }));
        let hold = a_node_in(home).hold(node_home::Holder::Run).unwrap();
        hold.ended(End::Asked).unwrap();
        drop(hold);
        let asked = Stands::Down {
            said: None,
            log: None,
        };
        assert_eq!(stands(), asked);
    }

    #[test]
    fn a_node_from_before_the_hold_is_down_only_where_nothing_answers_at_its_address() {
        let folder = tempfile::tempdir().unwrap();
        let answering = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let node = a_node_in(folder.path());
        node.write_http(answering.local_addr().unwrap()).unwrap();
        let stands = || read_in(folder.path(), &[]).remove(0).stands;
        assert_eq!(stands(), Stands::Runs);
        let kept_open = std::net::TcpStream::connect(answering.local_addr().unwrap()).unwrap();
        node.write_http(kept_open.local_addr().unwrap()).unwrap();
        let down = Stands::Down {
            said: ended_on(None),
            log: None,
        };
        assert_eq!(stands(), down);
        node.write_http("192.0.2.7:62409".parse().unwrap()).unwrap();
        assert_eq!(stands(), Stands::Runs, "an address elsewhere is not asked");
    }

    #[test]
    fn a_node_is_where_it_last_answered_and_starts_there_again_whatever_its_settings_name() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        failed_in(home);
        let node = node_home::Workspace::at(home);
        let kept = || node.settings().unwrap().http.map(Place::at);
        for named in ["127.0.0.1:8545", "127.0.0.1:0", AT] {
            std::fs::write(node.settings_file(), format!("http = \"{named}\"\n")).unwrap();
            assert_eq!(read_in(home, &[]), [down_in(home, REFUSES)], "{named}");
            keep_its_address(home).unwrap();
            assert_eq!(kept(), Some(AT.parse().unwrap()), "{named}");
        }
        std::fs::remove_file(home.join("http")).unwrap();
        assert_eq!(read_in(home, &[]), [down_in(home, REFUSES)]);
        keep_its_address(home).unwrap();
        assert_eq!(kept(), Some(AT.parse().unwrap()));
    }

    #[test]
    fn a_node_taken_over_is_the_apps_in_the_folder_it_has_at_the_address_it_had_until_let_go() {
        let folder = tempfile::tempdir().unwrap();
        let (home, elsewhere) = (folder.path().join("home"), folder.path().join("pond"));
        for workspace in [&home, &elsewhere] {
            failed_in(workspace);
            for _ in 0..2 {
                keep_its_address(workspace).unwrap();
                link(&home, workspace).unwrap();
            }
            let node = node_home::Workspace::at(workspace);
            let kept = node.settings().unwrap().http.map(Place::at);
            assert_eq!(kept, Some(AT.parse().unwrap()));
            assert!(!is_made_in(&home, workspace));
        }
        assert_eq!(read_in(&home, &[&elsewhere]), Vec::new());
        let mut run = workspaces_in(&home).unwrap();
        run.sort();
        assert_eq!(run, [home.clone(), elsewhere.clone()]);
        assert_eq!(unlinked(&home, &home), Ok(true));
        assert_eq!(unlinked(&home, &home), Ok(false));
        assert_eq!(workspaces_in(&home), Ok(vec![elsewhere.clone()]));
        assert_eq!(read_in(&home, &[]), [down_in(&home, REFUSES)]);
        let made = ducktape_home::nodes(&home).join("a");
        assert!(is_made_in(&home, &made));
        assert!(is_made_in(&home, &ducktape_home::local_workspace(&home)));
    }

    #[test]
    fn stopping_a_proposed_workspace_runs_nothing() {
        let home = tempfile::tempdir().unwrap();
        let workspace = fresh_in(home.path());
        assert_eq!(rt::task::handle().block_on(stopped(&workspace)), Ok(()));
        assert!(!workspace.exists());
    }

    #[test]
    fn a_workspace_keeps_each_mark_until_it_is_taken_away() {
        let ducktape_home = tempfile::tempdir().unwrap();
        let workspace = ducktape_home.path().to_path_buf();
        let kept = || {
            let workspace = workspace.clone();
            let network = Ok(Some(("duckpond".to_owned(), 7)));
            let kept = kept(Held { workspace, network });
            (kept.stopped, kept.key_untold)
        };
        assert_eq!(kept(), (false, false));
        marked(&workspace, STOPPED, true).unwrap();
        assert_eq!(kept(), (true, false));
        marked(&workspace, KEY_UNTOLD, true).unwrap();
        assert_eq!(kept(), (true, true));
        marked(&workspace, STOPPED, false).unwrap();
        assert_eq!(kept(), (false, true));
        marked(&workspace, STOPPED, false).unwrap();
        marked(&workspace, KEY_UNTOLD, false).unwrap();
        assert_eq!(kept(), (false, false));
    }

    fn holding(at: &str, network: Result<Option<(&str, u64)>, Phrase>) -> Held {
        Held {
            workspace: PathBuf::from(at),
            network: network.map(|held| held.map(|(name, founded)| (name.to_owned(), founded))),
        }
    }

    #[test]
    fn a_network_is_in_the_one_workspace_that_holds_it_and_in_none_where_none_does() {
        let workspaces = || {
            vec![
                holding("/local", Ok(Some(("ending", 1)))),
                holding("/nodes/a", Ok(Some(("ending", 2)))),
                holding("/nodes/b", Ok(Some(("other", 2)))),
                holding("/nodes/c", Ok(None)),
            ]
        };
        let found =
            |name: &str, founded: u64| workspace_of(workspaces(), &(name.to_owned(), founded));
        assert_eq!(found("ending", 1), Found::Here(PathBuf::from("/local")));
        assert_eq!(found("ending", 2), Found::Here(PathBuf::from("/nodes/a")));
        assert_eq!(found("other", 2), Found::Here(PathBuf::from("/nodes/b")));
        assert_eq!(found("other", 1), Found::Nowhere);
    }

    #[test]
    fn a_workspace_that_cannot_say_what_it_holds_is_why_only_where_no_other_holds_the_network() {
        let network = ("ending".to_owned(), 1);
        let silent = || holding("/nodes/a", Err(ON_THE_SHARED_ONE.into()));
        let holds = holding("/nodes/b", Ok(Some(("ending", 1))));
        let found = workspace_of(vec![silent(), holds], &network);
        assert_eq!(found, Found::Here(PathBuf::from("/nodes/b")));
        let unsaid = vec![(PathBuf::from("/nodes/a"), ON_THE_SHARED_ONE.into())];
        assert_eq!(
            workspace_of(vec![silent()], &network),
            Found::Unsaid(unsaid)
        );
    }

    #[test]
    fn a_workspace_on_the_shared_ducktape_is_not_taken_for_one_that_holds_no_network() {
        let home = tempfile::tempdir().unwrap();
        let said = rt::task::handle().block_on(network_of(home.path()));
        assert_eq!(said, Err(ON_THE_SHARED_ONE.into()));
    }
}
