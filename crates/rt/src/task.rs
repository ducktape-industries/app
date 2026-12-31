//! Where a task runs where targets differ: the I/O loop (`spawn`), a thread that may hold a CPU (`worker`), an OS call (`blocking`), a job of OS calls that also waits (`blocking_on`), work that several wait for (`joint`).
//! Natively the `views-kernel` thread's tokio runtime, a named thread blocking on it, tokio's blocking pool, a thread of the job's own, since jobs that held every thread of the pool while they waited on it would never end, and whoever waits.
//! In a browser each is a task on the page's one thread.

use crate::MaybeSend;
use futures::future::{FutureExt as _, Shared, WeakShared};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the task ended before it answered")
    }
}

impl std::error::Error for Lost {}

#[cfg(not(target_family = "wasm"))]
pub fn handle() -> tokio::runtime::Handle {
    use std::sync::OnceLock;
    static HANDLE: OnceLock<tokio::runtime::Handle> = OnceLock::new();
    HANDLE
        .get_or_init(|| {
            let (send, recv) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("views-kernel".into())
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("the views kernel runtime");
                    send.send(runtime.handle().clone())
                        .expect("the kernel handle is taken");
                    runtime.block_on(std::future::pending::<()>());
                })
                .expect("the views kernel thread");
            recv.recv().expect("the kernel runtime came up")
        })
        .clone()
}

#[cfg(not(target_family = "wasm"))]
pub struct Task(tokio::task::JoinHandle<()>);

#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
pub struct Stopper(tokio::task::AbortHandle);

#[cfg(not(target_family = "wasm"))]
pub fn spawn(task: impl Future<Output = ()> + MaybeSend + 'static) -> Task {
    Task(handle().spawn(task))
}

#[cfg(not(target_family = "wasm"))]
impl Task {
    pub fn abort(&self) {
        self.0.abort();
    }

    pub fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    pub fn stopper(&self) -> Stopper {
        Stopper(self.0.abort_handle())
    }
}

#[cfg(not(target_family = "wasm"))]
impl Stopper {
    pub fn abort(&self) {
        self.0.abort();
    }
}

#[cfg(not(target_family = "wasm"))]
impl Future for Task {
    type Output = Result<(), Lost>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|ended| ended.map_err(|_| Lost))
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn worker(
    name: &str,
    task: impl Future<Output = ()> + MaybeSend + 'static,
) -> std::io::Result<()> {
    on_its_own_thread(name, move || task)
}

#[cfg(not(target_family = "wasm"))]
fn on_its_own_thread<F: Future<Output = ()> + 'static>(
    name: &str,
    task: impl FnOnce() -> F + MaybeSend + 'static,
) -> std::io::Result<()> {
    let runtime = handle();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || runtime.block_on(async move { task().await }))
        .map(drop)
}

#[cfg(not(target_family = "wasm"))]
pub fn blocking<T: MaybeSend + 'static>(
    job: impl FnOnce() -> T + MaybeSend + 'static,
) -> impl Future<Output = Result<T, Lost>> {
    let ran = handle().spawn_blocking(job);
    async move { ran.await.map_err(|_| Lost) }
}

#[cfg(not(target_family = "wasm"))]
pub fn blocking_on<T: MaybeSend + 'static, F: Future<Output = T> + 'static>(
    job: impl FnOnce() -> F + MaybeSend + 'static,
) -> impl Future<Output = Result<T, Lost>> {
    let (tell, told) = futures::channel::oneshot::channel();
    let started = on_its_own_thread("waiting-job", move || async move {
        let _ = tell.send(job().await);
    });
    async move {
        started.map_err(|_| Lost)?;
        told.await.map_err(|_| Lost)
    }
}

/// One piece of work for everyone who waits for it, given up with the last of them. Any of them carries it on, so it
/// stands still for none while another does something else.
pub type Joint<T> = Shared<Carried<T>>;
pub type WeakJoint<T> = WeakShared<Carried<T>>;

#[cfg(not(target_family = "wasm"))]
pub type Carried<T> = futures::future::BoxFuture<'static, Result<T, Lost>>;

#[cfg(not(target_family = "wasm"))]
pub fn joint<T: Clone + Send + Sync + 'static>(
    work: impl Future<Output = T> + MaybeSend + 'static,
) -> Joint<T> {
    work.map(Ok).boxed().shared()
}

#[cfg(not(target_family = "wasm"))]
pub struct Entered<F> {
    runtime: tokio::runtime::Handle,
    work: Option<Pin<Box<F>>>,
}

#[cfg(not(target_family = "wasm"))]
pub fn entered<F: Future>(work: F) -> Entered<F> {
    Entered {
        runtime: handle(),
        work: Some(Box::pin(work)),
    }
}

#[cfg(not(target_family = "wasm"))]
impl<F: Future> Future for Entered<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let this = &mut *self;
        let _entered = this.runtime.enter();
        let work = this
            .work
            .as_mut()
            .expect("an entered future is not polled after it answered");
        let answer = work.as_mut().poll(cx);
        if answer.is_ready() {
            this.work = None;
        }
        answer
    }
}

#[cfg(not(target_family = "wasm"))]
impl<F> Drop for Entered<F> {
    fn drop(&mut self) {
        let _entered = self.runtime.enter();
        self.work = None;
    }
}

#[cfg(target_family = "wasm")]
pub struct Task {
    stopper: Stopper,
    ended: futures::channel::oneshot::Receiver<()>,
    finished: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(target_family = "wasm")]
#[derive(Clone)]
pub struct Stopper(futures::future::AbortHandle);

#[cfg(target_family = "wasm")]
pub fn spawn(task: impl Future<Output = ()> + MaybeSend + 'static) -> Task {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (stop, registration) = futures::future::AbortHandle::new_pair();
    let (tell, ended) = futures::channel::oneshot::channel();
    let finished = std::sync::Arc::new(AtomicBool::new(false));
    let marked = finished.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let ran = futures::future::Abortable::new(task, registration).await;
        marked.store(true, Ordering::Release);
        if ran.is_ok() {
            let _ = tell.send(());
        }
    });
    Task {
        stopper: Stopper(stop),
        ended,
        finished,
    }
}

#[cfg(target_family = "wasm")]
impl Task {
    pub fn abort(&self) {
        self.stopper.abort();
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn stopper(&self) -> Stopper {
        self.stopper.clone()
    }
}

#[cfg(target_family = "wasm")]
impl Stopper {
    pub fn abort(&self) {
        self.0.abort();
    }
}

#[cfg(target_family = "wasm")]
impl Future for Task {
    type Output = Result<(), Lost>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.ended)
            .poll(cx)
            .map(|ended| ended.map_err(|_| Lost))
    }
}

#[cfg(target_family = "wasm")]
pub fn worker(
    name: &str,
    task: impl Future<Output = ()> + MaybeSend + 'static,
) -> std::io::Result<()> {
    let _ = name;
    wasm_bindgen_futures::spawn_local(task);
    Ok(())
}

#[cfg(target_family = "wasm")]
pub fn blocking<T: MaybeSend + 'static>(
    job: impl FnOnce() -> T + MaybeSend + 'static,
) -> impl Future<Output = Result<T, Lost>> {
    let ran = job();
    async move { Ok(ran) }
}

#[cfg(target_family = "wasm")]
pub fn blocking_on<T: MaybeSend + 'static, F: Future<Output = T> + 'static>(
    job: impl FnOnce() -> F + MaybeSend + 'static,
) -> impl Future<Output = Result<T, Lost>> {
    let ran = job();
    async move { Ok(ran.await) }
}

/// What the page's task tells, since what a page waits for is not `Send` and who waits may have to be.
#[cfg(target_family = "wasm")]
pub struct Carried<T>(futures::channel::oneshot::Receiver<T>);

#[cfg(target_family = "wasm")]
impl<T> Future for Carried<T> {
    type Output = Result<T, Lost>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|told| told.map_err(|_| Lost))
    }
}

#[cfg(target_family = "wasm")]
pub fn joint<T: Clone + Send + Sync + 'static>(
    work: impl Future<Output = T> + MaybeSend + 'static,
) -> Joint<T> {
    use futures::future::{Either, select};
    let (mut tell, told) = futures::channel::oneshot::channel();
    wasm_bindgen_futures::spawn_local(async move {
        let work = std::pin::pin!(work);
        let done = match select(work, tell.cancellation()).await {
            Either::Left((done, _)) => done,
            Either::Right(_) => return,
        };
        let _ = tell.send(done);
    });
    Carried(told).shared()
}

#[cfg(target_family = "wasm")]
pub async fn entered<T>(work: impl Future<Output = T>) -> T {
    work.await
}

#[cfg(test)]
mod tests;
