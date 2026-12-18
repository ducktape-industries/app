//! pushd, the app's host without a window.
//!
//! What becomes a notice, for whom, its words, its tag, its link and when it
//! is taken down are decided by EACH PROGRAM in its own code: its notifier,
//! which its view's module carries (or, in code packed before that, the
//! `ducktape.notify` section of its code blob). The SDK fixes the shape;
//! pushd, like the app, is a generic carrier. It names no program and judges
//! no notice.
//!
//! For each network it follows ONE node and trusts it, as the app does: no
//! light client, no block sync. It moves on what that node tells it (each
//! new head, each write of the programs role) and on what its door tells it
//! (a desk came or went, a registration was taken), never on a clock of its
//! own. Both come from the runtime's feeds (`runtime::heights`,
//! `runtime::writes`), which wait out a gap in the node and read again once
//! it answers, so one network's gap leaves the other networks' pushes
//! running; a feed ends only when the node refuses it or its task dies,
//! and either ends the process, for its service manager to start again.
//! For the accounts with a device in the registry (`registry.rs`: a phone
//! registers its push token signed by a key identity says acts as the
//! account), it runs each listed program's notifier through the app's own
//! runtime as its manifest asks: one that declares `recipient` ONCE for all
//! of them (`ducktape_host::runtime::notify_fanned`), reading each room once
//! and asking in an account's name only what concerns that account; one that
//! declares none once per account (`notify_unfanned`), as the desktop runs it
//! for the person at the screen. Each account has its own session (`signer`
//! the account's canonical key, `connected`, no screen), store under
//! `--data`, centre (the fold by tag) and channel. Its queries for an account are signed
//! with the reader key the account's phone registered (identity's
//! `AddReaderKey`: it reads as the account and signs nothing), else with
//! pushd's own key. A notifier never signs (`op.submit` is not a
//! notifier's), so pushd holds no key that signs for a user.
//!
//! The channel is `push` (`push.rs`): a call goes to the account's phones as
//! an APNs VoIP push and an FCM high-priority message, a notice as an APNs
//! alert and an FCM message the app shows, a withdraw as a background push
//! and a `withdraw` message; every notice is also one JSON line on stdout
//! (`log`), as is each badge that moved. A browser's subscription takes each
//! as a Web Push (`web_push.rs`). The APNs auth key, the Firebase service
//! account and the VAPID key are files pushd.toml names (`[apns]`, `[fcm]`,
//! `[web_push]`), never in a repo; without them a notice is logged only.
//!
//! A desk (the desktop app, open) attends over the door (`attend.rs`): while
//! one of the account's desks is in front, a notice goes down its connection
//! and to no phone; else to the phones; with no phone, to a desk out of
//! focus. A seen from any device takes the notice down everywhere. An
//! account with a desk and no phone is carried too, on the desk's key.
//!
//! The runtime keeps one network per process, so pushd runs one process per
//! network: with several in the config and no `--network`, it starts itself
//! once for each and waits on them. The registry's door (`listen`) is the
//! process without `--network`: the supervisor, or the one process of a
//! one-network config. The children read the registry's files.
//!
//! ```text
//! pushd --config pushd.toml --data /var/lib/pushd [--network NAME]
//! pushd probe --config pushd.toml      one push per credential to a made-up token: the answer proves the credential
//! ```

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use ducktape_host::backend;
use ducktape_host::contract::{
    self, Banners, Dirs, KeyKind, KeyRefusal, KeyStorage, Limits, MintInvite, NetworkKeys, OsFacts,
    OsServices, Preload, Secrets,
};
use ducktape_host::runtime::notify::{
    CenterHandle, Click, Notice, NoticeKind, Permission, Settings,
};
use ducktape_host::runtime::{self, Answered, Carried, Fanout, Intent, Recipient};

mod attend;
mod push;
mod registry;
mod web_push;
use attend::Desks;
use push::{Apns, ApnsConfig, Fcm, FcmConfig, Push};
use registry::{Devices, Door, Followed};
use web_push::{WebPush, WebPushConfig};

#[derive(Debug, serde::Deserialize)]
struct Config {
    #[serde(default)]
    networks: Vec<Network>,
    listen: Option<String>,
    apns: Option<ApnsConfig>,
    fcm: Option<FcmConfig>,
    web_push: Option<WebPushConfig>,
}

#[derive(Debug, serde::Deserialize)]
struct Network {
    name: String,
    node_url: String,
}

fn devices_file(data: &Path, network: &str) -> PathBuf {
    data.join(network).join("devices.json")
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if args
        .next()
        .is_some_and(|arg| arg == ducktape_host::runner::COMPILE_APART)
    {
        let args: Vec<std::ffi::OsString> = args.collect();
        std::process::exit(ducktape_host::runner::compile_child(&args));
    }
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(target: "pushd", %error, "pushd stopped");
            ExitCode::FAILURE
        }
    }
}

fn start() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    let probing = args.next_if_eq("probe").is_some();
    let (mut config, mut data, mut only) = (None, None, None);
    while let Some(arg) = args.next() {
        let value = args.next().ok_or_else(|| format!("{arg} takes a value"))?;
        match arg.as_str() {
            "--config" => config = Some(PathBuf::from(value)),
            "--data" => data = Some(PathBuf::from(value)),
            "--network" => only = Some(value),
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    let usage = "pushd --config FILE --data DIR [--network NAME] | pushd probe --config FILE";
    let config_path = config.ok_or(usage)?;
    let text = std::fs::read_to_string(&config_path)
        .map_err(|error| format!("{}: {error}", config_path.display()))?;
    let config: Config = toml::from_str(&text).map_err(|error| error.to_string())?;
    if probing {
        return probe(&config);
    }
    let data = data.ok_or(usage)?;
    if let Some(bad) = config
        .networks
        .iter()
        .find(|network| !is_single_path_segment(&network.name))
    {
        return Err(format!(
            "a network's name is [A-Za-z0-9._-]: {:?}",
            bad.name
        ));
    }
    let web = |url: &str| url.starts_with("http://") || url.starts_with("https://");
    if let Some(bad) = config
        .networks
        .iter()
        .find(|network| !web(&network.node_url))
    {
        return Err(format!(
            "a network's node_url is an http:// or https:// URL: {:?}",
            bad.node_url
        ));
    }
    if config.networks.is_empty() {
        return Err("the config lists no [[networks]]".into());
    }
    let only = match only {
        Some(name) => Some(
            (config.networks.iter())
                .find(|network| network.name == name)
                .ok_or_else(|| format!("the config lists no network {name}"))?,
        ),
        None => None,
    };
    let home = match (only, &config.networks[..]) {
        (Some(network), _) | (None, [network]) => data.join(&network.name),
        (None, _) => data.clone(),
    };
    let installed = installed::install(Arc::new(Headless::new(&home)?));
    match (only, &config.networks[..]) {
        (Some(network), _) => run(network, &config, &data, None, &installed),
        (None, [network]) => {
            let door = open_door(&config, &data, &installed)?;
            run(network, &config, &data, door, &installed)
        }
        (None, networks) => {
            let door = open_door(&config, &data, &installed)?;
            supervise(&config_path, &data, networks, door, &installed)
        }
    }
}

fn is_single_path_segment(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

mod installed {
    use super::{Arc, OsServices, contract};

    /// What only [`install`] makes and every process path takes: none runs before the
    /// process's services are in.
    pub struct Installed(());

    pub fn install(os: Arc<dyn OsServices>) -> Installed {
        contract::install(os);
        Installed(())
    }
}

type DoorLost = tokio::sync::mpsc::UnboundedReceiver<String>;

fn open_door(
    config: &Config,
    data: &Path,
    _: &installed::Installed,
) -> Result<Option<DoorLost>, String> {
    let Some(listen) = &config.listen else {
        tracing::warn!(target: "pushd", "no `listen`: no device can register");
        return Ok(None);
    };
    let listener =
        std::net::TcpListener::bind(listen).map_err(|error| format!("{listen}: {error}"))?;
    let networks = config
        .networks
        .iter()
        .map(|network| {
            Ok(Arc::new(Followed {
                name: network.name.clone(),
                devices: Devices::load(&devices_file(data, &network.name))?,
                client: backend::rpc_client(network.node_url.clone()),
                chain: Mutex::default(),
                attend: attend::socket(&data.join(&network.name)),
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    tracing::info!(target: "pushd", listen, networks = networks.len(), "the door is open");
    let door = Arc::new(Door::new(networks, Arc::new(process_query_signing_key())));
    door.serve(listener).map(Some)
}

async fn door_lost(door: &mut Option<DoorLost>) -> String {
    match door {
        Some(door) => (door.recv().await).unwrap_or_else(|| "it stopped".to_owned()),
        None => std::future::pending().await,
    }
}

fn supervise(
    config: &Path,
    data: &Path,
    networks: &[Network],
    mut door: Option<DoorLost>,
    _: &installed::Installed,
) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|error| error.to_string())?;
    rt::task::handle().block_on(async {
        let mut children = Vec::new();
        for network in networks {
            let child = tokio::process::Command::new(&me)
                .arg("--config")
                .arg(config)
                .arg("--data")
                .arg(data)
                .args(["--network", &network.name])
                .spawn()
                .map_err(|error| format!("{}: {error}", network.name))?;
            children.push((network.name.clone(), child));
        }
        let waits = children.iter_mut().map(|(_, child)| Box::pin(child.wait()));
        let ended = tokio::select! {
            (ended, at, _) = futures::future::select_all(waits) => match ended {
                Ok(status) => format!("the pushd of {} ended: {status}", networks[at].name),
                Err(error) => error.to_string(),
            },
            lost = door_lost(&mut door) => format!("the door: {lost}"),
        };
        for (name, other) in &mut children {
            if let Err(error) = other.start_kill() {
                tracing::warn!(target: "pushd", network = name.as_str(), %error,
                    "its pushd was not sent the kill");
            }
        }
        Err::<(), String>(ended)
    })
}

type Credentials = (Option<Arc<Apns>>, Option<Arc<Fcm>>, Option<Arc<WebPush>>);

fn credentials(config: &Config) -> Result<Credentials, String> {
    let apns = config
        .apns
        .as_ref()
        .map(Apns::load)
        .transpose()?
        .map(Arc::new);
    let fcm = config
        .fcm
        .as_ref()
        .map(Fcm::load)
        .transpose()?
        .map(Arc::new);
    let web = config
        .web_push
        .as_ref()
        .map(WebPush::load)
        .transpose()?
        .map(Arc::new);
    Ok((apns, fcm, web))
}

fn run(
    network: &Network,
    config: &Config,
    data: &Path,
    mut door: Option<DoorLost>,
    _: &installed::Installed,
) -> Result<(), String> {
    let (apns, fcm, web) = credentials(config)?;
    let http: Arc<dyn push::Http> = Arc::new(push::Client::new()?);
    let home = data.join(&network.name);
    contract::install_runner(Arc::new(ducktape_host::runner::WasmtimeRunner::new(
        contract::RunnerConfig {
            signals_based_traps: true,
            cache_dir: Some(home.join("cache").join("view-code")),
            compile_apart: match cfg!(target_os = "linux") {
                true => Some("/proc/self/exe".into()),
                false => std::env::current_exe().ok(),
            },
        },
    )));
    let client = backend::rpc_client(network.node_url.clone());
    let status = rt::task::handle()
        .block_on(client.status())
        .map_err(|error| format!("{}: not reached: {error}", network.node_url))?;
    let chain = ducklink::ChainId::of(&status.network, &status.genesis)
        .map_or_else(|| status.network.clone(), |chain| chain.to_string());
    let file = devices_file(data, &network.name);
    let devices = Devices::load(&file)?;
    tracing::info!(target: "pushd", network = network.name, chain, height = status.height,
        accounts = devices.accounts().len(), "following the node");
    let eligibility: Arc<dyn push::Eligibility> = Arc::new(Identity {
        client: client.clone(),
        network: status.network.clone(),
        reader: process_query_signing_key(),
    });
    let desks = Arc::new(Desks::default());
    let pushes: Arc<Mutex<HashMap<u64, Arc<Push>>>> = Arc::default();
    let held = |pushes: &Mutex<HashMap<u64, Arc<Push>>>| {
        pushes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    };
    let withdraw: attend::Withdraw = {
        let (pushes, chain) = (pushes.clone(), chain.clone());
        Arc::new(move |account, tag: String| {
            if let Some(push) = held(&pushes).get(&account) {
                push.withdraw(&chain, &tag);
            }
        })
    };
    attend::listen(
        &attend::socket(&home),
        desks.clone(),
        devices.clone(),
        withdraw,
    )?;
    devices.follow(&file);
    let carrying = runtime::Network::new();
    let fanout: Arc<Fanout> = Arc::new(tokio::sync::watch::channel(BTreeMap::new()).0);
    let (shared_said, _shared_heard) = futures::channel::mpsc::unbounded();
    let shared_session = runtime::props(true, &chain, "", None, &network.node_url);
    let _fanned = runtime::notify_fanned(
        &carrying,
        Recipient {
            session: tokio::sync::watch::channel(Some(shared_session)).0,
            store: home.join("shared").join("store"),
            center: CenterHandle::of(&chain),
            settings: Some(settings()),
            banners: Arc::new(Nowhere),
            said: shared_said,
            reader: None,
        },
        fanout.clone(),
    );
    let mut carried: HashMap<u64, (String, String, Carried)> = HashMap::new();
    let carry = |carried: &mut HashMap<u64, (String, String, Carried)>| {
        let mut wanted: Vec<(u64, String, String)> = devices
            .accounts()
            .into_iter()
            .map(|(account, key)| (account, key, devices.reader(account).unwrap_or_default()))
            .collect();
        for (account, key) in desks.accounts() {
            let has_a_phone = wanted.iter().any(|(phone, ..)| *phone == account);
            if !has_a_phone {
                wanted.push((account, key, String::new()));
            }
        }
        carried.retain(|account, (signer, seed, _)| {
            wanted.contains(&(*account, signer.clone(), seed.clone()))
        });
        pushes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|account, _| wanted.iter().any(|(wanted, ..)| wanted == account));
        let mut fanned = Vec::new();
        for (account, signer, seed) in wanted {
            if carried.contains_key(&account) {
                continue;
            }
            let (said, heard) = futures::channel::mpsc::unbounded();
            let session = runtime::props(true, &chain, &signer, Some(account), &network.node_url);
            let push = pushes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .entry(account)
                .or_insert_with(|| {
                    Arc::new(
                        Push::new(
                            Log {
                                network: network.name.clone(),
                                account,
                            },
                            chain.clone(),
                            account,
                            devices.clone(),
                            (apns.clone(), fcm.clone()),
                            http.clone(),
                            eligibility.clone(),
                        )
                        .with_desks(desks.clone())
                        .with_web(web.clone())
                        .kept_at(
                            home.join("accounts")
                                .join(account.to_string())
                                .join("shown.json"),
                        ),
                    )
                })
                .clone();
            let reader = registry::reader_key(&seed)
                .ok()
                .map(|key| Arc::new(key) as Arc<dyn noded_client::Signer>);
            let store = home
                .join("accounts")
                .join(account.to_string())
                .join("store");
            let center = CenterHandle::of(&chain);
            fanned.push((
                account,
                Arc::new(Recipient {
                    session: tokio::sync::watch::channel(Some(session.clone())).0,
                    store: store.clone(),
                    center: center.clone(),
                    settings: Some(settings()),
                    banners: push.clone(),
                    said: said.clone(),
                    reader: reader.clone(),
                }),
            ));
            let own = runtime::notify_unfanned(
                &carrying,
                Recipient {
                    session: tokio::sync::watch::channel(Some(session)).0,
                    store,
                    center,
                    settings: Some(settings()),
                    banners: push,
                    said,
                    reader,
                },
            );
            rt::task::handle().spawn(badges(heard, network.name.clone(), account));
            carried.insert(account, (signer, seed, own));
        }
        fanout.send_modify(|recipients| {
            recipients.retain(|account, _| carried.contains_key(account));
            recipients.extend(fanned);
        });
    };
    carry(&mut carried);
    let seat = backend::KeySeats::default().of(&chain, &status.network);
    if let Err(other) = carrying.connected(&client, &seat) {
        tracing::error!(target: "pushd", bound = other.bound, reached = other.reached, "the node is of another chain");
    }
    let roles = status.roles;
    let programs = (roles.bound(abi::role::PROGRAMS))
        .map_err(|_| format!("{}: the network binds no programs role", network.node_url))?;
    let mut programs_writes = runtime::writes(&client, programs);
    let mut heads = runtime::heights(&client);
    let handle = rt::task::handle();
    let lost = handle.block_on(async {
        loop {
            tokio::select! {
                head = heads.next() => match head {
                    Some(height) => {
                        carrying.head_reached(height);
                        for push in held(&pushes).into_values().filter(|push| push.holding()) {
                            tokio::task::spawn_blocking(move || push.release());
                        }
                    }
                    None => return "the node refused the heads".to_owned(),
                },
                wrote = programs_writes.next() => match wrote {
                    Some(()) => {
                        carrying.deployments_checked();
                        if let Some(moved) = roles_moved(&client, &roles).await {
                            return moved;
                        }
                    }
                    None => return "the node refused the programs role's writes".to_owned(),
                },
                lost = door_lost(&mut door) => return format!("the door: {lost}"),
                () = desks.moved() => {
                    carry(&mut carried);
                    tracing::info!(target: "pushd", accounts = carried.len(), "desks moved");
                }
                () = devices.moved() => {
                    if devices.follow(&file) {
                        carry(&mut carried);
                        tracing::info!(target: "pushd", accounts = carried.len(), "devices read again");
                    }
                }
            }
        }
    });
    Err(format!("{}: {lost}", network.node_url))
}

async fn roles_moved(client: &backend::RpcClient, roles: &abi::Roles) -> Option<String> {
    match client.status().await {
        Ok(status) if status.roles == *roles => None,
        Ok(_) => Some("the network's roles moved".to_owned()),
        Err(error) => Some(format!("status not read: {error}")),
    }
}

struct Identity {
    client: backend::RpcClient,
    network: String,
    reader: commonware_cryptography::ed25519::PrivateKey,
}

impl push::Eligibility for Identity {
    fn acting(
        &self,
        account: u64,
        keys: &[String],
    ) -> Result<std::collections::BTreeSet<String>, String> {
        rt::task::handle().block_on(async {
            let mut acting = std::collections::BTreeSet::new();
            for key in keys {
                let Ok(bytes) = noded_client::hex::hex_decode(key) else {
                    continue;
                };
                let of = noded_client::identity::account_of_key(
                    &self.client,
                    &self.network,
                    bytes,
                    &self.reader,
                )
                .await?;
                if of.map(|(number, _)| number) == Some(account) {
                    acting.insert(key.clone());
                }
            }
            Ok(acting)
        })
    }
}

struct Probe;

impl push::Eligibility for Probe {
    fn acting(
        &self,
        _: u64,
        keys: &[String],
    ) -> Result<std::collections::BTreeSet<String>, String> {
        Ok(keys.iter().cloned().collect())
    }
}

fn probe(config: &Config) -> Result<(), String> {
    let (apns, fcm, _) = credentials(config)?;
    let http: Arc<dyn push::Http> = Arc::new(push::Client::new()?);
    let devices = Arc::new(Devices::default());
    let row = |kind: &str, token: &str, env: &str| registry::Row {
        account: 0,
        key: format!("probe-{kind}-{env}"),
        kind: kind.into(),
        token: token.into(),
        env: env.into(),
        at: 1,
        reader: String::new(),
    };
    if apns.is_some() {
        let _ = devices.put(row("apns", &"0".repeat(64), "production"));
        let _ = devices.put(row("apns", &"1".repeat(64), "sandbox"));
    }
    if fcm.is_some() {
        let _ = devices.put(row("fcm", "probe-token-that-is-no-device", ""));
    }
    if apns.is_none() && fcm.is_none() {
        return Err("the config names no [apns] or [fcm] credential".into());
    }
    let push = Push::new(
        Log {
            network: "probe".into(),
            account: 0,
        },
        "probe-00000000".into(),
        0,
        devices,
        (apns, fcm),
        http,
        Arc::new(Probe),
    );
    let taken = push.post(
        &Notice {
            title: "pushd probe".into(),
            body: "a push to no device".into(),
            tag: "probe".into(),
            program: "pushd".into(),
            ..Notice::default()
        },
        None,
    );
    println!("probe: the answers are above (a token named as bad = the credential is good)");
    match taken {
        true => Err("a push to a made-up token was taken".into()),
        false => Ok(()),
    }
}

struct Log {
    network: String,
    account: u64,
}

impl Banners for Log {
    fn post(&self, notice: &Notice, _: Option<Click>) -> bool {
        println!("{}", line(&self.network, self.account, notice));
        true
    }

    fn withdraw(&self, _: &str, tag: &str) {
        let withdrawn = serde_json::json!({
            "channel": "log",
            "network": self.network,
            "account": self.account,
            "withdraw": tag,
        });
        println!("{withdrawn}");
    }
}

fn settings() -> Settings {
    Settings {
        banners: true,
        in_front: false,
        views: BTreeMap::new(),
        unasked: Some(Permission::Allow),
    }
}

fn line(network: &str, account: u64, notice: &Notice) -> String {
    serde_json::json!({
        "channel": "log",
        "network": network,
        "account": account,
        "program": notice.program,
        "kind": match notice.kind {
            NoticeKind::Notice => "notice",
            NoticeKind::Call => "call",
        },
        "tag": notice.tag,
        "link": notice.link,
    })
    .to_string()
}

async fn badges(
    mut heard: futures::channel::mpsc::UnboundedReceiver<(&'static str, Intent)>,
    network: String,
    account: u64,
) {
    use futures::StreamExt as _;
    let mut kept: BTreeMap<&'static str, i64> = BTreeMap::new();
    while let Some((program, intent)) = heard.next().await {
        let Intent::Badge(count) = intent else {
            continue;
        };
        if kept.insert(program, count) != Some(count) {
            let badge = serde_json::json!({
                "channel": "log",
                "network": network,
                "account": account,
                "program": program,
                "badge": count,
            });
            println!("{badge}");
        }
    }
}

struct Headless {
    dirs: Dirs,
    reader: Arc<dyn noded_client::Signer>,
}

impl Headless {
    fn new(home: &Path) -> Result<Self, String> {
        let runtime = home.join("run");
        {
            use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&runtime)
                .and_then(|()| {
                    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700))
                })
                .map_err(|error| format!("{}: {error}", runtime.display()))?;
        }
        Ok(Self {
            dirs: Dirs {
                cache: home.join("cache"),
                config: home.join("config"),
                data: home.join("data"),
                remotes: home.join("remotes"),
                runtime,
                views_override: None,
            },
            reader: Arc::new(process_query_signing_key()),
        })
    }
}

fn process_query_signing_key() -> commonware_cryptography::ed25519::PrivateKey {
    use commonware_codec::DecodeExt as _;
    use rand::RngCore as _;
    let mut seed = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut seed);
    commonware_cryptography::ed25519::PrivateKey::decode(seed.as_slice())
        .expect("32 random bytes decode")
}

struct Nowhere;

impl Banners for Nowhere {
    fn post(&self, _: &Notice, _: Option<Click>) -> bool {
        false
    }

    fn withdraw(&self, _: &str, _: &str) {}
}

impl OsServices for Headless {
    fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    fn disk(&self) -> &dyn noded_client::fs::Disk {
        &noded_client::fs::Native
    }

    fn network_keys(&self, _: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>> {
        Box::pin(std::future::ready(Err(KeyRefusal::NoStore(
            "pushd holds no keys".into(),
        ))))
    }

    fn make_device_key(
        &self,
        _: &str,
        _: KeyKind,
    ) -> rt::Fut<'static, Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal>> {
        Box::pin(std::future::ready(Err(KeyRefusal::NoStore(
            "pushd holds no keys".into(),
        ))))
    }

    fn key_storage(&self, _: &str, _: KeyKind) -> Result<KeyStorage, KeyRefusal> {
        Err(KeyRefusal::NoStore("pushd holds no keys".into()))
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        None
    }

    fn reader(&self) -> Arc<dyn noded_client::Signer> {
        self.reader.clone()
    }

    fn banners(&self) -> &dyn Banners {
        &Nowhere
    }

    fn facts(&self) -> OsFacts {
        OsFacts {
            mac_modifiers: false,
            rss_unit: if cfg!(target_os = "macos") { 1 } else { 1024 },
            touch_first: false,
            os_edits_touched_text: false,
            device_label: "pushd",
            device_noun: "server",
            one_layout: true,
            floats: false,
            motion: ducktape_host::motion::IOS,
            os_asks_notices: false,
            feeds_follow_screen: false,
        }
    }

    fn limits(&self) -> Limits {
        Limits {
            loaders: 1,
            preload: Preload::Headless,
            snapshot_every: None,
            snapshot_to_disk: false,
        }
    }

    fn bundled_view(&self, _: &abi::BlobId) -> Option<Vec<u8>> {
        None
    }

    fn mint_invite(&self, _: MintInvite) -> Option<Answered> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_line_names_whose_notice_it_is_not_its_words() {
        let notice = Notice {
            title: "ada mentioned you".into(),
            body: "look at this".into(),
            tag: "chat/#general".into(),
            program: "chat".into(),
            link: "duck://testkit-0a1b2c3d/chat/general/7".into(),
            ..Notice::default()
        };
        let line = line("testkit", 2, &notice);
        assert!(!line.contains('\n'), "one line: {line}");
        let read: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            read,
            serde_json::json!({
                "channel": "log",
                "network": "testkit",
                "account": 2,
                "program": "chat",
                "kind": "notice",
                "tag": "chat/#general",
                "link": "duck://testkit-0a1b2c3d/chat/general/7",
            })
        );
    }

    #[test]
    fn the_config_lists_networks_the_door_and_the_credentials() {
        let config: Config = toml::from_str(
            r#"
            listen = "127.0.0.1:9201"

            [[networks]]
            name = "testkit"
            node_url = "http://127.0.0.1:8844"

            [apns]
            key_file = "/etc/pushd/AuthKey_ABC123.p8"
            key_id = "ABC123"
            team_id = "8464KRUNQG"
            topic = "industries.ducktape.mobile"
            "#,
        )
        .unwrap();
        assert_eq!(config.networks[0].name, "testkit");
        assert_eq!(config.listen.as_deref(), Some("127.0.0.1:9201"));
        let apns = config.apns.unwrap();
        assert_eq!(
            (apns.topic.as_str(), apns.endpoint),
            ("industries.ducktape.mobile", None)
        );
        assert!(config.fcm.is_none());
        assert!(is_single_path_segment("testkit") && is_single_path_segment("duck-pond_1.x"));
        assert!(
            !is_single_path_segment("..")
                && !is_single_path_segment("a/b")
                && !is_single_path_segment("")
        );
    }
}
