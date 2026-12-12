//! Bridge GPUI async tasks to a dedicated Tokio runtime.

use std::future::Future;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn init() {
    RUNTIME.get_or_init(|| {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 4))
            .unwrap_or(2);
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .max_blocking_threads(16)
            .enable_all()
            .thread_name("photonix-tokio")
            .build()
            .expect("tokio runtime")
    });
}

pub fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME
        .get()
        .expect("async_util::init must run before GPUI tasks")
}

pub async fn sleep(duration: Duration) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    runtime().spawn(async move {
        tokio::time::sleep(duration).await;
        let _ = tx.send(());
    });
    let _ = rx.await;
}

pub async fn yield_now() {
    run(async {
        tokio::task::yield_now().await;
    })
    .await;
}

pub async fn run<F, T>(future: F) -> T
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    runtime().spawn(async move {
        let _ = tx.send(future.await);
    });
    rx.await
        .unwrap_or_else(|_| panic!("tokio task dropped before completing"))
}

/// Run CPU-bound work on the blocking pool so search/count never stalls the async runtime.
pub async fn run_blocking<F, T>(f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    runtime().spawn_blocking(move || {
        let _ = tx.send(f());
    });
    rx.await
        .unwrap_or_else(|_| panic!("blocking task dropped before completing"))
}

pub fn spawn<F>(future: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    runtime().spawn(future);
}

/// Capture current logging scope for use inside spawned tasks.
pub fn capture_log_scope() -> photonix_logging::LogScope {
    photonix_logging::current_scope()
}

/// Re-enter a captured scope on a worker thread or async task.
pub fn enter_log_scope(scope: photonix_logging::LogScope) -> photonix_logging::ScopeGuard {
    photonix_logging::enter_scope(scope)
}

/// Spawn a std thread with logging scope (file watch debounce, LSP, loaders).
pub fn spawn_thread_logged(
    scope: photonix_logging::LogScope,
    name: impl Into<String>,
    f: impl FnOnce() + Send + 'static,
) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _guard = enter_log_scope(scope);
            f();
        })
        .expect("spawn logged thread");
}

/// Blocking `mpsc::recv` on a worker thread (LSP / RPC — no timer polling).
pub async fn recv_mpsc<T: Send + 'static>(rx: mpsc::Receiver<T>) -> Option<T> {
    run_blocking(move || rx.recv().ok()).await
}

/// Blocking `mpsc::recv` without spinning the async runtime (file-load event path).
pub async fn recv_mpsc_blocked<T: Send + 'static>(rx: &Arc<Mutex<mpsc::Receiver<T>>>) -> Option<T> {
    let rx = Arc::clone(rx);
    run_blocking(move || rx.lock().ok()?.recv().ok()).await
}

/// Wait for the next file-load event on a multiplexed channel (blocking recv, no CPU spin).
pub async fn wait_load_event<T: Send + 'static>(rx: &Arc<Mutex<mpsc::Receiver<T>>>) -> Option<T> {
    recv_mpsc_blocked(rx).await
}

#[derive(Debug)]
pub enum LoadChannelMsg<FS, P, D> {
    FirstScreen(FS),
    Progress(P),
    Done(D),
}

/// Legacy tri-channel wait — delegates to blocking recv on each channel.
pub async fn wait_load_channels<FS, P, D>(
    first_screen_rx: &Arc<Mutex<mpsc::Receiver<FS>>>,
    progress_rx: &Arc<Mutex<mpsc::Receiver<P>>>,
    done_rx: &Arc<Mutex<mpsc::Receiver<D>>>,
) -> Option<LoadChannelMsg<FS, P, D>>
where
    FS: Send + 'static,
    P: Send + 'static,
    D: Send + 'static,
{
    // Poll channels in priority order; every path returns, so no loop is needed.
    if let Some(value) = recv_mpsc_blocked(first_screen_rx).await {
        return Some(LoadChannelMsg::FirstScreen(value));
    }
    if let Some(value) = recv_mpsc_blocked(progress_rx).await {
        return Some(LoadChannelMsg::Progress(value));
    }
    if let Some(value) = recv_mpsc_blocked(done_rx).await {
        return Some(LoadChannelMsg::Done(value));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn yield_now_returns_without_fixed_delay() {
        init();
        let start = std::time::Instant::now();
        yield_now().await;
        let cap_ms = if cfg!(debug_assertions) { 500 } else { 50 };
        assert!(start.elapsed() < Duration::from_millis(cap_ms));
    }

    #[tokio::test]
    async fn recv_mpsc_blocked_returns_without_polling_delay() {
        init();
        let (tx, rx) = mpsc::channel::<i32>();
        let shared = Arc::new(Mutex::new(rx));
        tx.send(42).unwrap();
        drop(tx);
        let started = std::time::Instant::now();
        let msg = recv_mpsc_blocked(&shared).await;
        assert_eq!(msg, Some(42));
        let cap_ms = if cfg!(debug_assertions) { 2000 } else { 200 };
        assert!(
            started.elapsed() < Duration::from_millis(cap_ms),
            "recv_mpsc_blocked took {:?}",
            started.elapsed()
        );
    }
}
