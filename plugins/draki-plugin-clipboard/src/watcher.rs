use std::sync::Arc;
use std::time::Duration;

use draki_runtime::AppHandle;

use crate::{ClipboardBackend, ClipboardError};

/// Observer notified when [`ClipboardWatcher`] detects updated clipboard text.
pub trait ClipboardListener: Send + Sync {
    fn on_change(&self, text: &str);
}

impl<L: ClipboardListener + ?Sized> ClipboardListener for Arc<L> {
    fn on_change(&self, text: &str) {
        (**self).on_change(text);
    }
}

/// Null Object [`ClipboardListener`] that discards change notifications.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyClipboardListener;

impl ClipboardListener for DummyClipboardListener {
    fn on_change(&self, _text: &str) {}
}

/// RAII background clipboard polling watcher with immediate bounded-channel shutdown.
pub struct ClipboardWatcher {
    stop_tx: flume::Sender<()>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<()>>,
}

impl ClipboardWatcher {
    /// Starts polling `backend` every `poll_interval`, emitting `("clipboard", "changed", text)`
    /// events into `handle` and notifying `listener` whenever clipboard text changes.
    pub fn start<B, L>(
        backend: Arc<B>,
        listener: Arc<L>,
        handle: AppHandle,
        poll_interval: Duration,
    ) -> Result<Self, ClipboardError>
    where
        B: ClipboardBackend + ?Sized + 'static,
        L: ClipboardListener + ?Sized + 'static,
    {
        if poll_interval.is_zero() {
            return Err(ClipboardError::InvalidPollInterval);
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = (backend, listener, handle);
            Err(ClipboardError::Unsupported(
                "background clipboard watcher requires native OS threads".to_string(),
            ))
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let (stop_tx, stop_rx) = flume::bounded::<()>(1);
            let (ready_tx, ready_rx) = flume::bounded::<()>(1);
            let parent_hub = draki_runtime::mock_io::scoped_hub();

            let worker = std::thread::Builder::new()
                .name("draki-clipboard-watcher".to_string())
                .spawn(move || {
                    let _hub_guard = parent_hub.map(draki_runtime::mock_io::install_scoped);
                    let mut last_seen = backend.peek_text().ok();
                    let _ = ready_tx.try_send(());
                    loop {
                        match stop_rx.recv_timeout(poll_interval) {
                            Ok(()) | Err(flume::RecvTimeoutError::Disconnected) => break,
                            Err(flume::RecvTimeoutError::Timeout) => match backend.peek_text() {
                                Ok(text) if last_seen.as_deref() != Some(text.as_str()) => {
                                    listener.on_change(&text);
                                    let _ = handle.emit_plugin_event(
                                        "clipboard",
                                        "changed",
                                        text.as_str(),
                                    );
                                    last_seen = Some(text);
                                }
                                Ok(_) => {}
                                Err(ClipboardError::Empty) => {
                                    last_seen = None;
                                }
                                Err(_) => {
                                    // Preserve `last_seen` on transient occupation/backend errors
                                    // so recovering access does not re-emit duplicate change events.
                                }
                            },
                        }
                    }
                })
                .map_err(ClipboardError::ThreadSpawn)?;

            // Wait briefly for fast baseline capture while bounding slow pasteboard owners (<50ms).
            let _ = ready_rx.recv_timeout(Duration::from_millis(50));

            Ok(Self {
                stop_tx,
                worker: Some(worker),
            })
        }
    }

    /// Signals the watcher thread to exit immediately and joins it.
    pub fn stop(&mut self) {
        let _ = self.stop_tx.try_send(());
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}
