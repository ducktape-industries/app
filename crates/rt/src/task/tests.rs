//! Each half's tasks, told the same story: one ends, one aborted is lost and drops what it held, a dropped one runs on,
//! joint work goes on while anyone waits, a blocking job answers, a worker runs its task. Natively under `#[test]`, in a browser under wasm-bindgen-test.

use super::*;
use futures::channel::oneshot;

async fn a_task_ends_and_one_stopped_is_lost() {
    let mut ended = spawn(async {});
    assert_eq!((&mut ended).await, Ok(()));
    assert!(ended.is_finished());
    let mut never = spawn(std::future::pending());
    assert!(!never.is_finished());
    never.stopper().abort();
    assert_eq!((&mut never).await, Err(Lost));
    assert!(never.is_finished());
}

async fn an_aborted_task_drops_what_it_held() {
    let (held, dropped) = oneshot::channel::<()>();
    let mut task = spawn(async move {
        let _held = held;
        std::future::pending::<()>().await
    });
    task.abort();
    assert_eq!((&mut task).await, Err(Lost));
    assert_eq!(dropped.await, Err(oneshot::Canceled));
}

async fn a_dropped_task_runs_on() {
    let (go, gone) = oneshot::channel::<()>();
    let (tell, told) = oneshot::channel();
    drop(spawn(async move {
        let _ = gone.await;
        let _ = tell.send(7);
    }));
    let _ = go.send(());
    assert_eq!(told.await, Ok(7));
}

async fn a_blocking_job_answers() {
    let (tell, told) = oneshot::channel();
    drop(spawn(async move {
        let _ = tell.send(blocking(|| 7).await);
    }));
    assert_eq!(told.await, Ok(Ok(7)));
}

async fn joint_work_outlives_whoever_leaves_and_ends_with_the_last() {
    let (go, gone) = oneshot::channel::<()>();
    let (held, dropped) = oneshot::channel::<()>();
    let work = joint(async move {
        let _held = held;
        gone.await.map_or(0, |()| 7)
    });
    let mut leaves = work.clone();
    assert!(futures::poll!(&mut leaves).is_pending());
    drop(leaves);
    let _ = go.send(());
    assert_eq!(work.await, Ok(7));
    assert_eq!(dropped.await, Err(oneshot::Canceled));

    let (held, dropped) = oneshot::channel::<()>();
    let mut never = joint(async move {
        let _held = held;
        std::future::pending::<()>().await
    });
    assert!(futures::poll!(&mut never).is_pending());
    let weak = never.downgrade().expect("it goes on");
    drop(never);
    assert!(weak.upgrade().is_none());
    assert_eq!(dropped.await, Err(oneshot::Canceled));
}

async fn a_worker_runs_its_task() -> Option<String> {
    let (tell, told) = oneshot::channel();
    worker("rt-test-worker", async move {
        let _ = tell.send(std::thread::current().name().map(str::to_owned));
    })
    .expect("a worker");
    told.await.expect("the worker ran")
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use futures::executor::block_on;

    #[test]
    fn a_task_ends_and_one_stopped_is_lost() {
        block_on(super::a_task_ends_and_one_stopped_is_lost());
    }

    #[test]
    fn an_aborted_task_drops_what_it_held() {
        block_on(super::an_aborted_task_drops_what_it_held());
    }

    #[test]
    fn a_dropped_task_runs_on() {
        block_on(super::a_dropped_task_runs_on());
    }

    #[test]
    fn joint_work_outlives_whoever_leaves_and_ends_with_the_last() {
        block_on(super::joint_work_outlives_whoever_leaves_and_ends_with_the_last());
    }

    #[test]
    fn a_blocking_job_answers() {
        block_on(super::a_blocking_job_answers());
    }

    #[test]
    fn a_blocking_job_answers_a_thread_with_no_runtime() {
        let answered = std::thread::spawn(|| block_on(super::blocking(|| 7)))
            .join()
            .expect("the thread ran");
        assert_eq!(answered, Ok(7));
    }

    #[test]
    fn a_job_that_waits_on_the_blocking_pool_holds_none_of_its_threads() {
        let thread = || std::thread::current().name().map(str::to_owned);
        let (of_the_pool, of_the_job) = block_on(super::blocking_on(move || async move {
            (super::blocking(thread).await, thread())
        }))
        .expect("the job answers");
        assert_ne!(of_the_pool, Ok(of_the_job));
    }

    #[test]
    fn a_worker_runs_its_task_on_a_thread_of_its_name() {
        let named = block_on(super::a_worker_runs_its_task());
        assert_eq!(named.as_deref(), Some("rt-test-worker"));
    }

    #[test]
    fn every_task_runs_on_the_views_kernel_thread() {
        let mut task = super::spawn(async {
            assert_eq!(std::thread::current().name(), Some("views-kernel"));
        });
        assert_eq!(block_on(&mut task), Ok(()));
    }

    #[test]
    fn an_entered_future_is_polled_inside_the_io_loop() {
        let in_a_runtime = || tokio::runtime::Handle::try_current().is_ok();
        let outside = block_on(async { in_a_runtime() });
        let inside = block_on(super::entered(async { in_a_runtime() }));
        assert_eq!((outside, inside), (false, true));
    }

    #[test]
    fn an_entered_future_dropped_unanswered_is_dropped_inside_the_io_loop() {
        use futures::FutureExt as _;
        struct Held(std::sync::mpsc::Sender<bool>);
        impl Drop for Held {
            fn drop(&mut self) {
                let _ = self.0.send(tokio::runtime::Handle::try_current().is_ok());
            }
        }
        let (tell, told) = std::sync::mpsc::channel();
        let held = Held(tell);
        let mut work = super::entered(async move {
            let _held = held;
            std::future::pending::<()>().await
        });
        assert!((&mut work).now_or_never().is_none());
        assert!(tokio::runtime::Handle::try_current().is_err());
        drop(work);
        assert_eq!(told.try_recv(), Ok(true));
    }
}

#[cfg(target_family = "wasm")]
mod web {
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test]
    async fn a_task_ends_and_one_stopped_is_lost() {
        super::a_task_ends_and_one_stopped_is_lost().await;
    }

    #[wasm_bindgen_test]
    async fn an_aborted_task_drops_what_it_held() {
        super::an_aborted_task_drops_what_it_held().await;
    }

    #[wasm_bindgen_test]
    async fn a_dropped_task_runs_on() {
        super::a_dropped_task_runs_on().await;
    }

    #[wasm_bindgen_test]
    async fn joint_work_outlives_whoever_leaves_and_ends_with_the_last() {
        super::joint_work_outlives_whoever_leaves_and_ends_with_the_last().await;
    }

    #[wasm_bindgen_test]
    async fn a_blocking_job_answers() {
        super::a_blocking_job_answers().await;
    }

    #[wasm_bindgen_test]
    async fn a_worker_runs_its_task_on_the_page() {
        super::a_worker_runs_its_task().await;
    }

    #[wasm_bindgen_test]
    async fn an_entered_future_runs_on_the_page() {
        assert_eq!(super::entered(async { 7 }).await, 7);
    }
}
