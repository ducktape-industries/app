//! The host's start: the two stores, the entities every shell draws from,
//! and the one task that drains what the shell feeds in
//! (`contract::Inbound`). Each shell adds its windows over what it gets
//! back.

use crate::contract::{self, Boot, Inbound, Signal};
use crate::disk::Unkept;
use crate::runtime::notify::CenterHandle;
use crate::session::Shared;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::{App, AsyncApp};
use tokio::sync::watch;

/// What a shell draws from after `start`: the entities, the signals the
/// host does not consume itself (`Back`, `MemoryWarning`,
/// and `Lifecycle`, for the networks the shell holds), handed on for the
/// shell to act on, and the consent queue's wake.
pub struct Host {
    /// The entities every shell draws from.
    pub shared: Shared,
    /// The [`Signal`]s the host hands on.
    pub signals: async_channel::Receiver<Signal>,
    /// One item each time the consent queue moved (an ask queued, or its
    /// request let go of it): the shell shows what waits (`consent::front`,
    /// `consent::askers`) and answers it with `consent::answer`, or lets go
    /// of what it has nowhere to show (`consent::let_go`).
    pub consent: UnboundedReceiver<()>,
}

/// What a process has one of, and any thread moves. [`start`] follows the
/// process's; a test starts on its own, or whatever another test moves
/// would wake this one's tasks from that test's thread.
struct Process {
    consent: UnboundedReceiver<()>,
    roster: UnboundedReceiver<()>,
    center: CenterHandle,
    unkept: watch::Receiver<Unkept>,
}

/// Installs the shell's services, its view runner and its banner opener,
/// opens the stores
/// (the notification centre's device rows off disk, the roster the node's
/// reads fill), makes the entities, and spawns the drain: `Lifecycle` to the
/// runtime (whether the app is behind) and on to the shell, which tells the
/// session of each network it holds, `BannerClick` to the centre
/// (`notify::clicked`, which opens through `Boot::open`), the rest to
/// `Host::signals`; and the task that starts every view a load prepares on
/// this thread (`runtime::serve_starts`), where every view is seated.
pub fn start(boot: Boot, cx: &mut App) -> (Host, Inbound) {
    let process = Process {
        consent: crate::runtime::consent::changes_channel(),
        roster: crate::runtime::changes_channel(),
        center: crate::runtime::notify::center().clone(),
        unkept: crate::disk::unkept(),
    };
    started(boot, process, cx)
}

fn started(boot: Boot, process: Process, cx: &mut App) -> (Host, Inbound) {
    let Process {
        consent,
        roster,
        center,
        unkept,
    } = process;
    contract::install(boot.os);
    crate::runtime::left::settle_former_runs();
    contract::install_runner(boot.runner);
    crate::runtime::notify::on_open(boot.open);
    // the device's own rows, whichever network comes
    center.lock().open_device();
    crate::perf::mark("boot");
    crate::perf::draws::keep(cx);
    let shared = Shared::new(crate::runtime::Network::new(), center.clone(), roster, cx);
    if let Some(left) = crate::crash::begins(boot.run, cx) {
        (shared.common.last_time).update(cx, |last_time, cx| last_time.asks_about(left, cx));
    }
    crate::session::telling::follow_unkept(unkept, center, shared.toast.clone(), cx);
    if shared.prefs.read(cx).get().debug {
        crate::perf::switch(true);
    }
    let (inbound, signals) = Inbound::channel();
    let (to_shell, from_host) = async_channel::unbounded();
    drain(signals, to_shell, cx);
    // every view a load parks is started on this thread, the seats'
    crate::runtime::serve_starts(cx);
    (
        Host {
            shared,
            signals: from_host,
            consent,
        },
        inbound,
    )
}

/// The one task that drains `Inbound` on the GPUI thread, as long as the
/// app runs, whichever networks come and go.
fn drain(
    signals: async_channel::Receiver<Signal>,
    to_shell: async_channel::Sender<Signal>,
    cx: &mut App,
) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(signal) = signals.recv().await {
            match signal {
                Signal::Lifecycle(phase) => {
                    // seats stop turning in the background and turn again
                    // in front (`Backgrounded`); the node's sockets and polls
                    // close there and open again in front (`set_in_front`,
                    // and each network's session, which the shell tells).
                    // A scene the OS took back (iOS reclaims a background
                    // app's scene) is behind as well: in front again only
                    // when a scene comes to the front.
                    let may_end = !matches!(
                        phase,
                        gpui_kit::AppLifecyclePhase::Active
                            | gpui_kit::AppLifecyclePhase::Foreground
                    );
                    cx.update(|cx| crate::runtime::MayEnd::said(may_end, cx));
                    let backgrounded = matches!(
                        phase,
                        gpui_kit::AppLifecyclePhase::Background
                            | gpui_kit::AppLifecyclePhase::Disconnected
                    );
                    let was_behind = cx.update(|cx| {
                        let before = cx.try_global::<crate::runtime::Backgrounded>();
                        let was_behind = before.is_some_and(|before| before.0);
                        cx.set_global(crate::runtime::Backgrounded(backgrounded));
                        was_behind
                    });
                    if was_behind && !backgrounded {
                        contract::runner().person_is_here(contract::Here::Returned);
                    }
                    crate::runtime::set_in_front(!backgrounded);
                    let _ = to_shell.try_send(Signal::Lifecycle(phase));
                }
                Signal::BannerClick(click, activation) => {
                    crate::runtime::notify::clicked(click, activation)
                }
                Signal::Edit(action) => {
                    cx.update(|cx| crate::text_input::picked_by_the_os(action, cx));
                }
                other => {
                    let _ = to_shell.try_send(other);
                }
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::notify::{Click, Opened};
    use std::sync::Mutex;

    static OPENED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

    fn opened(opened: Opened, _activation: Option<String>) {
        OPENED.lock().unwrap().push(match opened {
            Opened::Link { .. } => "link",
            Opened::Updates => "updates",
            Opened::RecoveryKey { .. } => "recovery key",
            Opened::NodeKey { .. } => "node key",
            Opened::WhetherNoticesShow => "whether notices show",
        });
    }

    fn started_on_its_own(cx: &mut gpui_kit::TestAppContext) -> (Host, Inbound) {
        let boot = Boot {
            os: contract::os().clone(),
            runner: contract::runner().clone(),
            open: opened,
            run: Default::default(),
        };
        let wakes = || futures::channel::mpsc::unbounded().1;
        let process = Process {
            consent: wakes(),
            roster: wakes(),
            center: CenterHandle::default(),
            unkept: watch::channel(Unkept::new()).1,
        };
        cx.update(|cx| {
            gpui_kit::init(cx);
            started(boot, process, cx)
        })
    }

    #[gpui_kit::test]
    fn a_start_on_its_own_hears_nothing_another_thread_moves_in_the_process(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (host, _inbound) = started_on_its_own(cx);
        cx.run_until_parked();
        let another_test = std::thread::spawn(|| {
            let what = std::path::Path::new("another-test");
            crate::runtime::notify::center().lock().hold("another-test");
            crate::disk::refused(what, crate::disk::Why::Full);
            crate::disk::kept(what);
        });
        assert!(another_test.join().is_ok(), "it woke a task of this test");
        cx.run_until_parked();
        let standing = (host.shared.toast).read_with(cx, |toast, _| toast.standing().clone());
        assert!(standing.is_empty(), "another test's file was told here");
    }

    #[gpui_kit::test]
    fn a_start_leaves_no_view_state_a_former_run_or_an_older_build_kept_as_it_was(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        contract::testing::snapshot_to_disk_for_test(true);
        crate::runtime::left::a_key_every_test_shares();
        let network = crate::backend::dirs().config.join("store/an-old-net");
        let account = network.join("accounts/7");
        let left = [
            network.join("files.left/a-folder"),
            account.join("conversations.left/a-room"),
            account.join("conversations.run/a-room"),
        ];
        let sealed = [
            network.join("files.sealed/a-folder"),
            account.join("conversations.sealed/a-room"),
        ];
        let store = account.join("conversations.borsh");
        for file in left.iter().chain([&store]) {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"words").unwrap();
        }
        let _started = started_on_its_own(cx);
        crate::runtime::left::settled();
        contract::testing::snapshot_to_disk_for_test(false);
        let as_it_was: Vec<_> = left.iter().filter(|file| file.exists()).collect();
        assert!(as_it_was.is_empty(), "{as_it_was:?}");
        assert!(sealed.iter().all(|file| file.exists()), "words were lost");
        assert!(store.exists(), "what a view keeps in its store stays");
    }

    /// What `start` installs and spawns: a banner click opens through the
    /// boot's opener, the lifecycle reaches the seats
    /// (`Backgrounded`), and
    /// the signals the host does not consume go on to the shell, in order.
    #[gpui_kit::test]
    fn start_opens_a_banner_click_and_hands_on_the_rest(cx: &mut gpui_kit::TestAppContext) {
        let (host, inbound) = started_on_its_own(cx);
        let backgrounded = |cx: &mut gpui_kit::TestAppContext| {
            cx.update(|cx| {
                cx.try_global::<crate::runtime::Backgrounded>()
                    .map(|phase| phase.0)
            })
        };
        inbound.send(Signal::Back);
        inbound.send(Signal::BannerClick(Click::Updates, None));
        let link = Click::Link("duck://chat".into());
        inbound.send(Signal::BannerClick(link, None));
        inbound.send(Signal::Lifecycle(gpui_kit::AppLifecyclePhase::Background));
        inbound.send(Signal::Edit(crate::contract::EditAction::Copy));
        inbound.send(Signal::MemoryWarning);
        cx.run_until_parked();
        assert_eq!(*OPENED.lock().unwrap(), vec!["updates", "link"]);
        assert_eq!(backgrounded(cx), Some(true));
        assert!(matches!(host.signals.try_recv(), Ok(Signal::Back)));
        assert!(matches!(
            host.signals.try_recv(),
            Ok(Signal::Lifecycle(gpui_kit::AppLifecyclePhase::Background))
        ));
        assert!(matches!(host.signals.try_recv(), Ok(Signal::MemoryWarning)));
        assert!(
            host.signals.try_recv().is_err(),
            "the click went to the shell too"
        );
        inbound.send(Signal::Lifecycle(gpui_kit::AppLifecyclePhase::Foreground));
        cx.run_until_parked();
        assert_eq!(backgrounded(cx), Some(false));
        // the scene taken back while the app is behind keeps it behind
        inbound.send(Signal::Lifecycle(gpui_kit::AppLifecyclePhase::Background));
        inbound.send(Signal::Lifecycle(gpui_kit::AppLifecyclePhase::Disconnected));
        cx.run_until_parked();
        assert_eq!(backgrounded(cx), Some(true));
    }

    #[gpui_kit::test]
    fn the_runner_hears_each_return_of_the_app_once_and_no_start_of_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::AppLifecyclePhase::{Active, Background, Foreground, Inactive};
        let (_host, inbound) = started_on_its_own(cx);
        let told = |phases: &[gpui_kit::AppLifecyclePhase]| {
            for phase in phases {
                inbound.send(Signal::Lifecycle(*phase));
            }
            cx.run_until_parked();
            contract::testing::told_of_a_person()
        };
        assert!(told(&[Foreground, Active]).is_empty(), "it only started");
        assert!(told(&[Inactive, Active]).is_empty(), "it was in front");
        assert!(told(&[Inactive, Background]).is_empty(), "it went behind");
        assert_eq!(told(&[Foreground, Active]), [contract::Here::Returned]);
    }

    #[gpui_kit::test]
    fn the_signals_go_on_once_the_network_it_started_on_is_gone(cx: &mut gpui_kit::TestAppContext) {
        let (
            Host {
                shared, signals, ..
            },
            inbound,
        ) = started_on_its_own(cx);
        drop(shared);
        cx.run_until_parked();
        inbound.send(Signal::Lifecycle(gpui_kit::AppLifecyclePhase::Background));
        inbound.send(Signal::Back);
        cx.run_until_parked();
        assert!(matches!(
            signals.try_recv(),
            Ok(Signal::Lifecycle(gpui_kit::AppLifecyclePhase::Background))
        ));
        assert!(matches!(signals.try_recv(), Ok(Signal::Back)));
    }
}
