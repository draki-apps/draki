//! Bounded export coordinator unifying Inspector, JSON-RPC, screenshot, and session auto-exports.
//!
//! Eliminates raw per-request `std::thread::spawn` bursts and unifies concurrency enforcement
//! across `DevToolsHub`, `ControlService`, `StateService`, `DevToolsSession`, and
//! `TestRecorderGuard`. Worker threads are spawned lazily (zero threads while dormant), strictly
//! capped at `max_concurrency`, and reused across exports. Cancellation tokens propagate non-blocking
//! `Child::kill()` signals to active `ffmpeg` subprocesses so `Drop` paths never hang the UI thread.

use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use thiserror::Error;

use crate::sync::lock_or_recover;

/// Default maximum number of concurrent export jobs executed by [`ExportCoordinator`].
pub const DEFAULT_EXPORT_CONCURRENCY: usize = 1;
/// Default maximum number of queued export jobs waiting behind active jobs.
pub const DEFAULT_EXPORT_QUEUE_CAPACITY: usize = 8;

/// Error returned when submitting or awaiting work on [`ExportCoordinator`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ExportError {
    /// An exclusive export slot is already occupied by another in-flight export.
    #[error("another recording export is already in progress")]
    Busy,
    /// The bounded export queue is full.
    #[error("export queue is full (capacity {capacity})")]
    QueueFull { capacity: usize },
    /// The export job was cancelled before or during execution.
    #[error("export cancelled")]
    Cancelled,
    /// The export coordinator has been closed and no longer accepts jobs.
    #[error("export coordinator is closed")]
    Closed,
    /// Waiting for an export job exceeded the caller's bounded timeout.
    #[error("export timed out after {0:?}")]
    TimedOut(Duration),
    /// Failed to spawn a background export worker thread.
    #[error("failed to spawn export worker thread: {0}")]
    SpawnFailed(String),
    /// The export closure panicked while executing on a worker thread.
    #[error("export worker task panicked")]
    TaskPanicked,
    /// Domain/application export error returned by the export closure itself.
    #[error("{0}")]
    Failed(String),
}

struct CancelInner {
    cancelled: AtomicBool,
    children: Mutex<Vec<Weak<CancelInner>>>,
    child_process: Mutex<Option<Arc<Mutex<Option<Child>>>>>,
}

impl CancelInner {
    fn new(initially_cancelled: bool) -> Self {
        Self {
            cancelled: AtomicBool::new(initially_cancelled),
            children: Mutex::new(Vec::new()),
            child_process: Mutex::new(None),
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let proc_slot = lock_or_recover(&self.child_process).clone();
        if let Some(slot) = proc_slot
            && let Some(child) = lock_or_recover(&slot).as_mut()
        {
            // `Child::kill` delivers SIGKILL / TerminateProcess without waiting; reaping happens
            // asynchronously on the coordinator worker thread so callers (including UI `Drop`)
            // never block on subprocess teardown.
            let _ = child.kill();
        }

        let live_children: Vec<Arc<CancelInner>> = {
            let mut guard = lock_or_recover(&self.children);
            let upgraded: Vec<Arc<CancelInner>> = guard.iter().filter_map(Weak::upgrade).collect();
            guard.clear();
            upgraded
        };
        for child in live_children {
            child.cancel();
        }
    }
}

/// Hierarchical non-blocking cancellation token for export jobs and `ffmpeg` subprocesses.
#[derive(Clone)]
pub struct ExportCancelToken {
    inner: Arc<CancelInner>,
}

impl Default for ExportCancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ExportCancelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExportCancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl ExportCancelToken {
    /// Creates an uncancelled root token.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(CancelInner::new(false)),
        }
    }

    /// Creates a child token that cancels automatically when `self` is cancelled, while allowing
    /// independent cancellation of the child without affecting `self`.
    pub fn child(&self) -> Self {
        if self.is_cancelled() {
            return Self {
                inner: Arc::new(CancelInner::new(true)),
            };
        }
        let child = Arc::new(CancelInner::new(false));
        {
            let mut children = lock_or_recover(&self.inner.children);
            children.retain(|w| {
                w.upgrade()
                    .is_some_and(|c| !c.cancelled.load(Ordering::Acquire))
            });
            children.push(Arc::downgrade(&child));
        }
        if self.is_cancelled() {
            child.cancel();
        }
        Self { inner: child }
    }

    /// Signals cancellation and immediately delivers a non-blocking kill signal to any attached
    /// subprocess without waiting for process exit.
    pub fn cancel(&self) {
        self.inner.cancel();
    }

    /// Returns `true` once cancellation has been requested.
    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Acquire)
    }

    /// Attaches a shared subprocess slot so [`Self::cancel`] immediately kills the process
    /// (unblocking any full OS stdin/stderr pipes). If this token is already cancelled, kills
    /// the process before returning.
    pub(crate) fn attach_child_process(&self, slot: Arc<Mutex<Option<Child>>>) {
        *lock_or_recover(&self.inner.child_process) = Some(Arc::clone(&slot));
        if self.is_cancelled()
            && let Some(child) = lock_or_recover(&slot).as_mut()
        {
            let _ = child.kill();
        }
    }

    pub(crate) fn detach_child_process(&self) {
        *lock_or_recover(&self.inner.child_process) = None;
    }
}

#[cfg(not(target_arch = "wasm32"))]
type BoxedExportFn = Box<dyn FnOnce(&ExportCancelToken) + Send + 'static>;

#[cfg(not(target_arch = "wasm32"))]
struct ExportJob {
    cancel: ExportCancelToken,
    task: BoxedExportFn,
}

#[cfg(not(target_arch = "wasm32"))]
struct CoordinatorState {
    job_tx: Option<flume::Sender<ExportJob>>,
    job_rx: flume::Receiver<ExportJob>,
    in_flight_slots: usize,
    running_workers: usize,
    closed: bool,
    idle_waiters: Vec<flume::Sender<()>>,
}

struct CoordinatorInner {
    max_concurrency: usize,
    queue_capacity: usize,
    root_cancel: ExportCancelToken,
    active_count: AtomicUsize,
    peak_active_count: AtomicUsize,
    spawned_workers: AtomicUsize,
    #[cfg(not(target_arch = "wasm32"))]
    state: Mutex<CoordinatorState>,
}

/// Bounded export execution coordinator shared by a [`crate::DevToolsHub`] and any attached
/// JSON-RPC servers or recorder guards.
#[derive(Clone)]
pub struct ExportCoordinator {
    inner: Arc<CoordinatorInner>,
}

impl Default for ExportCoordinator {
    fn default() -> Self {
        Self::new(DEFAULT_EXPORT_CONCURRENCY, DEFAULT_EXPORT_QUEUE_CAPACITY)
    }
}

impl fmt::Debug for ExportCoordinator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExportCoordinator")
            .field("max_concurrency", &self.max_concurrency())
            .field("queue_capacity", &self.queue_capacity())
            .field("active_count", &self.active_count())
            .field("peak_active_count", &self.peak_active_count())
            .field("spawned_worker_count", &self.spawned_worker_count())
            .finish()
    }
}

/// Handle to a submitted export job awaiting its typed outcome.
pub struct ExportTicket<T> {
    reply_rx: flume::Receiver<Result<T, ExportError>>,
    cancel: ExportCancelToken,
}

impl<T> ExportTicket<T> {
    /// Cancellation token governing this specific job.
    pub fn cancel_token(&self) -> &ExportCancelToken {
        &self.cancel
    }

    /// Cancels this export job without blocking.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Blocks until the export job finishes.
    pub fn wait(self) -> Result<T, ExportError> {
        self.reply_rx.recv().unwrap_or(Err(ExportError::Closed))
    }

    /// Blocks for at most `timeout`; if the deadline expires, cancels the job non-blockingly and
    /// returns [`ExportError::TimedOut`].
    pub fn wait_timeout(self, timeout: Duration) -> Result<T, ExportError> {
        match self.reply_rx.recv_timeout(timeout) {
            Ok(res) => res,
            Err(flume::RecvTimeoutError::Timeout) => {
                self.cancel.cancel();
                Err(ExportError::TimedOut(timeout))
            }
            Err(flume::RecvTimeoutError::Disconnected) => Err(ExportError::Closed),
        }
    }

    /// Awaits completion asynchronously without parking any OS or Tokio worker thread.
    pub async fn wait_async(self) -> Result<T, ExportError> {
        self.reply_rx
            .recv_async()
            .await
            .unwrap_or(Err(ExportError::Closed))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AdmissionMode {
    /// Rejects immediately with [`ExportError::Busy`] when `in_flight_slots >= max_concurrency`.
    Exclusive,
    /// Enqueues up to `max_concurrency + queue_capacity`, rejecting overflow with
    /// [`ExportError::QueueFull`].
    Queued,
}

impl ExportCoordinator {
    /// Creates a bounded export coordinator enforcing at most `max_concurrency` concurrent jobs
    /// and `queue_capacity` queued jobs (`>= 1`). Spawns zero threads until the first job arrives.
    pub fn new(max_concurrency: usize, queue_capacity: usize) -> Self {
        let max_concurrency = max_concurrency.max(1);
        let queue_capacity = queue_capacity.max(1);
        #[cfg(not(target_arch = "wasm32"))]
        let (job_tx, job_rx) = flume::bounded(max_concurrency.saturating_add(queue_capacity));

        Self {
            inner: Arc::new(CoordinatorInner {
                max_concurrency,
                queue_capacity,
                root_cancel: ExportCancelToken::new(),
                active_count: AtomicUsize::new(0),
                peak_active_count: AtomicUsize::new(0),
                spawned_workers: AtomicUsize::new(0),
                #[cfg(not(target_arch = "wasm32"))]
                state: Mutex::new(CoordinatorState {
                    job_tx: Some(job_tx),
                    job_rx,
                    in_flight_slots: 0,
                    running_workers: 0,
                    closed: false,
                    idle_waiters: Vec::new(),
                }),
            }),
        }
    }

    /// Configured maximum number of concurrent exports.
    #[inline]
    pub fn max_concurrency(&self) -> usize {
        self.inner.max_concurrency
    }

    /// Configured maximum number of queued exports behind active exports.
    #[inline]
    pub fn queue_capacity(&self) -> usize {
        self.inner.queue_capacity
    }

    /// Number of export jobs currently executing on worker threads.
    #[inline]
    pub fn active_count(&self) -> usize {
        self.inner.active_count.load(Ordering::Acquire)
    }

    /// High-water mark of concurrent executing export jobs observed by this coordinator.
    #[inline]
    pub fn peak_active_count(&self) -> usize {
        self.inner.peak_active_count.load(Ordering::Acquire)
    }

    /// Total background OS worker threads ever spawned by this coordinator (`<= max_concurrency`).
    #[inline]
    pub fn spawned_worker_count(&self) -> usize {
        self.inner.spawned_workers.load(Ordering::Acquire)
    }

    /// Creates a child cancellation token linked to this coordinator's lifecycle.
    pub fn child_cancel_token(&self) -> ExportCancelToken {
        self.inner.root_cancel.child()
    }

    /// Signals non-blocking cancellation to all currently active and queued jobs without closing
    /// the coordinator to future submissions.
    pub fn cancel_in_flight(&self) {
        // Cancel existing children without poisoning root_cancel itself? Note: root_cancel is
        // permanently cancelled only on coordinator shutdown/drop; per-server/per-session scopes
        // cancel their own child tokens.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let children: Vec<Arc<CancelInner>> = {
                let mut guard = lock_or_recover(&self.inner.root_cancel.inner.children);
                let upgraded = guard.iter().filter_map(Weak::upgrade).collect();
                guard.clear();
                upgraded
            };
            for child in children {
                child.cancel();
            }
        }
    }

    /// Non-blockingly closes the coordinator and cancels all in-flight jobs.
    pub fn shutdown_nonblocking(&self) {
        self.inner.root_cancel.cancel();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut state = lock_or_recover(&self.inner.state);
            state.closed = true;
            state.job_tx.take();
            if state.in_flight_slots == 0 && state.running_workers == 0 {
                for waiter in state.idle_waiters.drain(..) {
                    let _ = waiter.try_send(());
                }
            }
        }
    }

    /// Waits up to `timeout` for all currently queued/active jobs to finish without cancelling them.
    /// Returns `true` if the coordinator became completely idle before `timeout` elapsed.
    pub fn wait_for_idle(&self, timeout: Duration) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = timeout;
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let rx = {
                let mut state = lock_or_recover(&self.inner.state);
                if state.in_flight_slots == 0 {
                    return true;
                }
                let (tx, rx) = flume::bounded(1);
                state.idle_waiters.push(tx);
                rx
            };
            rx.recv_timeout(timeout).is_ok()
        }
    }

    /// Awaits until all currently queued/active jobs finish without parking an OS thread.
    pub async fn wait_for_idle_async(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let rx = {
                let mut state = lock_or_recover(&self.inner.state);
                if state.in_flight_slots == 0 {
                    return;
                }
                let (tx, rx) = flume::bounded(1);
                state.idle_waiters.push(tx);
                rx
            };
            let _ = rx.recv_async().await;
        }
    }

    /// Submits an exclusive export job (failing immediately with [`ExportError::Busy`] if all
    /// `max_concurrency` worker slots are occupied) and returns an [`ExportTicket`].
    pub fn submit_exclusive<T, F>(
        &self,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<ExportTicket<T>, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        self.submit_inner(AdmissionMode::Exclusive, cancel, f)
    }

    /// Submits a serialized/queued export job (up to `queue_capacity` behind active jobs) and
    /// returns an [`ExportTicket`].
    pub fn submit_queued<T, F>(
        &self,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<ExportTicket<T>, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        self.submit_inner(AdmissionMode::Queued, cancel, f)
    }

    /// Runs an exclusive export job to completion synchronously on the coordinator worker.
    pub fn run_exclusive_blocking<T, F>(
        &self,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<T, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        self.submit_exclusive(cancel, f)?.wait()
    }

    /// Runs a queued export job to completion synchronously on the coordinator worker.
    pub fn run_queued_blocking<T, F>(
        &self,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<T, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        self.submit_queued(cancel, f)?.wait()
    }

    /// Runs an exclusive export job asynchronously on the coordinator worker without `spawn_blocking`.
    pub async fn run_exclusive_async<T, F>(
        &self,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<T, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        self.submit_exclusive(cancel, f)?.wait_async().await
    }

    /// Runs a queued export job asynchronously on the coordinator worker without `spawn_blocking`.
    pub async fn run_queued_async<T, F>(
        &self,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<T, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        self.submit_queued(cancel, f)?.wait_async().await
    }

    fn bind_cancel(&self, external: Option<ExportCancelToken>) -> ExportCancelToken {
        let root_child = self.inner.root_cancel.child();
        match external {
            None => root_child,
            Some(ext) => {
                if ext.is_cancelled() || root_child.is_cancelled() {
                    let pre_cancelled = ExportCancelToken::new();
                    pre_cancelled.cancel();
                    return pre_cancelled;
                }
                // Link both `root_cancel` and `ext` into a single leaf token so cancelling either
                // the server/session token OR the coordinator root token cancels the job.
                let leaf = ext.child();
                {
                    let mut root_children = lock_or_recover(&self.inner.root_cancel.inner.children);
                    root_children.retain(|w| {
                        w.upgrade()
                            .is_some_and(|c| !c.cancelled.load(Ordering::Acquire))
                    });
                    root_children.push(Arc::downgrade(&leaf.inner));
                }
                if self.inner.root_cancel.is_cancelled() || ext.is_cancelled() {
                    leaf.cancel();
                }
                leaf
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn submit_inner<T, F>(
        &self,
        _mode: AdmissionMode,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<ExportTicket<T>, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        let job_cancel = self.bind_cancel(cancel);
        if job_cancel.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let active = self.inner.active_count.fetch_add(1, Ordering::AcqRel) + 1;
        self.inner
            .peak_active_count
            .fetch_max(active, Ordering::AcqRel);
        let outcome = f(&job_cancel).map_err(ExportError::Failed);
        self.inner.active_count.fetch_sub(1, Ordering::AcqRel);
        let (reply_tx, reply_rx) = flume::bounded(1);
        let _ = reply_tx.try_send(outcome);
        Ok(ExportTicket {
            reply_rx,
            cancel: job_cancel,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn submit_inner<T, F>(
        &self,
        mode: AdmissionMode,
        cancel: Option<ExportCancelToken>,
        f: F,
    ) -> Result<ExportTicket<T>, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        if cancel.as_ref().is_some_and(ExportCancelToken::is_cancelled) {
            return Err(ExportError::Cancelled);
        }

        let mut state = lock_or_recover(&self.inner.state);
        if state.closed {
            return Err(ExportError::Closed);
        }

        let slot_cap = match mode {
            AdmissionMode::Exclusive => self.inner.max_concurrency,
            AdmissionMode::Queued => self
                .inner
                .max_concurrency
                .saturating_add(self.inner.queue_capacity),
        };
        if state.in_flight_slots >= slot_cap {
            return Err(match mode {
                AdmissionMode::Exclusive => ExportError::Busy,
                AdmissionMode::Queued => ExportError::QueueFull {
                    capacity: self.inner.queue_capacity,
                },
            });
        }

        let job_cancel = self.bind_cancel(cancel);
        if job_cancel.is_cancelled() {
            return Err(ExportError::Cancelled);
        }

        state.in_flight_slots += 1;

        if state.running_workers < self.inner.max_concurrency
            && state.running_workers < state.in_flight_slots
        {
            let worker_idx = self.inner.spawned_workers.load(Ordering::Acquire);
            let inner_for_worker = Arc::clone(&self.inner);
            let rx_for_worker = state.job_rx.clone();
            match std::thread::Builder::new()
                .name(format!("draki-devtools-export-{worker_idx}"))
                .spawn(move || run_export_worker(inner_for_worker, rx_for_worker))
            {
                Ok(_) => {
                    state.running_workers += 1;
                    self.inner.spawned_workers.fetch_add(1, Ordering::AcqRel);
                }
                Err(err) => {
                    if state.running_workers == 0 {
                        state.in_flight_slots -= 1;
                        return Err(ExportError::SpawnFailed(err.to_string()));
                    }
                    eprintln!(
                        "[draki-devtools] warning: export coordinator degraded to {} workers: {err}",
                        state.running_workers
                    );
                }
            }
        }

        self.enqueue_with_post_release(&mut state, job_cancel, f)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn enqueue_with_post_release<T, F>(
        &self,
        state: &mut CoordinatorState,
        cancel: ExportCancelToken,
        f: F,
    ) -> Result<ExportTicket<T>, ExportError>
    where
        T: Send + 'static,
        F: FnOnce(&ExportCancelToken) -> Result<T, String> + Send + 'static,
    {
        let (reply_tx, reply_rx) = flume::bounded(1);
        let inner = Arc::clone(&self.inner);
        let cancel_for_ticket = cancel.clone();
        let job = ExportJob {
            cancel,
            task: Box::new(move |token| {
                let active = inner.active_count.fetch_add(1, Ordering::AcqRel) + 1;
                inner.peak_active_count.fetch_max(active, Ordering::AcqRel);

                let outcome = if token.is_cancelled() {
                    Err(ExportError::Cancelled)
                } else {
                    match catch_unwind(AssertUnwindSafe(|| f(token))) {
                        Ok(Ok(val)) => Ok(val),
                        Ok(Err(msg)) => Err(ExportError::Failed(msg)),
                        Err(_) => Err(ExportError::TaskPanicked),
                    }
                };

                inner.active_count.fetch_sub(1, Ordering::AcqRel);
                release_job_slot(&inner);
                let _ = reply_tx.try_send(outcome);
            }),
        };

        let Some(ref tx) = state.job_tx else {
            state.in_flight_slots = state.in_flight_slots.saturating_sub(1);
            return Err(ExportError::Closed);
        };
        if tx.try_send(job).is_err() {
            state.in_flight_slots = state.in_flight_slots.saturating_sub(1);
            return Err(ExportError::Closed);
        }

        Ok(ExportTicket {
            reply_rx,
            cancel: cancel_for_ticket,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn release_job_slot(inner: &CoordinatorInner) {
    let mut state = lock_or_recover(&inner.state);
    state.in_flight_slots = state.in_flight_slots.saturating_sub(1);
    if state.in_flight_slots == 0 {
        for waiter in state.idle_waiters.drain(..) {
            let _ = waiter.try_send(());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run_export_worker(inner: Arc<CoordinatorInner>, rx: flume::Receiver<ExportJob>) {
    while let Ok(job) = rx.recv() {
        (job.task)(&job.cancel);
    }
    let mut state = lock_or_recover(&inner.state);
    state.running_workers = state.running_workers.saturating_sub(1);
    if state.in_flight_slots == 0 && state.running_workers == 0 {
        for waiter in state.idle_waiters.drain(..) {
            let _ = waiter.try_send(());
        }
    }
}

impl Drop for CoordinatorInner {
    fn drop(&mut self) {
        self.root_cancel.cancel();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::Barrier;

    struct SignalOnDrop(flume::Sender<()>);

    impl Drop for SignalOnDrop {
        fn drop(&mut self) {
            let _ = self.0.try_send(());
        }
    }

    #[test]
    fn coordinator_enforces_concurrency_cap_reuses_workers_and_recovers_after_panic() {
        // 1. Dormant coordinator spawns zero OS threads until work arrives.
        let serial = ExportCoordinator::new(1, 24);
        assert_eq!(serial.spawned_worker_count(), 0);
        assert_eq!(serial.active_count(), 0);

        // 16 concurrent callers submit queued jobs simultaneously; peak active concurrency and
        // total spawned OS workers must both stay strictly at 1 (no thread burst).
        let caller_count = 16usize;
        let start_barrier = Arc::new(Barrier::new(caller_count));
        let observed_active = Arc::new(AtomicUsize::new(0));
        let observed_peak = Arc::new(AtomicUsize::new(0));

        let mut handles = Vec::with_capacity(caller_count);
        for idx in 0..caller_count {
            let coord = serial.clone();
            let barrier = Arc::clone(&start_barrier);
            let active = Arc::clone(&observed_active);
            let peak = Arc::clone(&observed_peak);
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                coord
                    .run_queued_blocking(None, move |_cancel| {
                        let cur = active.fetch_add(1, Ordering::AcqRel) + 1;
                        peak.fetch_max(cur, Ordering::AcqRel);
                        std::thread::yield_now();
                        active.fetch_sub(1, Ordering::AcqRel);
                        Ok(idx * 2)
                    })
                    .expect("queued job succeeds")
            }));
        }

        let mut results: Vec<usize> = handles
            .into_iter()
            .map(|h| h.join().expect("join caller"))
            .collect();
        results.sort_unstable();
        let expected: Vec<usize> = (0..caller_count).map(|i| i * 2).collect();
        assert_eq!(results, expected);
        assert_eq!(observed_peak.load(Ordering::Acquire), 1);
        assert_eq!(serial.peak_active_count(), 1);
        assert_eq!(serial.spawned_worker_count(), 1);

        // 2. Generalize to max_concurrency = 2 with a 2-party rendezvous proving exact bound = 2.
        let dual = ExportCoordinator::new(2, 16);
        let pair_barrier = Arc::new(Barrier::new(2));
        let b1 = Arc::clone(&pair_barrier);
        let b2 = Arc::clone(&pair_barrier);
        let t1 = dual
            .submit_queued(None, move |_cancel| {
                b1.wait();
                Ok(10_u32)
            })
            .expect("submit dual 1");
        let t2 = dual
            .submit_queued(None, move |_cancel| {
                b2.wait();
                Ok(20_u32)
            })
            .expect("submit dual 2");
        assert_eq!(t1.wait(), Ok(10));
        assert_eq!(t2.wait(), Ok(20));
        assert_eq!(dual.peak_active_count(), 2);
        assert_eq!(dual.spawned_worker_count(), 2);

        // 3. Panicking task surfaces TaskPanicked and releases the slot so subsequent jobs succeed.
        let panic_res: Result<(), ExportError> =
            serial.run_exclusive_blocking(None, |_cancel| panic!("simulated export crash"));
        assert_eq!(panic_res, Err(ExportError::TaskPanicked));
        assert_eq!(serial.active_count(), 0);
        assert_eq!(
            serial.run_exclusive_blocking(None, |_cancel| Ok("recovered")),
            Ok("recovered")
        );
        assert_eq!(serial.spawned_worker_count(), 1);
    }

    #[test]
    fn coordinator_enforces_exclusive_busy_queue_full_cancellation_and_nonblocking_shutdown() {
        let coord = ExportCoordinator::new(1, 2);
        let (entered_tx, entered_rx) = flume::bounded(1);
        let (release_tx, release_rx) = flume::bounded(1);
        let _unblock_guard = SignalOnDrop(release_tx.clone());

        let running = coord
            .submit_exclusive(None, move |_cancel| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                Ok("first")
            })
            .expect("submit initial exclusive job");
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker entered");

        // Second exclusive submission fails fast with Busy.
        assert_eq!(
            coord.submit_exclusive(None, |_cancel| Ok("dup")).err(),
            Some(ExportError::Busy)
        );

        // Queued capacity = 2 accepts 2 waiting jobs and rejects the 3rd with QueueFull { capacity: 2 }.
        let q1 = coord
            .submit_queued(None, |_cancel| Ok(1_u32))
            .expect("queue slot 1");
        let q2_cancel = ExportCancelToken::new();
        let q2 = coord
            .submit_queued(Some(q2_cancel.clone()), |_cancel| Ok(2_u32))
            .expect("queue slot 2");
        assert_eq!(
            coord.submit_queued(None, |_cancel| Ok(3_u32)).err(),
            Some(ExportError::QueueFull { capacity: 2 })
        );

        // Cancelling q2 before it starts yields ExportError::Cancelled once drained.
        q2_cancel.cancel();
        let _ = release_tx.try_send(());
        assert_eq!(running.wait(), Ok("first"));
        assert_eq!(q1.wait(), Ok(1));
        assert_eq!(q2.wait(), Err(ExportError::Cancelled));
        assert!(coord.wait_for_idle(Duration::from_secs(2)));

        // Non-blocking shutdown rejects future work with ExportError::Closed.
        coord.shutdown_nonblocking();
        assert_eq!(
            coord.submit_queued(None, |_cancel| Ok(())).err(),
            Some(ExportError::Closed)
        );
    }

    #[test]
    fn coordinator_propagates_failed_errors_wait_timeout_and_cancel_in_flight() {
        let coord = ExportCoordinator::new(1, 4);

        // 1. Domain Err(String) maps to ExportError::Failed and releases the worker slot.
        let err_res: Result<(), ExportError> =
            coord.run_exclusive_blocking(None, |_cancel| Err("disk quota exceeded".into()));
        assert_eq!(
            err_res,
            Err(ExportError::Failed("disk quota exceeded".into()))
        );
        assert_eq!(coord.active_count(), 0);

        // 2. wait_timeout returns TimedOut and cancels the job's token non-blockingly.
        let (entered_tx, entered_rx) = flume::bounded(1);
        let (cancelled_tx, cancelled_rx) = flume::bounded(1);
        let timed_ticket: ExportTicket<()> = coord
            .submit_exclusive(None, move |cancel| {
                let _ = entered_tx.send(());
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                let _ = cancelled_tx.send(cancel.is_cancelled());
                Err("aborted".into())
            })
            .expect("submit timed job");
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("timed job entered");
        let budget = Duration::from_millis(30);
        assert_eq!(
            timed_ticket.wait_timeout(budget),
            Err(ExportError::TimedOut(budget))
        );
        assert_eq!(
            cancelled_rx.recv_timeout(Duration::from_secs(2)),
            Ok(true),
            "wait_timeout must cancel the ticket token on expiry"
        );
        assert!(coord.wait_for_idle(Duration::from_secs(2)));

        // 3. cancel_in_flight cancels active + queued jobs while keeping coordinator open.
        let (in_tx, in_rx) = flume::bounded(1);
        let active: ExportTicket<()> = coord
            .submit_exclusive(None, move |cancel| {
                let _ = in_tx.send(());
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err("cancelled active".into())
            })
            .expect("submit active");
        in_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("active running");
        let queued = coord
            .submit_queued(None, |_cancel| Ok("should not run"))
            .expect("submit queued");

        coord.cancel_in_flight();
        assert_eq!(
            active.wait(),
            Err(ExportError::Failed("cancelled active".into()))
        );
        assert_eq!(queued.wait(), Err(ExportError::Cancelled));
        assert_eq!(
            coord.run_queued_blocking(None, |_cancel| Ok("still-open")),
            Ok("still-open")
        );
    }

    #[cfg(unix)]
    #[test]
    fn cancel_token_isolates_children_and_kills_attached_child_process_without_blocking() {
        use std::os::unix::process::ExitStatusExt;

        struct ChildReapGuard(Arc<Mutex<Option<Child>>>);
        impl Drop for ChildReapGuard {
            fn drop(&mut self) {
                if let Some(mut child) = lock_or_recover(&self.0).take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }

        // 1. Cancelling a child token does not cancel its parent or sibling tokens.
        let root = ExportCancelToken::new();
        let isolated_child = root.child();
        let leaf = root.child();
        isolated_child.cancel();
        assert!(isolated_child.is_cancelled());
        assert!(!root.is_cancelled());
        assert!(!leaf.is_cancelled());

        // 2. Parent cancellation immediately SIGKILLs attached subprocess without blocking.
        let child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn sleep subprocess");
        #[cfg(feature = "server")]
        let pid = {
            let pid = child.id();
            assert!(crate::registry::is_pid_alive(pid));
            pid
        };

        let slot = Arc::new(Mutex::new(Some(child)));
        let _reap_guard = ChildReapGuard(Arc::clone(&slot));
        leaf.attach_child_process(Arc::clone(&slot));

        let t0 = std::time::Instant::now();
        root.cancel();
        let cancel_elapsed = t0.elapsed();
        assert!(
            cancel_elapsed < Duration::from_millis(250),
            "ExportCancelToken::cancel() must not block, took {cancel_elapsed:?}"
        );
        assert!(leaf.is_cancelled());

        let mut taken = lock_or_recover(&slot).take().expect("child still in slot");
        let status = taken.wait().expect("reap killed child");
        assert_eq!(status.signal(), Some(9), "expected SIGKILL (9)");
        #[cfg(feature = "server")]
        assert!(!crate::registry::is_pid_alive(pid));

        // 3. Attaching a subprocess to an already-cancelled token kills it immediately.
        let late_child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn late sleep subprocess");
        let late_slot = Arc::new(Mutex::new(Some(late_child)));
        let _late_reap_guard = ChildReapGuard(Arc::clone(&late_slot));
        leaf.attach_child_process(Arc::clone(&late_slot));
        let mut late_taken = lock_or_recover(&late_slot)
            .take()
            .expect("late child still in slot");
        let late_status = late_taken.wait().expect("reap late killed child");
        assert_eq!(late_status.signal(), Some(9));
    }
}
