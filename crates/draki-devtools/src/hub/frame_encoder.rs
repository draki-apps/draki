//! Lazy bounded background worker offloading HiDPI RGBA downsampling, PNG compression, and
//! Base64 encoding off native UI threads (`GPUI` / `Iced`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;

use crate::compositor::{downsample_rgba, encode_rgba_to_png};
use crate::hub::DevToolsHub;

#[cfg(not(target_arch = "wasm32"))]
const MAX_IN_FLIGHT_RAW_FRAMES: usize = 8;
#[cfg(not(target_arch = "wasm32"))]
const ENCODER_CHANNEL_CAPACITY: usize = 24;
#[cfg(not(target_arch = "wasm32"))]
const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(not(target_arch = "wasm32"))]
enum FrameEncodeJob {
    Frame {
        hub: Weak<DevToolsHub>,
        session_id: u64,
        window_label: String,
        width: u32,
        height: u32,
        scale_factor: f32,
        rgba: Vec<u8>,
    },
    Flush {
        ack: flume::Sender<()>,
    },
}

#[derive(Default)]
pub(super) struct FrameEncoderQueue {
    #[cfg(not(target_arch = "wasm32"))]
    tx: OnceLock<flume::Sender<FrameEncodeJob>>,
    in_flight: Arc<AtomicUsize>,
}

impl FrameEncoderQueue {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            tx: OnceLock::new(),
            in_flight: Arc::new(AtomicUsize::new(0)),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sender(&self) -> Option<&flume::Sender<FrameEncodeJob>> {
        if let Some(tx) = self.tx.get() {
            return Some(tx);
        }
        let (tx, rx) = flume::bounded::<FrameEncodeJob>(ENCODER_CHANNEL_CAPACITY);
        let in_flight = Arc::clone(&self.in_flight);
        let spawned = std::thread::Builder::new()
            .name("draki-devtools-frame-enc".to_string())
            .spawn(move || {
                run_encoder_loop(rx, in_flight);
            });
        if spawned.is_err() {
            return None;
        }
        let _ = self.tx.set(tx);
        self.tx.get()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn submit_rgba_scaled(
        &self,
        hub: &DevToolsHub,
        session_id: u64,
        window_label: String,
        width: u32,
        height: u32,
        scale_factor: f32,
        rgba: Vec<u8>,
    ) {
        let expected_bytes = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if width == 0 || height == 0 || expected_bytes == 0 || rgba.len() < expected_bytes {
            return;
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = session_id;
            encode_and_commit_frame(
                hub,
                session_id,
                &window_label,
                width,
                height,
                scale_factor,
                &rgba[..expected_bytes],
            );
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(hub_weak) = hub.upgrade_arc().map(|arc| Arc::downgrade(&arc)) else {
                encode_and_commit_frame(
                    hub,
                    session_id,
                    &window_label,
                    width,
                    height,
                    scale_factor,
                    &rgba[..expected_bytes],
                );
                return;
            };

            if self.in_flight.load(Ordering::Acquire) >= MAX_IN_FLIGHT_RAW_FRAMES {
                return;
            }
            let Some(tx) = self.sender() else {
                encode_and_commit_frame(
                    hub,
                    session_id,
                    &window_label,
                    width,
                    height,
                    scale_factor,
                    &rgba[..expected_bytes],
                );
                return;
            };

            self.in_flight.fetch_add(1, Ordering::AcqRel);
            let job = FrameEncodeJob::Frame {
                hub: hub_weak,
                session_id,
                window_label,
                width,
                height,
                scale_factor,
                rgba,
            };
            if tx.try_send(job).is_err() {
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    /// Waits until all previously submitted off-thread frames have been encoded and committed.
    ///
    /// Zero-cost no-op (single `OnceLock` / atomic load) when no off-thread frames are in flight.
    pub(super) fn flush(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(tx) = self.tx.get() else {
                return;
            };
            if self.in_flight.load(Ordering::Acquire) == 0 {
                return;
            }
            let (ack_tx, ack_rx) = flume::bounded(1);
            if tx
                .send_timeout(FrameEncodeJob::Flush { ack: ack_tx }, FLUSH_TIMEOUT)
                .is_ok()
            {
                let _ = ack_rx.recv_timeout(FLUSH_TIMEOUT);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run_encoder_loop(rx: flume::Receiver<FrameEncodeJob>, in_flight: Arc<AtomicUsize>) {
    struct InFlightDecGuard<'a>(&'a AtomicUsize);
    impl Drop for InFlightDecGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    while let Ok(job) = rx.recv() {
        match job {
            FrameEncodeJob::Frame {
                hub,
                session_id,
                window_label,
                width,
                height,
                scale_factor,
                rgba,
            } => {
                let _dec = InFlightDecGuard(&in_flight);
                let Some(hub) = hub.upgrade() else {
                    continue;
                };
                if !hub.is_recording() || hub.recording_session_id() != session_id {
                    continue;
                }
                let expected = (width as usize)
                    .saturating_mul(height as usize)
                    .saturating_mul(4);
                if rgba.len() < expected {
                    continue;
                }
                encode_and_commit_frame(
                    &hub,
                    session_id,
                    &window_label,
                    width,
                    height,
                    scale_factor,
                    &rgba[..expected],
                );
            }
            FrameEncodeJob::Flush { ack } => {
                let _ = ack.try_send(());
            }
        }
    }
}

fn encode_and_commit_frame(
    hub: &DevToolsHub,
    session_id: u64,
    window_label: &str,
    width: u32,
    height: u32,
    scale_factor: f32,
    rgba: &[u8],
) {
    let scale = if scale_factor.is_finite() && scale_factor >= 1.0 {
        scale_factor
    } else {
        1.0
    };
    let (out_w, out_h, png_res) = if scale > 1.05 {
        let dst_w = ((width as f32) / scale).round().max(1.0) as u32;
        let dst_h = ((height as f32) / scale).round().max(1.0) as u32;
        match downsample_rgba(width, height, rgba, dst_w, dst_h) {
            Ok(downsampled) => (dst_w, dst_h, encode_rgba_to_png(dst_w, dst_h, &downsampled)),
            Err(_) => return,
        }
    } else {
        (width, height, encode_rgba_to_png(width, height, rgba))
    };
    let Ok(png_bytes) = png_res else {
        return;
    };
    if !hub.is_recording() || hub.recording_session_id() != session_id {
        return;
    }
    hub.set_window_screenshot_png(window_label, png_bytes.clone());
    let png_base64 = BASE64_STANDARD.encode(&png_bytes);
    hub.push_encoded_recorder_frame_for_session(session_id, out_w, out_h, png_base64);
}
