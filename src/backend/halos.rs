//! This computer's halo of each network the app is in, run inside the app through halo-node's one
//! entrance on a thread of its own, on the workspace `halos/<network>-<founded>` under the ducktape
//! home; each step told to everyone hearing it, and the lines halo-node writes kept in the halos' own log
//! (`halo_log`).
use std::collections::BTreeMap;
use std::io;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};

use super::halo_log::Kept;
use ducktape_host::backend::app_log::ShellLines;
use ducktape_host::contract::{
    HaloAsked, HaloEnd, HaloLine, HaloLog, HaloServing, HaloStop, HaloTold, Halos, Vouch,
};
use ducktape_host::locale::{Phrase, phrase};
use ducktape_host::teardown::Why;
use futures::channel::mpsc::UnboundedSender;
use futures::channel::oneshot;
use halo_node::Reach;
use halo_node::process::{self, Bootstrap, Ended, RunBy};
use node_home::{Holder, Place, Settings, Workspace};
use node_seal::reach::Proof;
use tokio::sync::watch;
use tracing::field::{Field, Visit};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

const HALO_NODE: &str = "halo_node";

pub(crate) struct Runs {
    folders: Mutex<BTreeMap<PathBuf, Folder>>,
    gone: Condvar,
}

#[derive(Default)]
struct Folder {
    hearing: Vec<UnboundedSender<HaloTold>>,
    run: Option<Running>,
}

#[derive(Default)]
struct Running {
    stop: Option<oneshot::Sender<()>>,
    ended: Option<HaloEnd>,
    serving: Option<HaloServing>,
    reaches: watch::Sender<Option<bool>>,
}

impl Running {
    fn stands(&self) -> impl Iterator<Item = HaloTold> {
        let serving = self.serving.clone().map(HaloTold::Serving);
        let reaches = *self.reaches.borrow();
        serving.into_iter().chain(reaches.map(HaloTold::Reaches))
    }
}

/// The HTTP door of a halo that runs here. The halo answers there by asking its network, so while it has no link to it,
/// it holds what it was asked until it has one.
pub(crate) struct Door {
    pub(crate) http: String,
    reaches: watch::Receiver<Option<bool>>,
}

impl Door {
    /// What `asked` of the door comes to, or why nobody answers it: the halo says that it is away from its network, or
    /// its run ends.
    pub(crate) async fn answered<T>(&self, asked: impl Future<Output = T>) -> Result<T, Why> {
        let mut reaches = self.reaches.clone();
        let says_it_is_away = async {
            let away = reaches.wait_for(|reaches| *reaches == Some(false)).await;
            away.is_ok()
        };
        tokio::select! {
            biased;
            answered = asked => Ok(answered),
            away = says_it_is_away => Err(match away {
                true => Why::HaloAway,
                false => Why::HaloOff,
            }),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Running,
    Fresh,
}

pub(crate) static RUNS: Runs = Runs {
    folders: Mutex::new(BTreeMap::new()),
    gone: Condvar::new(),
};

pub(crate) fn here() -> Option<&'static dyn Halos> {
    Some(&RUNS)
}

pub(crate) fn folder_of(network: &str, founded: u64) -> Result<PathBuf, String> {
    let home = ducktape_home::root().map_err(said)?;
    Ok(ducktape_home::halo_workspace(&home, network, founded))
}

static LOG: OnceLock<Result<Arc<Kept>, Phrase>> = OnceLock::new();

/// The lines halo-node writes, kept from now on in the halos' own log; `None` where it can't be
/// opened, and `app.log` then holds them.
pub(crate) fn own_lines() -> Option<ShellLines> {
    let opened = LOG.get_or_init(|| {
        let files = super::app_dirs::halo_log_files().map_err(super::no_home)?;
        Kept::open(&files).map(Arc::new).map_err(|error| {
            phrase(
                format!(
                    "{error}. Until Ducktape is opened again, the halo's lines go to the app's log. Settings, About shows where that is."
                ),
                format!(
                    "{error}. Ducktape를 다시 열 때까지 halo의 기록은 앱 로그에 남습니다. 앱 로그가 있는 곳은 설정의 정보에 나옵니다."
                ),
            )
        })
    });
    let log = opened.as_ref().ok()?.clone();
    Some(ShellLines {
        takes: |line| of_halo_node(line.module_path()),
        keeps: Box::new(Lines(log)),
    })
}

impl Halos for Runs {
    fn log(&self) -> Result<Arc<dyn HaloLog>, Phrase> {
        match LOG.get() {
            Some(Ok(log)) => Ok(log.clone()),
            Some(Err(why)) => Err(why.clone()),
            None => Err(phrase(
                "This run of the app keeps no log.",
                "이번에 켠 앱은 로그를 남기지 않습니다.",
            )),
        }
    }

    fn serving(&self, network: &str, founded: u64) -> Option<HaloServing> {
        self.served_at(&folder_of(network, founded).ok()?)
    }

    fn joined(&self, network: &str, founded: u64) -> bool {
        folder_of(network, founded).is_ok_and(|folder| joined_in(&folder))
    }

    fn start(&self, asked: HaloAsked, vouch: Vouch, told: UnboundedSender<HaloTold>) {
        let folder = match folder_of(&asked.network, asked.founded) {
            Ok(folder) => folder,
            Err(said) => return tell_end(&told, unstarted(said)),
        };
        let (stop, stopped) = oneshot::channel();
        if self.hear(&folder, told, stop) == Heard::Running {
            return;
        }
        let running = {
            let folder = folder.clone();
            std::thread::Builder::new()
                .name(format!("halo {}", asked.network))
                .spawn(move || RUNS.ran(&asked, folder, vouch, stopped))
        };
        if let Err(error) = running {
            self.finished(&folder, |_| unstarted(said(error)));
        }
    }

    fn stop(&self, asked: &HaloAsked, end: HaloEnd) {
        if let Ok(folder) = folder_of(&asked.network, asked.founded) {
            self.ended(&mut self.folders(), &folder, end);
        }
    }

    fn leave(&self, asked: &HaloAsked, told: &UnboundedSender<HaloTold>) {
        if let Ok(folder) = folder_of(&asked.network, asked.founded) {
            self.left(&folder, told);
        }
    }
}

impl Runs {
    pub(crate) fn stopped(&self, folder: &Path) {
        let mut folders = self.folders();
        self.ended(&mut folders, folder, HaloEnd::Asked);
        while folders.get(folder).is_some_and(|it| it.run.is_some()) {
            folders = self
                .gone
                .wait(folders)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn folders(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Folder>> {
        self.folders
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn served_at(&self, folder: &Path) -> Option<HaloServing> {
        let folders = self.folders();
        let running = folders.get(folder)?.run.as_ref()?;
        running.serving.clone()
    }

    /// The door of the halo that serves in `folder`.
    pub(crate) fn door_of(&self, folder: &Path) -> Option<Door> {
        let folders = self.folders();
        let running = folders.get(folder)?.run.as_ref()?;
        Some(Door {
            http: running.serving.clone()?.http,
            reaches: running.reaches.subscribe(),
        })
    }

    /// A run in `folder` that serves at `http` and says whether it reaches its network.
    #[cfg(test)]
    pub(crate) fn stand_for_test(&self, folder: &Path, http: String, reaches: bool) {
        let (told, _) = futures::channel::mpsc::unbounded();
        self.hear(folder, told, oneshot::channel().0);
        let key = "0c6f".to_owned();
        self.tell(folder, HaloTold::Serving(HaloServing { key, http }));
        self.tell(folder, HaloTold::Reaches(reaches));
    }

    fn hear(
        &self,
        folder: &Path,
        told: UnboundedSender<HaloTold>,
        stop: oneshot::Sender<()>,
    ) -> Heard {
        let mut folders = self.folders();
        let heard = folders.entry(folder.to_owned()).or_default();
        heard
            .hearing
            .retain(|it| !it.is_closed() && !it.same_receiver(&told));
        let run = match &heard.run {
            Some(running) => {
                for step in running.stands() {
                    let _ = told.unbounded_send(step);
                }
                Heard::Running
            }
            None => {
                heard.run = Some(Running {
                    stop: Some(stop),
                    ..Running::default()
                });
                Heard::Fresh
            }
        };
        heard.hearing.push(told);
        run
    }

    fn left(&self, folder: &Path, told: &UnboundedSender<HaloTold>) {
        let mut folders = self.folders();
        let Some(heard) = folders.get_mut(folder) else {
            return;
        };
        heard
            .hearing
            .retain(|it| !it.is_closed() && !it.same_receiver(told));
        if !heard.hearing.is_empty() {
            return;
        }
        match heard.run.is_some() {
            true => self.ended(&mut folders, folder, HaloEnd::Asked),
            false => {
                folders.remove(folder);
            }
        }
    }

    fn tell(&self, folder: &Path, told: HaloTold) {
        let mut folders = self.folders();
        let Some(heard) = folders.get_mut(folder) else {
            return;
        };
        if let Some(running) = &mut heard.run {
            match &told {
                HaloTold::Serving(serving) => running.serving = Some(serving.clone()),
                HaloTold::Reaches(reaches) => {
                    running.reaches.send_replace(Some(*reaches));
                }
                HaloTold::Ended(_) => {}
            }
        }
        heard
            .hearing
            .retain(|it| it.unbounded_send(told.clone()).is_ok());
    }

    fn ended(&self, folders: &mut BTreeMap<PathBuf, Folder>, folder: &Path, end: HaloEnd) {
        let Some(running) = folders.get_mut(folder).and_then(|it| it.run.as_mut()) else {
            return;
        };
        running.ended.get_or_insert(end);
        if let Some(stop) = running.stop.take() {
            let _ = stop.send(());
        }
    }

    fn finished(&self, folder: &Path, end: impl FnOnce(Option<HaloEnd>) -> HaloEnd) {
        let mut folders = self.folders();
        if let Some(heard) = folders.get_mut(folder) {
            let ended = heard.run.take().and_then(|it| it.ended);
            let told = HaloTold::Ended(end(ended));
            heard
                .hearing
                .retain(|it| it.unbounded_send(told.clone()).is_ok());
            if heard.hearing.is_empty() {
                folders.remove(folder);
            }
        }
        self.gone.notify_all();
    }

    fn ran(
        &'static self,
        asked: &HaloAsked,
        folder: PathBuf,
        vouch: Vouch,
        stopped: oneshot::Receiver<()>,
    ) {
        retire_released_binary();
        let run = AssertUnwindSafe(|| self.served(asked, &folder, vouch, stopped));
        let end = match catch_unwind(run) {
            Ok(end) => end,
            Err(panic) => HaloEnd::Stopped(HaloStop::Crashed(panicked(panic.as_ref()))),
        };
        self.finished(&folder, |asked| told_end(asked, end));
    }

    fn served(
        &'static self,
        asked: &HaloAsked,
        folder: &Path,
        vouch: Vouch,
        stopped: oneshot::Receiver<()>,
    ) -> HaloEnd {
        let workspace = Workspace::at(folder);
        let hold = match workspace.hold(Holder::Run) {
            Ok(hold) => hold,
            Err(error) => return unstarted(said(error)),
        };
        let flags = flags();
        let bootstrap = Bootstrap {
            owner: Some(asked.owner),
            join: Some(asked.join.clone()),
            ..Bootstrap::default()
        };
        let vouch = proven_by(vouch);
        let reach = {
            let folder = folder.to_owned();
            Arc::new(move |reach: Reach| {
                let reaches = matches!(reach, Reach::Reached);
                self.tell(&folder, HaloTold::Reaches(reaches))
            })
        };
        let (mut stop, mut asked_at) = (stopped, None);
        loop {
            let serving = {
                let folder = folder.to_owned();
                Box::new(move |key, http| {
                    self.tell(&folder, HaloTold::Serving(HaloServing { key, http }))
                })
            };
            let by = RunBy::Host {
                its_person_asks: asked.its_person_asks,
                stop,
                vouch: vouch.clone(),
                serving,
                reach: reach.clone(),
                asked_at,
            };
            let ran = process::run(
                &workspace, None, &flags, &bootstrap, None, None, None, by, &hold,
            );
            asked_at = match end_of(ran) {
                ControlFlow::Continue(at) => Some(at),
                ControlFlow::Break(end) => return end,
            };
            stop = match self.runs_again(folder) {
                Some(stop) => stop,
                None => return HaloEnd::Stopped(HaloStop::Ended),
            };
        }
    }

    /// Stands a new run where the last one ended, unless its end was asked meanwhile.
    fn runs_again(&self, folder: &Path) -> Option<oneshot::Receiver<()>> {
        let mut folders = self.folders();
        let running = folders.get_mut(folder)?.run.as_mut()?;
        if running.ended.is_some() {
            return None;
        }
        let (stop, stopped) = oneshot::channel();
        *running = Running {
            stop: Some(stop),
            ..Running::default()
        };
        Some(stopped)
    }
}

fn joined_in(folder: &Path) -> bool {
    matches!(Workspace::at(folder).listed_halo_node(), Ok(Some(_)))
}

fn proven_by(vouch: Vouch) -> halo_node::Vouch {
    Arc::new(move |node, halo| {
        let vouched = vouch(node, halo);
        Box::pin(async move {
            Proof::read(&vouched.await?)
                .ok_or_else(|| "the account's word does not read".to_owned())
        })
    })
}

fn flags() -> Settings {
    Settings {
        halo: Some(Place::Only(([0, 0, 0, 0], 0).into())),
        ..Settings::default()
    }
}

fn of_halo_node(module: Option<&str>) -> bool {
    module.and_then(|path| path.split("::").next()) == Some(HALO_NODE)
}

fn retire_released_binary() {
    let Ok(home) = ducktape_home::root() else {
        return;
    };
    let released = ducktape_home::halo_binary(&home);
    match std::fs::remove_file(&released) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(target: "ducktape::app", %error, path = %released.display(), "the released halo binary stays");
        }
    }
}

/// The end a run came to, or the height at which it was asked to start again.
fn end_of(ran: Result<(), Ended>) -> ControlFlow<HaloEnd, u64> {
    ControlFlow::Break(match ran {
        Ok(()) => HaloEnd::Stopped(HaloStop::Ended),
        Err(Ended::AskedAgain { at }) => return ControlFlow::Continue(at),
        Err(Ended::EndpointLost) => HaloEnd::EndpointLost,
        Err(Ended::Unlisted(_)) => HaloEnd::Stopped(HaloStop::TakenOut),
        Err(Ended::Failed(said)) => HaloEnd::Stopped(HaloStop::Failed(said)),
    })
}

/// The end a run is told by: the app's own word for it (`asked`), unless the app only gave up on a
/// halo that had a reason of its own (`own`).
fn told_end(asked: Option<HaloEnd>, own: HaloEnd) -> HaloEnd {
    let gave_a_reason = own != HaloEnd::Stopped(HaloStop::Ended);
    match asked {
        Some(HaloEnd::Stopped(HaloStop::Unlisted(_))) if gave_a_reason => own,
        Some(asked) => asked,
        None => own,
    }
}

fn panicked(panic: &(dyn std::any::Any + Send)) -> String {
    match (panic.downcast_ref::<&str>(), panic.downcast_ref::<String>()) {
        (Some(said), _) => (*said).to_owned(),
        (None, Some(said)) => said.clone(),
        (None, None) => "a panic without a message".to_owned(),
    }
}

fn unstarted(why: String) -> HaloEnd {
    HaloEnd::Stopped(HaloStop::Unstarted(why))
}

fn tell_end(told: &UnboundedSender<HaloTold>, end: HaloEnd) {
    let _ = told.unbounded_send(HaloTold::Ended(end));
}

fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

struct Lines(Arc<Kept>);

impl<S: tracing::Subscriber> Layer<S> for Lines {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut words = Words::default();
        event.record(&mut words);
        let kept = self.0.write(HaloLine {
            at: crate::runtime::notify::wall(),
            level: *event.metadata().level(),
            target: event.metadata().target().to_owned(),
            message: words.message,
            fields: words.fields,
        });
        if let Err(error) = kept {
            eprintln!("a halo's line was not kept: {error}");
        }
    }
}

#[derive(Default)]
struct Words {
    message: String,
    fields: Vec<(String, String)>,
}

impl Words {
    fn take(&mut self, field: &Field, value: String) {
        match field.name() {
            "message" => self.message = value,
            name => self.fields.push((name.to_owned(), value)),
        }
    }
}

impl Visit for Words {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.take(field, value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.take(field, format!("{value:?}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::backend::app_log::Launches;
    use ducktape_host::contract::HaloLogLine;
    use futures::channel::mpsc::{UnboundedReceiver, unbounded};

    fn told_so_far(hearing: &mut UnboundedReceiver<HaloTold>) -> Vec<HaloTold> {
        let mut told = Vec::new();
        while let Ok(it) = hearing.try_recv() {
            told.push(it);
        }
        told
    }

    fn ended(folder: &Path) -> Option<HaloEnd> {
        let folders = RUNS.folders();
        let running = folders.get(folder).and_then(|it| it.run.as_ref());
        running.and_then(|it| it.ended.clone())
    }

    fn at_its_door() -> HaloServing {
        HaloServing {
            key: "0c6f".to_owned(),
            http: "http://127.0.0.1:1".to_owned(),
        }
    }

    fn serving() -> HaloTold {
        HaloTold::Serving(at_its_door())
    }

    fn returned() -> HaloEnd {
        HaloEnd::Stopped(HaloStop::Ended)
    }

    fn unstopped() -> oneshot::Sender<()> {
        oneshot::channel().0
    }

    #[test]
    fn only_a_lost_endpoint_ends_as_lost_and_a_run_that_returns_unasked_ended_by_itself() {
        let ends = |ran| end_of(ran).break_value();
        assert_eq!(ends(Err(Ended::EndpointLost)), Some(HaloEnd::EndpointLost));
        let failed = Ended::Failed("no owner".to_owned());
        let why = HaloStop::Failed("no owner".to_owned());
        assert_eq!(ends(Err(failed)), Some(HaloEnd::Stopped(why)));
        assert_eq!(ends(Ok(())), Some(returned()));
        let taken_out = HaloEnd::Stopped(HaloStop::TakenOut);
        let gone = Ended::Unlisted(halo_node::GONE.to_owned());
        assert_eq!(ends(Err(gone)), Some(taken_out));
        assert_eq!(ends(Err(Ended::AskedAgain { at: 91 })), None);
        assert_eq!(
            end_of(Err(Ended::AskedAgain { at: 91 })),
            ControlFlow::Continue(91)
        );
    }

    #[test]
    fn a_computer_its_network_took_off_joins_only_by_a_start_its_person_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let joined = "chain_id = \"home-7\"\npeers = []\nowner = 7\n";
        std::fs::write(dir.path().join("halo-node.toml"), joined).unwrap();
        assert!(joined_in(dir.path()));
        let workspace = Workspace::at(dir.path());
        workspace.mark_unlisted(halo_node::GONE).unwrap();
        assert!(!joined_in(dir.path()));
        let nobody_listens = tokio::net::TcpSocket::new_v4().unwrap();
        nobody_listens.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let join = format!("http://{}", nobody_listens.local_addr().unwrap());
        let ends = |its_person_asks| {
            let asked = HaloAsked {
                network: "home".to_owned(),
                founded: 7,
                join: join.clone(),
                owner: 7,
                its_person_asks,
            };
            let vouch: Vouch = Arc::new(|_, _| panic!("no node answered, so none is vouched to"));
            let (_stop, stopped) = oneshot::channel();
            RUNS.served(&asked, dir.path(), vouch, stopped)
        };
        let taken_out = HaloEnd::Stopped(HaloStop::TakenOut);
        assert_eq!(ends(false), taken_out);
        let pressed = ends(true);
        let tried = matches!(pressed, HaloEnd::Stopped(HaloStop::Failed(_)));
        assert!(tried, "{pressed:?}");
        assert_eq!(ends(false), taken_out, "the join was not made");
    }

    #[test]
    fn a_halo_asked_to_start_again_runs_on_for_its_hearers_unless_its_end_was_asked() {
        let folder = std::env::temp_dir().join("halo-asked-again");
        assert!(RUNS.runs_again(&folder).is_none());
        let (told, mut hearing) = unbounded();
        assert_eq!(RUNS.hear(&folder, told, unstopped()), Heard::Fresh);
        RUNS.tell(&folder, serving());
        let mut stopped = RUNS.runs_again(&folder).unwrap();
        assert_eq!(RUNS.served_at(&folder), None);
        assert_eq!(told_so_far(&mut hearing), vec![serving()]);
        assert_eq!(stopped.try_recv(), Ok(None));
        RUNS.ended(&mut RUNS.folders(), &folder, HaloEnd::Asked);
        assert_eq!(stopped.try_recv(), Ok(Some(())));
        assert!(RUNS.runs_again(&folder).is_none());
        RUNS.finished(&folder, |asked| told_end(asked, returned()));
        assert_eq!(
            told_so_far(&mut hearing),
            vec![HaloTold::Ended(HaloEnd::Asked)]
        );
    }

    #[test]
    fn a_panic_is_told_by_its_message() {
        let said: Box<dyn std::any::Any + Send> = Box::new("the run's folder vanished");
        assert_eq!(panicked(said.as_ref()), "the run's folder vanished");
        let formatted: Box<dyn std::any::Any + Send> = Box::new(format!("at {}", 412));
        assert_eq!(panicked(formatted.as_ref()), "at 412");
        let unsaid: Box<dyn std::any::Any + Send> = Box::new(7_u8);
        assert_eq!(panicked(unsaid.as_ref()), "a panic without a message");
    }

    #[test]
    fn an_asked_end_stops_the_run_and_is_told_over_the_end_the_run_returns() {
        let folder = std::env::temp_dir().join("halo-asked-to-stop");
        let (told, mut hearing) = unbounded();
        let (stop, mut stopped) = oneshot::channel();
        assert_eq!(RUNS.hear(&folder, told, stop), Heard::Fresh);
        assert_eq!(stopped.try_recv(), Ok(None));
        let unlisted = HaloEnd::Stopped(HaloStop::Unlisted("503: not listed".to_owned()));
        RUNS.ended(&mut RUNS.folders(), &folder, unlisted.clone());
        assert_eq!(stopped.try_recv(), Ok(Some(())));
        RUNS.finished(&folder, |ended| ended.unwrap_or(returned()));
        assert_eq!(told_so_far(&mut hearing), vec![HaloTold::Ended(unlisted)]);
        let run = RUNS.folders().get(&folder).map(|it| it.run.is_some());
        assert_eq!(run, Some(false));
    }

    #[test]
    fn a_halo_that_ended_for_a_reason_of_its_own_is_told_by_that_reason() {
        let stopped = HaloEnd::Stopped;
        let unlisted = stopped(HaloStop::Unlisted("503: not listed".to_owned()));
        let failed = stopped(HaloStop::Failed("its network refused it".to_owned()));
        let told = |asked: &HaloEnd, own: &HaloEnd| told_end(Some(asked.clone()), own.clone());
        assert_eq!(told(&unlisted, &failed), failed);
        assert_eq!(
            told(&unlisted, &HaloEnd::EndpointLost),
            HaloEnd::EndpointLost
        );
        assert_eq!(told(&unlisted, &returned()), unlisted);
        assert_eq!(told(&HaloEnd::Asked, &failed), HaloEnd::Asked);
        assert_eq!(told_end(None, failed.clone()), failed);
    }

    #[test]
    fn one_halo_per_folder_heard_by_every_start_until_stopped_or_left_by_its_last_hearer() {
        let folder = std::env::temp_dir().join("halo-heard-twice");
        let (first, mut first_heard) = unbounded();
        assert_eq!(RUNS.hear(&folder, first.clone(), unstopped()), Heard::Fresh);
        RUNS.tell(&folder, serving());
        let (second, mut second_heard) = unbounded();
        assert_eq!(
            RUNS.hear(&folder, second.clone(), unstopped()),
            Heard::Running
        );
        assert_eq!(told_so_far(&mut first_heard), vec![serving()]);
        assert_eq!(told_so_far(&mut second_heard), vec![serving()]);
        RUNS.left(&folder, &first);
        assert_eq!(ended(&folder), None);
        RUNS.left(&folder, &second);
        assert_eq!(ended(&folder), Some(HaloEnd::Asked));
        RUNS.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked));
        assert!(!RUNS.folders().contains_key(&folder));

        let unlisted = HaloEnd::Stopped(HaloStop::Unlisted("503: not listed".to_owned()));
        assert_eq!(RUNS.hear(&folder, first.clone(), unstopped()), Heard::Fresh);
        assert_eq!(
            RUNS.hear(&folder, second.clone(), unstopped()),
            Heard::Running
        );
        RUNS.ended(&mut RUNS.folders(), &folder, unlisted.clone());
        RUNS.ended(&mut RUNS.folders(), &folder, HaloEnd::Asked);
        RUNS.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked));
        let told = vec![HaloTold::Ended(unlisted)];
        assert_eq!(told_so_far(&mut first_heard), told);
        assert_eq!(told_so_far(&mut second_heard), told);
        assert_eq!(RUNS.hear(&folder, first, unstopped()), Heard::Fresh);
    }

    #[test]
    fn a_halo_takes_the_address_of_its_first_start_at_every_later_one() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::at(dir.path());
        let started = || {
            node_home::settle_sockets(&workspace, &flags())
                .unwrap()
                .0
                .at()
        };
        let first = started();
        assert!(first.ip().is_loopback());
        assert_ne!(first.port(), 0);
        assert_eq!(started(), first);
    }

    #[test]
    fn a_halos_address_is_told_only_while_it_serves() {
        let folder = std::env::temp_dir().join("halo-served-at");
        assert_eq!(RUNS.served_at(&folder), None);
        let (told, _hearing) = unbounded();
        assert_eq!(RUNS.hear(&folder, told, unstopped()), Heard::Fresh);
        assert_eq!(RUNS.served_at(&folder), None);
        RUNS.tell(&folder, serving());
        assert_eq!(RUNS.served_at(&folder), Some(at_its_door()));
        RUNS.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked));
        assert_eq!(RUNS.served_at(&folder), None);
    }

    #[tokio::test]
    async fn what_a_halos_door_holds_ends_once_the_halo_is_away_or_its_run_is_over() {
        let folder = std::env::temp_dir().join("halo-door");
        let held = || std::future::pending::<()>();
        assert!(RUNS.door_of(&folder).is_none());
        let (told, _hearing) = unbounded();
        assert_eq!(RUNS.hear(&folder, told, unstopped()), Heard::Fresh);
        assert!(RUNS.door_of(&folder).is_none(), "it does not serve yet");
        RUNS.tell(&folder, serving());
        let door = RUNS.door_of(&folder).unwrap();
        assert_eq!(door.http, at_its_door().http);
        {
            let mut waits = std::pin::pin!(door.answered(held()));
            assert!(futures::poll!(&mut waits).is_pending(), "it has not said");
            RUNS.tell(&folder, HaloTold::Reaches(true));
            assert!(futures::poll!(&mut waits).is_pending(), "it may answer");
            RUNS.tell(&folder, HaloTold::Reaches(false));
            assert_eq!(waits.await, Err(Why::HaloAway));
        }
        assert_eq!(door.answered(async { 7 }).await, Ok(7));
        RUNS.tell(&folder, HaloTold::Reaches(true));
        let mut waits = std::pin::pin!(door.answered(held()));
        assert!(futures::poll!(&mut waits).is_pending(), "it is back");
        RUNS.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked));
        assert_eq!(waits.await, Err(Why::HaloOff));
    }

    #[test]
    fn a_halo_away_from_its_network_keeps_its_address_and_a_later_start_hears_both() {
        let folder = std::env::temp_dir().join("halo-away");
        let (first, mut first_heard) = unbounded();
        assert_eq!(RUNS.hear(&folder, first, unstopped()), Heard::Fresh);
        let away = HaloTold::Reaches(false);
        let steps = [serving(), HaloTold::Reaches(true), away.clone()];
        for step in steps.clone() {
            RUNS.tell(&folder, step);
        }
        assert_eq!(told_so_far(&mut first_heard), steps);
        assert_eq!(RUNS.served_at(&folder), Some(at_its_door()));
        let (second, mut second_heard) = unbounded();
        assert_eq!(RUNS.hear(&folder, second, unstopped()), Heard::Running);
        assert_eq!(told_so_far(&mut second_heard), [serving(), away]);
        RUNS.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked));
    }

    #[test]
    fn only_halo_nodes_own_modules_are_its_lines() {
        assert!(of_halo_node(Some("halo_node")));
        assert!(of_halo_node(Some("halo_node::placed::compute")));
        assert!(!of_halo_node(Some("halo_node_bin")));
        assert!(!of_halo_node(Some("ducktape_app::backend::halos")));
        assert!(!of_halo_node(None));
    }

    #[test]
    fn git_finds_this_halo_at_the_address_its_node_toml_keeps() {
        assert_eq!(flags().http, None);
    }

    #[test]
    fn a_line_halo_node_writes_is_kept_once_in_its_parts() {
        use tracing_subscriber::layer::SubscriberExt as _;
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(Kept::open(&Launches::of(dir.path(), "halo")).unwrap());
        let before = crate::runtime::notify::wall();
        let why = "timed out";
        let kept = tracing_subscriber::registry().with(Lines(log.clone()));
        tracing::subscriber::with_default(kept, || {
            tracing::warn!(
                target: "halo::light",
                event = "light_close_unfollowed",
                epoch = 5167,
                %why,
                "the halo's light node could not follow an epoch {}",
                "close"
            );
        });
        let read = log.after(0).unwrap().lines;
        let [HaloLogLine { place: 0, line }] = read.as_slice() else {
            panic!("one line written was kept as {read:?}");
        };
        assert!((before..=crate::runtime::notify::wall()).contains(&line.at));
        let field = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        assert_eq!(
            *line,
            HaloLine {
                at: line.at,
                level: tracing::Level::WARN,
                target: "halo::light".to_owned(),
                message: "the halo's light node could not follow an epoch close".to_owned(),
                fields: vec![
                    field("event", "light_close_unfollowed"),
                    field("epoch", "5167"),
                    field("why", "timed out"),
                ],
            }
        );
    }
}
