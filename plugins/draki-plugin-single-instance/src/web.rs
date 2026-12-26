//! Browser `localStorage` tab-lease and `BroadcastChannel` single-instance coordination.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;

#[cfg(not(target_arch = "wasm32"))]
use draki_runtime::WindowCommand;
use draki_runtime::AppHandle;
use serde::{Deserialize, Serialize};

#[cfg(not(target_arch = "wasm32"))]
use crate::{EVENT_SECOND_INSTANCE, PLUGIN_NAME};
use crate::{
    SecondInstanceListener, SecondInstancePayload, SingleInstanceError, validate_app_id,
};

/// Default browser tab lease duration in milliseconds.
pub const DEFAULT_WEB_LEASE_TTL_MS: u64 = 15_000;

/// Channel and `localStorage` prefix used by [`WebSingleInstanceCoordinator`].
pub const WEB_CHANNEL_PREFIX: &str = "draki:single-instance:";

const WEB_LEASE_KEY_SUFFIX: &str = ":lease";
const MAX_WEB_PAYLOAD_BYTES: usize = 64 * 1024;

static NEXT_WEB_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Serializable lease record written to `window.localStorage` (or in-memory state on native tests).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebInstanceLease {
    pub instance_id: String,
    pub expires_at_ms: u64,
}

#[cfg(not(target_arch = "wasm32"))]
struct PrimaryWebTarget {
    instance_id: String,
    handle: AppHandle,
    listener: Arc<dyn SecondInstanceListener>,
    focus_on_second_instance: bool,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct NativeWebCoordinatorState {
    lease: Option<WebInstanceLease>,
    primary_target: Option<PrimaryWebTarget>,
    forwarded_payloads: Vec<SecondInstancePayload>,
}

#[cfg(not(target_arch = "wasm32"))]
impl std::fmt::Debug for NativeWebCoordinatorState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeWebCoordinatorState")
            .field("lease", &self.lease)
            .field("has_primary_target", &self.primary_target.is_some())
            .field("forwarded_count", &self.forwarded_payloads.len())
            .finish()
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_channel {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use draki_runtime::{AppHandle, WindowCommand};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    use crate::{
        EVENT_SECOND_INSTANCE, PLUGIN_NAME, SecondInstanceListener, SecondInstancePayload,
        SingleInstanceError,
    };

    struct ActiveWebChannel {
        channel: web_sys::BroadcastChannel,
        _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    }

    static NEXT_CHANNEL_HANDLE: AtomicU64 = AtomicU64::new(1);

    thread_local! {
        // `web_sys::BroadcastChannel` and JS closures are `!Send` on wasm32. Storing them in
        // single-threaded thread-local storage keeps `WebSingleInstanceGuard: Send + Sync`
        // without requiring any `unsafe impl Send`.
        static ACTIVE_WEB_CHANNELS: RefCell<HashMap<u64, ActiveWebChannel>> =
            RefCell::new(HashMap::new());
    }

    pub(super) fn open_primary_channel(
        channel_name: &str,
        handle: AppHandle,
        listener: Arc<dyn SecondInstanceListener>,
        focus_on_second_instance: bool,
    ) -> Result<u64, SingleInstanceError> {
        let channel = web_sys::BroadcastChannel::new(channel_name).map_err(|err| {
            SingleInstanceError::IpcFailed {
                message: format!("failed to create BroadcastChannel `{channel_name}`: {err:?}"),
            }
        })?;

        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |event: web_sys::MessageEvent| {
                let Some(raw) = event.data().as_string() else {
                    return;
                };
                let Ok(payload) = serde_json::from_str::<SecondInstancePayload>(&raw) else {
                    return;
                };
                if let Ok(canonical) = serde_json::to_string(&payload) {
                    let _ = handle.emit_plugin_event(PLUGIN_NAME, EVENT_SECOND_INSTANCE, canonical);
                }
                if focus_on_second_instance {
                    let _ = handle.window(WindowCommand::Focus);
                }
                listener.on_second_instance(&payload);
            },
        );
        channel.set_onmessage(Some(on_message.as_ref().unchecked_ref()));

        let id = NEXT_CHANNEL_HANDLE.fetch_add(1, Ordering::Relaxed);
        ACTIVE_WEB_CHANNELS.with(|store| {
            store.borrow_mut().insert(
                id,
                ActiveWebChannel {
                    channel,
                    _on_message: on_message,
                },
            );
        });
        Ok(id)
    }

    pub(super) fn close_primary_channel(handle_id: u64) {
        ACTIVE_WEB_CHANNELS.with(|store| {
            if let Some(active) = store.borrow_mut().remove(&handle_id) {
                active.channel.set_onmessage(None);
                active.channel.close();
            }
        });
    }

    pub(super) fn post_forwarded_payload(channel_name: &str, serialized_json: &str) -> bool {
        let Ok(channel) = web_sys::BroadcastChannel::new(channel_name) else {
            return false;
        };
        let sent = channel
            .post_message(&wasm_bindgen::JsValue::from_str(serialized_json))
            .is_ok();
        channel.close();
        sent
    }

    pub(super) fn browser_local_storage() -> Result<web_sys::Storage, SingleInstanceError> {
        let window = web_sys::window().ok_or_else(|| SingleInstanceError::IpcFailed {
            message: "browser window is unavailable for web single-instance lease".to_string(),
        })?;
        window
            .local_storage()
            .map_err(|err| SingleInstanceError::IpcFailed {
                message: format!("failed to access window.localStorage: {err:?}"),
            })?
            .ok_or_else(|| SingleInstanceError::IpcFailed {
                message: "window.localStorage is unavailable".to_string(),
            })
    }
}

/// Web single-instance tab coordinator using `window.localStorage` leases and `BroadcastChannel`
/// forwarding on `wasm32`, backed by deterministic shared in-memory state on native targets.
#[derive(Debug, Clone)]
pub struct WebSingleInstanceCoordinator {
    app_id: String,
    storage_key: String,
    channel_name: String,
    lease_ttl_ms: u64,
    #[cfg(not(target_arch = "wasm32"))]
    state: Arc<Mutex<NativeWebCoordinatorState>>,
}

impl WebSingleInstanceCoordinator {
    /// Creates a web coordinator for a validated `app_id`.
    pub fn new(app_id: impl Into<String>) -> Result<Self, SingleInstanceError> {
        let app_id = app_id.into();
        validate_app_id(&app_id)?;
        let channel_name = format!("{WEB_CHANNEL_PREFIX}{app_id}");
        let storage_key = format!("{channel_name}{WEB_LEASE_KEY_SUFFIX}");
        Ok(Self {
            app_id,
            storage_key,
            channel_name,
            lease_ttl_ms: DEFAULT_WEB_LEASE_TTL_MS,
            #[cfg(not(target_arch = "wasm32"))]
            state: Arc::new(Mutex::new(NativeWebCoordinatorState::default())),
        })
    }

    /// Configures the tab lease time-to-live in milliseconds (minimum 1 ms).
    pub fn with_lease_ttl_ms(mut self, ttl_ms: u64) -> Self {
        self.lease_ttl_ms = ttl_ms.max(1);
        self
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    pub fn storage_key(&self) -> &str {
        &self.storage_key
    }

    pub fn channel_name(&self) -> &str {
        &self.channel_name
    }

    pub fn lease_ttl_ms(&self) -> u64 {
        self.lease_ttl_ms
    }

    /// Reads the currently recorded tab lease, if any.
    pub fn current_lease(&self) -> Result<Option<WebInstanceLease>, SingleInstanceError> {
        #[cfg(target_arch = "wasm32")]
        {
            let storage = wasm_channel::browser_local_storage()?;
            let raw = storage
                .get_item(&self.storage_key)
                .map_err(|err| SingleInstanceError::IpcFailed {
                    message: format!("localStorage.getItem failed: {err:?}"),
                })?;
            Ok(raw.and_then(|json| serde_json::from_str::<WebInstanceLease>(&json).ok()))
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let guard = self
                .state
                .lock()
                .expect("web single-instance coordinator mutex poisoned");
            Ok(guard.lease.clone())
        }
    }

    /// Attempts to acquire the primary web tab lease using the current wall-clock timestamp.
    pub fn acquire(
        &self,
        payload: &SecondInstancePayload,
        handle: AppHandle,
        listener: Arc<dyn SecondInstanceListener>,
        focus_on_second_instance: bool,
    ) -> Result<WebSingleInstanceGuard, SingleInstanceError> {
        let seq = NEXT_WEB_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let instance_id = format!("tab-{seq}");
        self.acquire_at(
            instance_id,
            current_time_ms(),
            payload,
            handle,
            listener,
            focus_on_second_instance,
        )
    }

    /// Attempts to acquire the primary web tab lease at an explicit timestamp `now_ms`.
    ///
    /// If another non-expired tab lease is active, forwards `payload` to the primary instance
    /// (via `BroadcastChannel` on `wasm32` or the shared native state on desktop tests) and
    /// returns [`SingleInstanceError::AlreadyRunning`].
    pub fn acquire_at(
        &self,
        instance_id: impl Into<String>,
        now_ms: u64,
        payload: &SecondInstancePayload,
        handle: AppHandle,
        listener: Arc<dyn SecondInstanceListener>,
        focus_on_second_instance: bool,
    ) -> Result<WebSingleInstanceGuard, SingleInstanceError> {
        let instance_id = instance_id.into();
        if instance_id.trim().is_empty() {
            return Err(SingleInstanceError::IpcFailed {
                message: "web instance_id must not be empty".to_string(),
            });
        }
        let serialized_payload = serialize_web_payload(payload)?;
        let next_lease = WebInstanceLease {
            instance_id: instance_id.clone(),
            expires_at_ms: now_ms.saturating_add(self.lease_ttl_ms),
        };
        let endpoint_path = crate::ipc::resolve_endpoint_path(&self.app_id, None);

        #[cfg(target_arch = "wasm32")]
        {
            if let Some(existing) = self.current_lease()?
                && existing.expires_at_ms > now_ms
                && existing.instance_id != instance_id
            {
                let forwarded =
                    wasm_channel::post_forwarded_payload(&self.channel_name, &serialized_payload);
                return Err(SingleInstanceError::AlreadyRunning { forwarded });
            }

            let storage = wasm_channel::browser_local_storage()?;
            let lease_json = serde_json::to_string(&next_lease).map_err(|err| {
                SingleInstanceError::IpcFailed {
                    message: format!("failed to serialize web lease: {err}"),
                }
            })?;
            storage
                .set_item(&self.storage_key, &lease_json)
                .map_err(|err| SingleInstanceError::IpcFailed {
                    message: format!("localStorage.setItem failed: {err:?}"),
                })?;

            let channel_handle_id = wasm_channel::open_primary_channel(
                &self.channel_name,
                handle,
                listener,
                focus_on_second_instance,
            )
            .inspect_err(|_| {
                let _ = self.release_lease(&instance_id);
            })?;

            Ok(WebSingleInstanceGuard {
                coordinator: self.clone(),
                instance_id,
                endpoint_path,
                channel_handle_id: Some(channel_handle_id),
            })
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let target_to_notify = {
                let mut guard = self
                    .state
                    .lock()
                    .expect("web single-instance coordinator mutex poisoned");

                if let Some(existing) = &guard.lease
                    && existing.expires_at_ms > now_ms
                    && existing.instance_id != instance_id
                {
                    guard.forwarded_payloads.push(payload.clone());
                    let target = guard.primary_target.as_ref().map(|primary| {
                        (
                            primary.handle.clone(),
                            Arc::clone(&primary.listener),
                            primary.focus_on_second_instance,
                        )
                    });
                    Some(target)
                } else {
                    guard.lease = Some(next_lease);
                    guard.primary_target = Some(PrimaryWebTarget {
                        instance_id: instance_id.clone(),
                        handle,
                        listener,
                        focus_on_second_instance,
                    });
                    None
                }
            };

            if let Some(maybe_primary) = target_to_notify {
                let forwarded = if let Some((primary_handle, primary_listener, focus)) = maybe_primary
                {
                    let emitted = primary_handle
                        .emit_plugin_event(PLUGIN_NAME, EVENT_SECOND_INSTANCE, serialized_payload)
                        .is_ok();
                    if focus {
                        let _ = primary_handle.window(WindowCommand::Focus);
                    }
                    primary_listener.on_second_instance(payload);
                    emitted
                } else {
                    false
                };
                return Err(SingleInstanceError::AlreadyRunning { forwarded });
            }

            Ok(WebSingleInstanceGuard {
                coordinator: self.clone(),
                instance_id,
                endpoint_path,
            })
        }
    }

    /// Renews the active tab lease if it is still owned by `instance_id`.
    pub fn renew_lease(&self, instance_id: &str, now_ms: u64) -> Result<bool, SingleInstanceError> {
        let renewed = WebInstanceLease {
            instance_id: instance_id.to_string(),
            expires_at_ms: now_ms.saturating_add(self.lease_ttl_ms),
        };

        #[cfg(target_arch = "wasm32")]
        {
            let Some(existing) = self.current_lease()? else {
                return Ok(false);
            };
            if existing.instance_id != instance_id {
                return Ok(false);
            }
            let storage = wasm_channel::browser_local_storage()?;
            let lease_json = serde_json::to_string(&renewed).map_err(|err| {
                SingleInstanceError::IpcFailed {
                    message: format!("failed to serialize renewed web lease: {err}"),
                }
            })?;
            storage
                .set_item(&self.storage_key, &lease_json)
                .map_err(|err| SingleInstanceError::IpcFailed {
                    message: format!("localStorage.setItem failed: {err:?}"),
                })?;
            Ok(true)
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut guard = self
                .state
                .lock()
                .expect("web single-instance coordinator mutex poisoned");
            match &guard.lease {
                Some(existing) if existing.instance_id == instance_id => {
                    guard.lease = Some(renewed);
                    Ok(true)
                }
                _ => Ok(false),
            }
        }
    }

    /// Releases the active tab lease only if it is still owned by `instance_id`.
    pub fn release_lease(&self, instance_id: &str) -> Result<bool, SingleInstanceError> {
        #[cfg(target_arch = "wasm32")]
        {
            let Some(existing) = self.current_lease()? else {
                return Ok(false);
            };
            if existing.instance_id != instance_id {
                return Ok(false);
            }
            let storage = wasm_channel::browser_local_storage()?;
            storage
                .remove_item(&self.storage_key)
                .map_err(|err| SingleInstanceError::IpcFailed {
                    message: format!("localStorage.removeItem failed: {err:?}"),
                })?;
            Ok(true)
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut guard = self
                .state
                .lock()
                .expect("web single-instance coordinator mutex poisoned");
            let owns_lease = guard
                .lease
                .as_ref()
                .is_some_and(|existing| existing.instance_id == instance_id);
            if !owns_lease {
                return Ok(false);
            }
            guard.lease = None;
            if guard
                .primary_target
                .as_ref()
                .is_some_and(|target| target.instance_id == instance_id)
            {
                guard.primary_target = None;
            }
            Ok(true)
        }
    }

    /// Returns a snapshot of forwarded payloads observed in native deterministic tests.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn forwarded_payloads(&self) -> Vec<SecondInstancePayload> {
        let guard = self
            .state
            .lock()
            .expect("web single-instance coordinator mutex poisoned");
        guard.forwarded_payloads.clone()
    }
}

/// RAII owner of a primary web tab lease and (on `wasm32`) its `BroadcastChannel` listener.
pub struct WebSingleInstanceGuard {
    coordinator: WebSingleInstanceCoordinator,
    instance_id: String,
    endpoint_path: PathBuf,
    #[cfg(target_arch = "wasm32")]
    channel_handle_id: Option<u64>,
}

impl WebSingleInstanceGuard {
    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn endpoint_path(&self) -> &Path {
        &self.endpoint_path
    }

    pub fn renew(&self, now_ms: u64) -> Result<bool, SingleInstanceError> {
        self.coordinator.renew_lease(&self.instance_id, now_ms)
    }
}

impl Drop for WebSingleInstanceGuard {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(handle_id) = self.channel_handle_id.take() {
            wasm_channel::close_primary_channel(handle_id);
        }
        let _ = self.coordinator.release_lease(&self.instance_id);
    }
}

fn serialize_web_payload(payload: &SecondInstancePayload) -> Result<String, SingleInstanceError> {
    let encoded = serde_json::to_string(payload).map_err(|err| SingleInstanceError::IpcFailed {
        message: format!("failed to serialize payload: {err}"),
    })?;
    if encoded.len() + 1 > MAX_WEB_PAYLOAD_BYTES {
        return Err(SingleInstanceError::IpcFailed {
            message: format!(
                "serialized payload exceeds maximum size of {MAX_WEB_PAYLOAD_BYTES} bytes"
            ),
        });
    }
    Ok(encoded)
}

fn current_time_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
            .unwrap_or(0)
    }
}
