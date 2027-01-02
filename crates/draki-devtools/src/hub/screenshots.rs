//! Cohesive window screenshot cache, fallback handler, and bounded on-demand poller queue.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::sync::lock_or_recover;

#[cfg(not(target_arch = "wasm32"))]
const MAX_PENDING_SCREENSHOT_REQUESTS: usize = 16;

pub(super) type ScreenshotHandler = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

/// On-demand screenshot request dispatched to a live window poller.
pub struct PendingScreenshotRequest {
    pub window_label: String,
    pub(super) reply_tx: flume::Sender<Result<Vec<u8>, String>>,
}

impl PendingScreenshotRequest {
    /// Delivers the captured PNG bytes (or capture error) back to the waiting RPC client.
    pub fn respond(self, result: Result<Vec<u8>, String>) {
        let _ = self.reply_tx.try_send(result);
    }

    pub(super) fn is_disconnected(&self) -> bool {
        self.reply_tx.is_disconnected()
    }
}

/// Resolved screenshot target plus the optional live-poller reply channel.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct ScreenshotPlan {
    pub(super) explicit: bool,
    pub(super) target: String,
    pub(super) window_known: bool,
    pub(super) reply_rx: Option<flume::Receiver<Result<Vec<u8>, String>>>,
}

/// Error returned by [`super::DevToolsHub::request_screenshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenshotRequestError {
    WindowNotFound(String),
    Unavailable(String),
}

impl ScreenshotRequestError {
    pub fn message(&self) -> &str {
        match self {
            Self::WindowNotFound(msg) | Self::Unavailable(msg) => msg.as_str(),
        }
    }
}

pub(super) struct ScreenshotStore {
    latest_window_pngs: Mutex<BTreeMap<String, Vec<u8>>>,
    requests: Mutex<VecDeque<PendingScreenshotRequest>>,
    /// Mirror of `requests.len()` so dormant ticks skip the mutex entirely.
    pending_count: AtomicUsize,
    handler: Mutex<Option<ScreenshotHandler>>,
}

impl ScreenshotStore {
    pub(super) fn new() -> Self {
        Self {
            latest_window_pngs: Mutex::new(BTreeMap::new()),
            requests: Mutex::new(VecDeque::new()),
            pending_count: AtomicUsize::new(0),
            handler: Mutex::new(None),
        }
    }

    pub(super) fn set_window_png(&self, label: String, png_bytes: Vec<u8>) {
        lock_or_recover(&self.latest_window_pngs).insert(label, png_bytes);
    }

    pub(super) fn remove_window_png(&self, label: &str) {
        lock_or_recover(&self.latest_window_pngs).remove(label);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn contains_window_png(&self, label: &str) -> bool {
        lock_or_recover(&self.latest_window_pngs).contains_key(label)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn get_window_png(&self, label: &str) -> Option<Vec<u8>> {
        lock_or_recover(&self.latest_window_pngs)
            .get(label)
            .cloned()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn first_window_png(&self) -> Option<Vec<u8>> {
        lock_or_recover(&self.latest_window_pngs)
            .values()
            .next()
            .cloned()
    }

    pub(super) fn set_handler(&self, handler: ScreenshotHandler) {
        *lock_or_recover(&self.handler) = Some(handler);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn handler(&self) -> Option<ScreenshotHandler> {
        lock_or_recover(&self.handler).clone()
    }

    pub(super) fn has_pending_requests(&self) -> bool {
        if self.pending_count.load(Ordering::Acquire) == 0 {
            return false;
        }
        let mut queue = lock_or_recover(&self.requests);
        queue.retain(|req| !req.is_disconnected());
        self.pending_count.store(queue.len(), Ordering::Release);
        !queue.is_empty()
    }

    pub(super) fn drain_for_window(&self, label: &str) -> Vec<PendingScreenshotRequest> {
        if self.pending_count.load(Ordering::Acquire) == 0 {
            return Vec::new();
        }
        let mut queue = lock_or_recover(&self.requests);
        let mut mine = Vec::new();
        let mut rest = VecDeque::with_capacity(queue.len());
        while let Some(req) = queue.pop_front() {
            if req.is_disconnected() {
                continue;
            }
            if req.window_label == label {
                mine.push(req);
            } else {
                rest.push_back(req);
            }
        }
        *queue = rest;
        self.pending_count.store(queue.len(), Ordering::Release);
        mine
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn enqueue_request(
        &self,
        target: String,
    ) -> flume::Receiver<Result<Vec<u8>, String>> {
        let (reply_tx, reply_rx) = flume::bounded(1);
        let mut queue = lock_or_recover(&self.requests);
        queue.retain(|req| !req.is_disconnected());
        while queue.len() >= MAX_PENDING_SCREENSHOT_REQUESTS {
            queue.pop_front();
        }
        queue.push_back(PendingScreenshotRequest {
            window_label: target,
            reply_tx,
        });
        self.pending_count.store(queue.len(), Ordering::Release);
        reply_rx
    }

    #[cfg(test)]
    pub(super) fn pending_count(&self) -> usize {
        self.pending_count.load(Ordering::Acquire)
    }
}
