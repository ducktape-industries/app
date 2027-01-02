use super::*;
use std::io::Write as _;
use tokio::io::{AsyncBufReadExt as _, BufReader};

const HELPER: &str = "DUCKTAPE_TEST_HOLD_COMPILE_CHILD";
const READY: &str = "compile child ready";

#[test]
fn wait_in_compile_child() {
    if std::env::var_os(HELPER).is_some() {
        println!("{READY}");
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read(&mut [0]);
    }
}

#[tokio::test]
async fn foreground_gets_the_slot_only_after_the_speculative_child_exits() {
    let dir = tempfile::tempdir().unwrap();
    let runner = WasmtimeRunner::new(RunnerConfig {
        cache_dir: Some(dir.path().join("code")),
        compile_apart: None,
    });
    let compiler = &runner.compiler;
    let hash = [42; 32];
    let active = Arc::new(Job::default());
    let turn = compiler.queue.turn(&active).await;
    let (_, module) = module_path!().split_once("::").unwrap();
    let test = format!("{module}::wait_in_compile_child");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--nocapture", "--exact", &test])
        .env(HELPER, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let _stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    loop {
        assert_ne!(
            stdout.read_line(&mut line).await.unwrap(),
            0,
            "child exited before it was ready"
        );
        if line.trim_end().ends_with(READY) {
            break;
        }
        line.clear();
    }
    let pid = child.id().unwrap();
    let file = code_file(
        compiler.dir.as_ref().unwrap().path(),
        &hash,
        compiler.settings,
    );
    let partial = file.with_extension(format!("{pid}-0.partial"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&partial, b"not published").unwrap();
    let opened = Arc::new(Job::default());
    let _claim = Claim::new(compiler.queue.clone(), opened.clone(), true);
    let mut needed = std::pin::pin!(compiler.queue.turn(&opened));
    assert!(needed.as_mut().now_or_never().is_none());
    assert!(matches!(
        compiler.child_result(hash, &mut child, &active).await,
        Ok(Attempt::Yielded)
    ));
    assert!(child.try_wait().unwrap().is_some());
    assert!(!partial.exists());
    assert!(needed.as_mut().now_or_never().is_none());
    drop(turn);
    assert!(needed.as_mut().now_or_never().is_some());
}

#[test]
fn a_pane_joins_and_promotes_the_prepare_already_waiting_for_its_code() {
    let runner = WasmtimeRunner::new(RunnerConfig {
        cache_dir: None,
        compile_apart: None,
    });
    let compiler = &runner.compiler;
    let active = Arc::new(Job::default());
    let _turn = compiler.queue.turn(&active).now_or_never().unwrap();
    let hash = [43; 32];
    let code = super::tests::a_view(64);
    let prepare = |why| runner.prepare(hash, Code::of(&code), 65536, why);
    let mut speculative = std::pin::pin!(prepare(Preparation::Ahead));
    assert!(speculative.as_mut().now_or_never().is_none());
    let first_job = lock(&compiler.making)[&hash].job.clone();
    let (mount, changed) = async_channel::unbounded();
    mount.try_send(false).unwrap();
    let mut pane = std::pin::pin!(prepare(Preparation::Following(Box::pin(changed))));
    assert!(pane.as_mut().now_or_never().is_none());
    assert!(Arc::ptr_eq(&first_job, &lock(&compiler.making)[&hash].job));
    assert!(!first_job.needed());
    mount.try_send(true).unwrap();
    assert!(pane.as_mut().now_or_never().is_none());
    assert!(first_job.needed());
    mount.try_send(false).unwrap();
    assert!(pane.as_mut().now_or_never().is_none());
    assert!(!first_job.needed());
    mount.try_send(true).unwrap();
    assert!(pane.as_mut().now_or_never().is_none());
    assert!(first_job.needed());
    drop(mount);
    assert!(pane.as_mut().now_or_never().is_none());
    assert!(!first_job.needed());
}

#[tokio::test]
async fn a_returning_asker_promotes_the_attempt_that_outlived_the_first() {
    let runner = WasmtimeRunner::new(RunnerConfig {
        cache_dir: None,
        compile_apart: None,
    });
    let compiler = &runner.compiler;
    let hash = [44; 32];
    let code = super::tests::a_view(64);
    let (first, active, joined) = compiler.making(hash, Source::of(Code::of(&code)));
    assert!(!joined);
    let turn = compiler.queue.turn(&active).now_or_never().unwrap();
    let first_claim = Claim::new(compiler.queue.clone(), active.clone(), true);
    let (finish, finished) = tokio::sync::oneshot::channel();
    let attempt = compiler.start_attempt(&hash, turn, async { finished.await.unwrap() });
    drop(first_claim);
    drop(first);

    let (returning, same, joined) = compiler.making(hash, Source::of(Code::of(&code)));
    assert!(joined);
    assert!(Arc::ptr_eq(&active, &same));
    let claim = Claim::new(compiler.queue.clone(), same, true);
    let unrelated = Arc::new(Job::default());
    let _other_claim = Claim::new(compiler.queue.clone(), unrelated.clone(), true);
    let mut queued = std::pin::pin!(compiler.queue.turn(&unrelated));
    assert!(queued.as_mut().now_or_never().is_none());
    assert!(!compiler.queue.should_yield(&active));
    drop(claim);
    drop(returning);
    finish.send(()).unwrap();
    attempt.await.unwrap();
    assert!(compiler.pending(&hash).is_none());
    assert!(queued.as_mut().now_or_never().is_some());
}
