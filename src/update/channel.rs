//! The running app's half of the machine: one [`Updater`] on a thread of its own, started once this start is up.
//! It waits for whichever comes first of the person ([`Input`]), the end of its one [`Job`] and a check due; a choice
//! or a check due drops the job that runs. Nothing here flips: that is the next start's.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::pin::Pin;
use std::process::{Command as Process, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use ducktape_host::locale::{Phrase, Tongue, Words, phrase};
use ducktape_updater::layout::Channel;
use ducktape_updater::{
    Command, Event, Handover, Phase, Platform, Refusal as ManifestRefusal, RefusedRelease,
    RolledBack, Sha, SignedManifest, Take, TrustedKeys, UpdateBanner, VerifiedManifest, layout,
    step, verify_manifest,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{debug, info, warn};

use super::command::Asked;
use super::{Layout, TARGET, stage};
use crate::runtime::notify::{CenterHandle, HOST};

pub(super) const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
const READY: &str = "update/ready";
const INSTALLED: &str = "update/installed";

static DESK: Mutex<Desk> = Mutex::new(Desk {
    came_up: false,
    armed: None,
    inputs: None,
    standing: Standing::Off,
    restarting: false,
});
static MOVED: OnceLock<fn()> = OnceLock::new();

struct Desk {
    came_up: bool,
    armed: Option<Updater>,
    inputs: Option<UnboundedSender<Input>>,
    standing: Standing,
    restarting: bool,
}

#[derive(Debug, Clone)]
enum Standing {
    Off,
    Stopped { reason: &'static str },
    Elsewhere,
    Here(Box<Reading>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    Choose(Channel),
    Automate(bool),
    Update,
    Check,
    Received { sha: Sha, have: u64 },
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Reading {
    phase: Phase,
    channel: Channel,
    automatic: bool,
    banner: Option<UpdateBanner>,
    rolled_back: Option<RolledBack>,
    checked: Option<Checked>,
    received: Option<(Sha, u64)>,
    checking: bool,
    switching: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Checked {
    at: i64,
    answered: bool,
}

pub(super) fn arm(layout: Layout, phase: Phase) {
    let channel = read_channel(&layout);
    let keys = TrustedKeys::published();
    let mut updater = Updater::new(layout, phase, keys, channel, layout::BASE_URL);
    updater.published = true;
    updater.center = crate::runtime::notify::center().clone();
    updater.publish();
    let mut desk = lock(&DESK);
    desk.inputs = Some(updater.inputs.clone());
    desk.armed = Some(updater);
}

pub(super) fn read_channel(layout: &Layout) -> Channel {
    std::fs::read_to_string(layout.channel_path())
        .ok()
        .and_then(|name| Channel::of(name.trim()))
        .filter(|channel| Channel::ALL.contains(channel))
        .unwrap_or_default()
}

pub(super) fn keep_channel(layout: &Layout, channel: Channel) -> Result<(), super::Refusal> {
    super::persist(
        &layout.channel_path(),
        format!("{}\n", channel.name()).as_bytes(),
    )
}

pub(super) fn read_automatic(layout: &Layout) -> bool {
    !std::fs::read_to_string(layout.automatic_path()).is_ok_and(|said| said.trim() == "off")
}

pub(super) fn keep_automatic(layout: &Layout, automatic: bool) -> Result<(), super::Refusal> {
    let said = match automatic {
        true => "on\n",
        false => "off\n",
    };
    super::persist(&layout.automatic_path(), said.as_bytes())
}

pub(super) fn elsewhere() {
    lock(&DESK).standing = Standing::Elsewhere;
    moved();
}

pub(super) fn stopped(refusal: &super::Refusal) {
    warn!(target: TARGET, event = "app_update_refused", reason = refusal.reason, detail = %refusal.detail, "going on with the updater stopped");
    lock(&DESK).standing = Standing::Stopped {
        reason: refusal.reason,
    };
    moved();
}

#[cfg(test)]
pub(crate) fn elsewhere_for_test(elsewhere: bool) {
    lock(&DESK).standing = match elsewhere {
        true => Standing::Elsewhere,
        false => Standing::Off,
    };
}

pub(super) fn took_over(layout: Layout, phase: Phase) {
    arm(layout, phase);
    let came_up = lock(&DESK).came_up;
    if came_up {
        start_armed();
    }
}

pub(crate) fn on_moved(moved: fn()) {
    let _ = MOVED.set(moved);
}

pub(crate) fn came_up() {
    #[cfg(test)]
    CAME_UP_HERE.with(|count| count.set(count.get() + 1));
    lock(&DESK).came_up = true;
    start_armed();
}

fn start_armed() {
    let Some(updater) = lock(&DESK).armed.take() else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("updater".into())
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("the updater runtime")
                .block_on(updater.run());
        });
    if let Err(error) = spawned {
        stopped(&super::Refusal::new("no_thread", error.to_string()));
    }
}

pub(super) fn say(input: Input) {
    if let Some(inputs) = &lock(&DESK).inputs {
        let _ = inputs.send(input);
    }
}

pub(crate) fn choose(channel: Channel) {
    say(Input::Choose(channel));
}

pub(crate) fn automate(automatic: bool) {
    say(Input::Automate(automatic));
}

pub(crate) fn update_now() {
    say(Input::Update);
}

pub(crate) fn check_now() {
    say(Input::Check);
}

pub(crate) fn restart() -> Result<(), String> {
    let own = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut desk = lock(&DESK);
    let Standing::Here(_) = desk.standing else {
        return Err("the updater is off".into());
    };
    if desk.restarting {
        return Ok(());
    }
    let waiter = Process::new(own)
        .arg(RESTART_WAITER)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    match waiter {
        Ok(mut waiter) => {
            std::mem::forget(waiter.stdin.take());
            desk.restarting = true;
            info!(target: TARGET, event = "app_update_restart");
            Ok(())
        }
        Err(error) => {
            warn!(target: TARGET, event = "app_update_restart_failed", %error);
            Err(error.to_string())
        }
    }
}

pub(crate) const RESTART_WAITER: &str = "--restart-waiter";

pub(crate) fn restart_waiter() -> i32 {
    use std::io::Read as _;
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    let Some(layout) = Layout::host() else {
        warn!(target: TARGET, event = "app_update_restart_failed", reason = "layout_unresolvable");
        return 1;
    };
    if let Err(refusal) = super::await_install(&layout) {
        warn!(target: TARGET, event = "app_update_restart_failed", reason = refusal.reason, detail = %refusal.detail);
        return 1;
    }
    let relaunch: Vec<std::ffi::OsString> = Vec::new();
    if cfg!(target_os = "macos") {
        return match super::macos::open_new(&layout.installed_bundle(), &relaunch) {
            Ok(()) => {
                info!(target: TARGET, event = "app_update_restart_opened");
                0
            }
            Err(said) => {
                warn!(target: TARGET, event = "app_update_restart_failed", reason = "open_failed", said);
                1
            }
        };
    }
    info!(target: TARGET, event = "app_update_restart_exec", exe = %layout.app_exe().display());
    let error = Process::new(layout.app_exe())
        .args(&relaunch)
        .stdin(Stdio::null())
        .exec();
    warn!(target: TARGET, event = "app_update_restart_failed", reason = "exec_failed", %error);
    1
}

pub(super) fn client() -> reqwest::Client {
    reqwest::Client::builder().build().expect("the HTTP client")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Job {
    Fetch,
    Download { sha: Sha, size: u64, url: String },
    Verify(Sha),
    Qualify(Sha),
}

/// A job under way: dropped, it stops, unless it runs to its end.
struct Running {
    ended: Pin<Box<dyn Future<Output = Ended> + Send>>,
    runs_to_its_end: bool,
}

pub(super) enum Ended {
    Fetched(Option<Result<SignedManifest, ManifestRefusal>>),
    Answered(Event),
}

pub(super) enum Heard {
    Said(Input),
    Ended(Ended),
    Due,
}

pub(super) struct Updater {
    layout: Layout,
    phase: Phase,
    keys: TrustedKeys,
    channel: Channel,
    automatic: bool,
    asked: bool,
    switching: bool,
    base: String,
    banner: Option<UpdateBanner>,
    rolled_back: Option<RolledBack>,
    seen: BTreeMap<String, u64>,
    checked: Option<Checked>,
    received: Option<(Sha, u64)>,
    inputs: UnboundedSender<Input>,
    said: UnboundedReceiver<Input>,
    job: Option<Running>,
    published: bool,
    center: CenterHandle,
}

fn walked_before(layout: &Layout, keys: TrustedKeys) -> TrustedKeys {
    let Ok(text) = std::fs::read_to_string(layout.handovers_path()) else {
        return keys;
    };
    let walked = serde_json::from_str::<Vec<Handover>>(&text)
        .map_err(|error| error.to_string())
        .and_then(|handovers| {
            keys.walked(&handovers)
                .map_err(|refusal| refusal.to_string())
        });
    walked.unwrap_or_else(|error| {
        warn!(target: TARGET, event = "app_update_handovers_unreadable", error);
        keys
    })
}

impl Updater {
    pub(super) fn new(
        layout: Layout,
        phase: Phase,
        keys: TrustedKeys,
        channel: Channel,
        base: &str,
    ) -> Self {
        let seen = match std::fs::read_to_string(layout.seen_path()) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                warn!(target: TARGET, event = "app_update_seen_unreadable", %error);
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        let (inputs, said) = unbounded_channel();
        Updater {
            automatic: read_automatic(&layout),
            keys: walked_before(&layout, keys),
            layout,
            phase,
            channel,
            asked: false,
            switching: false,
            base: base.to_string(),
            banner: None,
            rolled_back: None,
            seen,
            checked: None,
            received: None,
            inputs,
            said,
            job: None,
            published: false,
            center: CenterHandle::default(),
        }
    }

    async fn run(mut self) {
        let client = client();
        self.start();
        let mut due = tokio::time::interval(CHECK_INTERVAL);
        due.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let heard = tokio::select! {
                heard = self.next() => heard,
                _ = due.tick() => Heard::Due,
            };
            self.hear(&client, heard).await;
        }
    }

    pub(super) async fn through(&mut self, client: &reqwest::Client, heard: Heard) {
        self.hear(client, heard).await;
        while self.job.is_some() {
            let heard = self.next().await;
            self.hear(client, heard).await;
        }
    }

    pub(super) async fn do_what_a_shell_asked(
        &mut self,
        client: &reqwest::Client,
        asked: Asked,
    ) -> Result<(), super::Refusal> {
        let only_a_start_settles_it = match self.phase {
            Phase::Swapping(_) | Phase::PendingHealthy(_) | Phase::RolledBack(_) => true,
            Phase::Idle(_) | Phase::Downloading(_) | Phase::Staged(_) => false,
        };
        if only_a_start_settles_it {
            return Err(super::Refusal::new(
                "start_due",
                "the last update is not settled before Ducktape starts: open it, then ask again",
            ));
        }
        for press in asked.presses_that_waste_no_download() {
            self.through(client, Heard::Said(press)).await;
        }
        Ok(())
    }

    pub(super) fn answered_and_refused_nothing(&self) -> bool {
        let answered = self.checked.is_none_or(|checked| checked.answered);
        let refused_nothing = match &self.banner {
            None
            | Some(
                UpdateBanner::UpToDate
                | UpdateBanner::Available { .. }
                | UpdateBanner::Ready { .. }
                | UpdateBanner::Refused(ManifestRefusal::SequenceNotNewer),
            ) => true,
            Some(
                UpdateBanner::Refused(_)
                | UpdateBanner::DownloadFailed { .. }
                | UpdateBanner::VerifyRefused { .. }
                | UpdateBanner::ReleaseRefused(_)
                | UpdateBanner::NotSaved { .. },
            ) => false,
        };
        answered && refused_nothing
    }

    pub(super) fn knows_of_no_check(&self) -> bool {
        let refused_nothing_before =
            matches!(&self.phase, Phase::Idle(idle) if idle.refused.is_none());
        refused_nothing_before && self.checked.is_none() && self.banner.is_none()
    }

    pub(super) fn shown(&self) -> Shown {
        Shown::of(&self.reading(), Tongue::English)
    }

    async fn next(&mut self) -> Heard {
        let job = &mut self.job;
        let ended = async {
            match job {
                Some(running) => running.ended.as_mut().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            Some(input) = self.said.recv() => Heard::Said(input),
            ended = ended => Heard::Ended(ended),
        }
    }

    async fn hear(&mut self, client: &reqwest::Client, heard: Heard) {
        match heard {
            Heard::Due | Heard::Said(Input::Check) => self.check(client).await,
            Heard::Said(Input::Update) => {
                info!(target: TARGET, event = "app_update_asked");
                self.asked = true;
                self.check(client).await;
            }
            Heard::Said(Input::Choose(channel)) => self.choose(client, channel).await,
            Heard::Said(Input::Automate(automatic)) => self.automate(client, automatic).await,
            Heard::Said(Input::Received { sha, have }) => {
                self.received = Some((sha, have));
                self.publish();
            }
            Heard::Ended(ended) => {
                self.job = None;
                let event = match ended {
                    Ended::Answered(event) => Some(event),
                    Ended::Fetched(file) => self.fetched(file),
                };
                let job = event.and_then(|event| self.apply(event));
                self.begin(client, job);
            }
        }
    }

    pub(super) fn start(&mut self) {
        let was_pending = matches!(self.phase, Phase::PendingHealthy(_));
        self.apply(Event::CameUp);
        let settled = was_pending && matches!(self.phase, Phase::Idle(_));
        if settled {
            info!(target: TARGET, event = "app_update_settled", release = %self.phase.current(), pinned_sequence = self.phase.pinned_sequence());
        }
        if let Phase::RolledBack(rolled_back) = &self.phase {
            warn!(target: TARGET, event = "app_update_rolled_back", failed = %rolled_back.failed, current = %rolled_back.current, reason = %rolled_back.reason);
            self.rolled_back = Some(rolled_back.clone());
            self.apply(Event::DismissRollbackNotice);
        }
        match self.phase {
            _ if settled => self.notice(Said::Installed(&super::version())),
            Phase::Staged(_) => {}
            _ => self.notice(Said::Withdrawn),
        }
        self.publish();
    }

    async fn choose(&mut self, client: &reqwest::Client, channel: Channel) {
        if channel == self.channel {
            return;
        }
        if let Err(refusal) = keep_channel(&self.layout, channel) {
            self.not_saved(&refusal);
            self.publish();
            return;
        }
        info!(target: TARGET, event = "app_update_channel", channel = channel.name());
        self.channel = channel;
        self.asked = false;
        self.switching = true;
        self.banner = None;
        self.checked = None;
        self.publish();
        self.stop().await;
        self.apply(Event::ChannelChanged);
        self.check(client).await;
    }

    async fn automate(&mut self, client: &reqwest::Client, automatic: bool) {
        if let Err(refusal) = keep_automatic(&self.layout, automatic) {
            self.not_saved(&refusal);
            self.publish();
            return;
        }
        info!(target: TARGET, event = "app_update_automatic", automatic);
        self.automatic = automatic;
        self.publish();
        self.stop().await;
        if !automatic {
            self.apply(Event::AutomaticOff);
        }
        self.check(client).await;
    }

    async fn check(&mut self, client: &reqwest::Client) {
        self.stop().await;
        if let Phase::Downloading(downloading) = &self.phase {
            let asked_here = downloading.asked && downloading.channel == self.channel.name();
            self.asked |= asked_here;
        }
        let job = self.apply(Event::Tick);
        self.begin(client, job);
    }

    async fn stop(&mut self) {
        let stopped = self.job.take();
        if let Some(running) = stopped.filter(|running| running.runs_to_its_end) {
            running.ended.await;
        }
    }

    fn begin(&mut self, client: &reqwest::Client, job: Option<Job>) {
        self.job = job.map(|job| self.running(client.clone(), job));
        self.publish();
    }

    fn running(&self, client: reqwest::Client, job: Job) -> Running {
        let layout = self.layout.clone();
        match job {
            Job::Fetch => {
                let (base, channel) = (self.base.clone(), self.channel);
                Running {
                    ended: Box::pin(
                        async move { Ended::Fetched(fetch(&client, &base, channel).await) },
                    ),
                    runs_to_its_end: false,
                }
            }
            Job::Download { sha, size, url } => {
                let received = tell_received(self.inputs.clone(), sha, size);
                Running {
                    ended: Box::pin(async move {
                        let landed = download(&client, &url, &layout, sha, size, received).await;
                        Ended::Answered(match landed {
                            Ok(()) => Event::DownloadFinished { sha },
                            Err(reason) => Event::DownloadFailed { sha, reason },
                        })
                    }),
                    runs_to_its_end: false,
                }
            }
            Job::Verify(sha) => {
                let verified = tokio::task::spawn_blocking(move || verify(&layout, sha));
                Running {
                    ended: Box::pin(async move {
                        Ended::Answered(verified.await.unwrap_or_else(|_| Event::VerifyRefused {
                            sha,
                            reason: "verify_failed".into(),
                        }))
                    }),
                    runs_to_its_end: true,
                }
            }
            Job::Qualify(sha) => Running {
                ended: Box::pin(async move { Ended::Answered(stage::qualify(&layout, sha).await) }),
                runs_to_its_end: false,
            },
        }
    }

    fn fetched(&mut self, file: Option<Result<SignedManifest, ManifestRefusal>>) -> Option<Event> {
        self.switching = false;
        let answered = file.is_some();
        let is_news = self.checked.is_none_or(|last| last.answered != answered);
        if is_news {
            info!(target: TARGET, event = "app_update_checked", channel = self.channel.name(), answered);
        }
        self.checked = Some(Checked {
            at: crate::runtime::notify::wall(),
            answered,
        });
        let answer = file?;
        let asked = std::mem::take(&mut self.asked);
        let result = answer.and_then(|signed| self.judged(&signed));
        let take = match (asked, self.automatic) {
            (true, _) => Take::Asked,
            (false, true) => Take::Automatic,
            (false, false) => Take::Nothing,
        };
        Some(Event::ManifestFetched { result, take })
    }

    fn judged(&mut self, signed: &SignedManifest) -> Result<VerifiedManifest, ManifestRefusal> {
        let walked = self.keys.walked(&signed.handovers)?;
        if walked != self.keys {
            info!(target: TARGET, event = "app_update_keys_walked", handovers = walked.handovers().len(), newest = %walked.newest());
            self.keys = walked;
            let text = serde_json::to_string_pretty(self.keys.handovers())
                .expect("the handovers serialize");
            self.keep(&self.layout.handovers_path(), &text);
        }
        let verified = verify_manifest(signed, self.channel.name(), &self.keys)?;
        self.against_seen(verified)
    }

    fn keep(&self, path: &std::path::Path, text: &str) {
        if let Err(refusal) = super::persist(path, text.as_bytes()) {
            warn!(target: TARGET, event = "app_update_persist_failed", reason = refusal.reason, detail = %refusal.detail);
        }
    }

    pub(super) fn apply(&mut self, event: Event) -> Option<Job> {
        let was_staged = matches!(self.phase, Phase::Staged(_));
        let (_, commands) = step(self.phase.clone(), event);
        let job = self.perform(commands);
        let withdrawn = was_staged && !matches!(self.phase, Phase::Staged(_));
        if withdrawn {
            self.notice(Said::Withdrawn);
        }
        job
    }

    fn perform(&mut self, commands: Vec<Command>) -> Option<Job> {
        let mut job = None;
        for command in commands {
            match command {
                Command::Persist(written) => {
                    if let Err(refusal) = super::persist_phase(&self.layout, &written) {
                        self.not_saved(&refusal);
                        return None;
                    }
                    self.phase = written;
                    self.banner
                        .take_if(|said| matches!(said, UpdateBanner::NotSaved { .. }));
                }
                Command::Fetch => job = Some(Job::Fetch),
                Command::Download { sha, size, url } => {
                    let url = url.unwrap_or_else(|| {
                        layout::archive_url(&self.base, &sha, &Platform::HOST.key())
                    });
                    job = Some(Job::Download { sha, size, url });
                }
                Command::Verify(sha) => job = Some(Job::Verify(sha)),
                Command::Qualify(sha) => job = Some(Job::Qualify(sha)),
                Command::Banner(banner) => {
                    let is_news = self.banner.as_ref() != Some(&banner);
                    if is_news {
                        note_banner(&banner);
                    }
                    if let UpdateBanner::Ready { display, .. } = &banner {
                        self.notice(Said::Ready(display));
                    }
                    self.banner = Some(banner);
                }
                Command::Gc { keep } => super::collect(&self.layout, &keep),
                command @ (Command::ResolveSwap { .. }
                | Command::Flip { .. }
                | Command::Exec(_)) => {
                    warn!(target: TARGET, event = "app_update_ignored", ?command, "a boot step's command");
                }
            }
        }
        job
    }

    fn not_saved(&mut self, refusal: &super::Refusal) {
        warn!(target: TARGET, event = "app_update_persist_failed", reason = refusal.reason, detail = %refusal.detail);
        self.apply(Event::NotSaved {
            reason: refusal.reason.into(),
        });
    }

    fn notice(&self, said: Said) {
        #[cfg(test)]
        NOTICED_HERE.with(|noticed| {
            noticed.borrow_mut().push(match said {
                Said::Ready(display) => format!("ready {display}"),
                Said::Installed(version) => format!("installed {version}"),
                Said::Withdrawn => "withdrawn".into(),
            });
        });
        let (tag, title, body) = match said {
            Said::Ready(display) => (
                READY,
                phrase(
                    format!("Ducktape {display} is ready."),
                    format!("Ducktape {display} 준비가 끝났습니다."),
                ),
                phrase("Restart to update.", "다시 시작하면 업데이트됩니다."),
            ),
            Said::Installed(version) => {
                self.withdraw();
                (
                    INSTALLED,
                    phrase(
                        format!("Ducktape {version} is installed."),
                        format!("Ducktape {version}을(를) 설치했습니다."),
                    ),
                    phrase("It runs from now on.", "이제부터 이 버전으로 실행됩니다."),
                )
            }
            Said::Withdrawn => return self.withdraw(),
        };
        let wall = crate::runtime::notify::wall();
        (self.center.lock()).post_host(title.clone(), body.clone(), tag, wall);
        if self.published {
            raise(tag, &title, &body);
            moved();
        }
    }

    fn withdraw(&self) {
        self.center.lock().withdraw_host(READY);
        if self.published {
            crate::os::withdraw_host();
            debug!(target: TARGET, event = "app_update_notice_withdrawn");
            moved();
        }
    }

    fn against_seen(
        &mut self,
        verified: VerifiedManifest,
    ) -> Result<VerifiedManifest, ManifestRefusal> {
        let (channel, sequence) = (self.channel.name(), verified.manifest.sequence);
        let seen = self.seen.get(channel).copied().unwrap_or(0);
        if sequence < seen {
            return Err(ManifestRefusal::SequenceReplayed);
        }
        if sequence > seen {
            self.seen.insert(channel.to_string(), sequence);
            let text = serde_json::to_string_pretty(&self.seen).expect("the marks serialize");
            self.keep(&self.layout.seen_path(), &text);
        }
        Ok(verified)
    }

    fn reading(&self) -> Reading {
        Reading {
            phase: self.phase.clone(),
            channel: self.channel,
            automatic: self.automatic,
            banner: self.banner.clone(),
            rolled_back: self.rolled_back.clone(),
            checked: self.checked,
            received: self.received,
            checking: self.job.is_some(),
            switching: self.switching,
        }
    }

    fn publish(&self) {
        if self.published {
            lock(&DESK).standing = Standing::Here(Box::new(self.reading()));
            moved();
        }
    }
}

#[cfg(test)]
impl Updater {
    pub(super) fn phase(&self) -> &Phase {
        &self.phase
    }

    #[cfg(target_os = "linux")]
    pub(super) fn with_center(mut self, center: CenterHandle) -> Self {
        self.center = center;
        self
    }

    #[cfg(target_os = "linux")]
    pub(super) fn inputs(&self) -> UnboundedSender<Input> {
        self.inputs.clone()
    }
}

fn moved() {
    if let Some(moved) = MOVED.get() {
        moved();
    }
}

#[derive(Clone, Copy)]
enum Said<'a> {
    Ready(&'a str),
    Installed(&'a str),
    Withdrawn,
}

fn raise(tag: &str, title: &Phrase, body: &Phrase) {
    let t = crate::os::tongue();
    let notice = crate::runtime::notify::Notice {
        title: title.of(t).to_string(),
        body: body.of(t).to_string(),
        tag: format!("{HOST}/{tag}"),
        ..Default::default()
    };
    crate::os::post_host(notice);
}

pub(super) async fn fetch(
    client: &reqwest::Client,
    base: &str,
    channel: Channel,
) -> Option<Result<SignedManifest, ManifestRefusal>> {
    let file = match get_whole(client, &format!("{base}{}", channel.file())).await {
        Ok(file) => file,
        Err(error) => {
            debug!(target: TARGET, event = "app_update_manifest_unavailable", %error);
            return None;
        }
    };
    Some(SignedManifest::from_file(&file))
}

async fn get_whole(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.to_string())?;
    let bytes = response.bytes().await.map_err(|error| error.to_string())?;
    Ok(bytes.to_vec())
}

pub(super) async fn download(
    client: &reqwest::Client,
    url: &str,
    layout: &Layout,
    sha: Sha,
    size: u64,
    mut received: impl FnMut(u64),
) -> Result<(), String> {
    use sha2::Digest as _;
    let path = layout.partial_path(sha);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| "io")?;
    }
    super::refuse_symlink(&path).map_err(|refusal| refusal.reason)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&path)
        .map_err(|_| "io")?;
    let mut have = file.metadata().map_err(|_| "io")?.len();
    if have > size {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err("partial_overlong".into());
    }
    let mut hasher = sha2::Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|_| "io")?;
    received(have);
    if have < size {
        let mut request = client.get(url);
        if have > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let mut response = request.send().await.map_err(|_| "unreachable")?;
        match response.status().as_u16() {
            206 if have > 0 => {}
            200 => {
                file.set_len(0).map_err(|_| "io")?;
                hasher = sha2::Sha256::new();
                have = 0;
                received(have);
            }
            status => return Err(format!("http_{status}")),
        }
        debug!(target: TARGET, event = "app_update_download", %sha, have, size);
        while let Some(chunk) = response.chunk().await.map_err(|_| "read_failed")? {
            have += chunk.len() as u64;
            if have > size {
                drop(file);
                let _ = std::fs::remove_file(&path);
                return Err("overlong".into());
            }
            file.write_all(&chunk).map_err(|_| "io")?;
            hasher.update(&chunk);
            received(have);
        }
        if have < size {
            return Err("short_file".into());
        }
    }
    file.sync_all().map_err(|_| "io")?;
    drop(file);
    if Sha::from_bytes(hasher.finalize().into()) != sha {
        let _ = std::fs::remove_file(&path);
        warn!(target: TARGET, event = "app_update_refused", stage = "download", %sha, reason = "sha256_mismatch");
        return Err("sha256_mismatch".into());
    }
    info!(target: TARGET, event = "app_update_downloaded", %sha, size);
    Ok(())
}

fn tell_received(
    inputs: UnboundedSender<Input>,
    sha: Sha,
    size: u64,
) -> impl FnMut(u64) + Send + 'static {
    let mut told = None;
    move |have| {
        let percent = have.saturating_mul(100) / size.max(1);
        if told.replace(percent) != Some(percent) {
            let _ = inputs.send(Input::Received { sha, have });
        }
    }
}

pub(super) fn verify(layout: &Layout, sha: Sha) -> Event {
    let release_dir = layout.release_dir(sha);
    let staged = stage::stage(&layout.partial_path(sha), sha, &release_dir).and_then(|()| {
        match cfg!(target_os = "macos") {
            true => super::macos::record_executable(layout, sha)
                .map_err(|refusal| refusal.reason.to_string()),
            false => Ok(()),
        }
    });
    match staged {
        Ok(()) => {
            info!(target: TARGET, event = "app_update_verified", %sha);
            Event::Verified(sha)
        }
        Err(reason) => {
            let _ = super::remove_leftover(&release_dir);
            if reason == "sha256_mismatch" {
                let _ = std::fs::remove_file(layout.partial_path(sha));
            }
            Event::VerifyRefused { sha, reason }
        }
    }
}

pub(super) fn note_banner(banner: &UpdateBanner) {
    match banner {
        UpdateBanner::Ready {
            staged,
            display: release,
        } => {
            info!(target: TARGET, event = "app_update_staged", %staged, %release)
        }
        UpdateBanner::Available {
            offered,
            display: release,
            ..
        } => info!(target: TARGET, event = "app_update_available", %offered, %release),
        UpdateBanner::UpToDate => info!(target: TARGET, event = "app_update_up_to_date"),
        UpdateBanner::Refused(ManifestRefusal::SequenceNotNewer) => {
            info!(target: TARGET, event = "app_update_behind")
        }
        UpdateBanner::Refused(refusal) => {
            warn!(target: TARGET, event = "app_update_refused", reason = %refusal)
        }
        UpdateBanner::DownloadFailed { target, reason } => {
            warn!(target: TARGET, event = "app_update_refused", stage = "download", sha = %target, %reason)
        }
        UpdateBanner::VerifyRefused { target, reason } => {
            warn!(target: TARGET, event = "app_update_refused", stage = "verify", sha = %target, %reason)
        }
        UpdateBanner::ReleaseRefused(refused) => {
            warn!(target: TARGET, event = "app_update_refused", stage = "release", sha = %refused.release, reason = %refused.reason)
        }
        UpdateBanner::NotSaved { reason } => {
            warn!(target: TARGET, event = "app_update_not_saved", %reason)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Updates {
    Off,
    Stopped(Words),
    Elsewhere,
    Here(Shown),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) channel: Channel,
    pub(crate) automatic: bool,
    pub(crate) status: Words,
    pub(crate) download_size: Option<String>,
    pub(crate) restart: bool,
    pub(crate) update_now: bool,
    pub(crate) checked: Option<Words>,
    pub(crate) checking: bool,
    pub(crate) switching: bool,
    pub(crate) progress: Option<Progress>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Progress {
    pub(crate) have: u64,
    pub(crate) size: u64,
    pub(crate) said: Words,
}

#[cfg(test)]
thread_local! {
    static CAME_UP_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static NOTICED_HERE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) fn noticed_here() -> Vec<String> {
    NOTICED_HERE.with(|noticed| std::mem::take(&mut *noticed.borrow_mut()))
}

#[cfg(test)]
pub(crate) fn came_up_here() -> usize {
    CAME_UP_HERE.with(std::cell::Cell::get)
}

pub(crate) fn updates(t: Tongue) -> Updates {
    match &lock(&DESK).standing {
        Standing::Off => Updates::Off,
        Standing::Stopped { reason } => Updates::Stopped(stopped_words(reason, t)),
        Standing::Elsewhere => Updates::Elsewhere,
        Standing::Here(reading) => Updates::Here(Shown::of(reading, t)),
    }
}

fn stopped_words(reason: &str, t: Tongue) -> Words {
    match reason {
        "install_root_not_writable" => t.says(
            "Updates are stopped: this account cannot write to the folder Ducktape is in. Move Ducktape to a folder of yours, such as Applications in your home folder, and open it from there",
            "업데이트가 멈춰 있습니다. 이 계정은 Ducktape가 있는 폴더에 쓸 수 없습니다. 홈 폴더의 응용 프로그램처럼 쓸 수 있는 폴더로 옮겨 거기서 여십시오",
        ),
        "another_release_installed" => t.says(
            "Another version was installed while this one ran: open Ducktape again to use it",
            "실행하는 동안 다른 버전이 설치됐습니다. Ducktape를 다시 열면 그 버전이 됩니다",
        ),
        reason => t.says(
            format!("Updates are stopped until Ducktape is opened again ({reason})"),
            format!("Ducktape를 다시 열 때까지 업데이트가 멈춰 있습니다({reason})"),
        ),
    }
}

impl Shown {
    fn of(reading: &Reading, t: Tongue) -> Shown {
        let automatic = reading.automatic;
        let restart = match &reading.phase {
            Phase::Staged(staged) => automatic || staged.asked,
            _ => false,
        };
        let update_now = match (&reading.phase, &reading.banner) {
            (Phase::Idle(_), Some(UpdateBanner::Available { .. })) => !automatic,
            (Phase::Idle(_), Some(UpdateBanner::ReleaseRefused(_))) => true,
            (Phase::Idle(idle), None) => idle.refused.is_some(),
            _ => false,
        };
        Shown {
            channel: reading.channel,
            automatic,
            status: status(reading, t),
            download_size: download_size(reading),
            restart,
            update_now,
            checked: last_check(reading, t),
            checking: reading.checking,
            switching: reading.switching,
            progress: progress(reading, t),
        }
    }
}

fn download_size(reading: &Reading) -> Option<String> {
    let size = match (&reading.phase, &reading.banner) {
        (Phase::Downloading(downloading), _) => downloading.size,
        (Phase::Idle(_), Some(UpdateBanner::Available { size, .. })) => *size,
        _ => return None,
    };
    Some(bytes(size))
}

fn progress(reading: &Reading, t: Tongue) -> Option<Progress> {
    let Phase::Downloading(downloading) = &reading.phase else {
        return None;
    };
    if !reading.checking {
        return None;
    }
    let size = downloading.size;
    let have = reading
        .received
        .filter(|(sha, _)| *sha == downloading.target)
        .map_or(0, |(_, have)| have.min(size));
    Some(Progress {
        have,
        size,
        said: t.says(
            format!("{} of {}", bytes(have), bytes(size)),
            format!("{} 중 {}", bytes(size), bytes(have)),
        ),
    })
}

fn bytes(size: u64) -> String {
    let units = [(1_000_000_000, "GB"), (1_000_000, "MB"), (1_000, "kB")];
    for (unit_bytes, unit) in units {
        if size >= unit_bytes {
            return format!("{:.1} {unit}", size as f64 / unit_bytes as f64);
        }
    }
    format!("{size} bytes")
}

fn title(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "Stable",
        Channel::Development => "Development",
    }
}

fn title_in(channel: Channel, t: Tongue) -> Words {
    match channel {
        Channel::Stable => t.says(title(channel), "안정"),
        Channel::Development => t.says(title(channel), "개발"),
    }
}

fn refused_words(refused: &RefusedRelease, t: Tongue) -> Words {
    let RefusedRelease {
        display, reason, ..
    } = refused;
    t.says(
        format!("{display} was not installed ({reason}): this one keeps running"),
        format!("{display}을(를) 설치하지 못했습니다({reason}). 지금 버전이 계속 돌아갑니다"),
    )
}

fn status(reading: &Reading, t: Tongue) -> Words {
    if let Some(UpdateBanner::NotSaved { reason }) = &reading.banner {
        return t.says(
            format!("The update could not be saved ({reason}): this version keeps running"),
            format!("업데이트를 저장하지 못했습니다({reason}). 지금 버전이 계속 돌아갑니다"),
        );
    }
    match &reading.phase {
        Phase::Staged(staged) => {
            return t.says(
                format!(
                    "{} is ready: it takes over at the next start",
                    staged.display
                ),
                format!(
                    "{}이(가) 준비됐습니다. 다음에 시작할 때 바뀝니다",
                    staged.display
                ),
            );
        }
        Phase::Downloading(downloading) => {
            let display = &downloading.display;
            return match reading.checking {
                true => t.says(
                    format!("Downloading {display}"),
                    format!("{display} 내려받는 중"),
                ),
                false => t.says(
                    format!("{display} came down in part: the next check goes on with it"),
                    format!("{display}을(를) 받다가 멈췄습니다. 다음에 확인할 때 이어서 받습니다"),
                ),
            };
        }
        _ => {}
    }
    if let Some(rolled_back) = &reading.rolled_back {
        let failed = match rolled_back.display.is_empty() {
            true => rolled_back.failed.short(),
            false => rolled_back.display.clone(),
        };
        return t.says(
            format!("Went back from {failed}: it never came up"),
            format!("{failed}에서 되돌렸습니다. 끝내 시작되지 않았습니다"),
        );
    }
    if reading.switching {
        return t.says(
            format!("Checking {}", title(reading.channel)),
            format!("{} 확인하는 중", title_in(reading.channel, t)),
        );
    }
    let refused = match (&reading.banner, &reading.phase) {
        (Some(UpdateBanner::ReleaseRefused(refused)), _) => Some(refused),
        (None, Phase::Idle(idle)) => idle.refused.as_ref(),
        _ => None,
    };
    if let Some(refused) = refused {
        return refused_words(refused, t);
    }
    match &reading.banner {
        None | Some(UpdateBanner::NotSaved { .. } | UpdateBanner::ReleaseRefused(_)) => {
            t.says("Not checked yet", "아직 확인하지 않았습니다")
        }
        Some(UpdateBanner::UpToDate | UpdateBanner::Ready { .. }) => {
            t.says("Up to date", "최신 버전입니다")
        }
        Some(UpdateBanner::Available { display, .. }) => t.says(
            format!("{display} is available: it is not installed"),
            format!("{display}을(를) 받을 수 있습니다. 아직 설치하지 않았습니다"),
        ),
        Some(UpdateBanner::Refused(ManifestRefusal::SequenceNotNewer)) => t.says(
            format!(
                "{} has nothing newer than this version yet: this one stays until it does",
                title(reading.channel)
            ),
            format!(
                "{} 채널에 아직 이 버전보다 새 것이 없습니다. 나올 때까지 이 버전을 씁니다",
                title_in(reading.channel, t)
            ),
        ),
        Some(UpdateBanner::Refused(refusal)) => t.says(
            format!("Last check refused: {refusal}"),
            format!("마지막 확인이 거절됐습니다: {refusal}"),
        ),
        Some(UpdateBanner::DownloadFailed { reason, .. }) => t.says(
            format!("Download failed: {reason}"),
            format!("내려받지 못했습니다: {reason}"),
        ),
        Some(UpdateBanner::VerifyRefused { reason, .. }) => t.says(
            format!("Verification refused: {reason}"),
            format!("검증이 거절됐습니다: {reason}"),
        ),
    }
}

fn last_check(reading: &Reading, t: Tongue) -> Option<Words> {
    let taking = matches!(reading.phase, Phase::Downloading(_)) && reading.checking;
    if taking {
        return None;
    }
    let Checked { at, answered } = reading.checked?;
    Some(match answered {
        true => t.says(
            format!("checked at {}", clock(at)),
            format!("{}에 확인함", clock(at)),
        ),
        false => t.says(
            format!("{} did not answer at {}", title(reading.channel), clock(at)),
            format!(
                "{}이(가) {}에 응답하지 않음",
                title_in(reading.channel, t),
                clock(at)
            ),
        ),
    })
}

pub(super) fn clock(wall: i64) -> String {
    let local = (wall + crate::runtime::local_offset(wall)).rem_euclid(86_400);
    format!("{:02}:{:02}", local / 3_600, local / 60 % 60)
}

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;
