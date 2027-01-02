//! Credential / secret store plugin with redacted secret handling for Draki desktop and web apps.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, BootContext, DESKTOP_ENGINES, DESKTOP_TARGETS, DrakiPlugin,
    EngineKind, PluginBundleMetadata, SystemEvent, TargetPlatform,
};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

/// Canonical plugin name registered in [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "secret-store";

/// Namespace prefix used by [`WebSessionSecretBackend`] inside browser `sessionStorage`.
pub const WEB_SECRET_KEY_PREFIX: &str = "draki:secret:";

/// Maximum UTF-8 byte length permitted for a secret-store `service` identifier.
pub const MAX_SERVICE_BYTES: usize = 256;

/// Maximum UTF-8 byte length permitted for a secret-store `key` (account) identifier.
pub const MAX_KEY_BYTES: usize = 256;

/// Maximum UTF-8 byte length permitted for a stored secret payload.
pub const MAX_SECRET_BYTES: usize = 16 * 1024;

/// Maximum raw JSON payload byte length accepted on the `secret-store` plugin event bus.
pub const MAX_EVENT_PAYLOAD_BYTES: usize = MAX_SECRET_BYTES * 2 + 1024;

const REDACTED_TEXT: &str = "[REDACTED]";

/// Errors produced when validating secret identifiers or interacting with a credential backend.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SecretStoreError {
    #[error("invalid secret store service name: {reason}")]
    InvalidService { reason: String },

    #[error("invalid secret key: {reason}")]
    InvalidKey { reason: String },

    #[error(
        "secret value length ({byte_len} bytes) exceeds maximum allowed size ({max_bytes} bytes)"
    )]
    SecretTooLarge { byte_len: usize, max_bytes: usize },

    #[error("secret `{key}` was not found in service `{service}`")]
    NotFound { service: String, key: String },

    #[error("secret backend failed during `{operation}`: {message}")]
    BackendFailed {
        operation: &'static str,
        message: String,
    },
}

/// Wrapper around a sensitive string value that always redacts itself in `Debug` and `Display`,
/// zeroizes its heap buffer on drop, and compares in constant time for equal-length values.
#[derive(Clone, Eq)]
pub struct SecretValue {
    inner: String,
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        self.inner.zeroize();
    }
}

impl PartialEq for SecretValue {
    fn eq(&self, other: &Self) -> bool {
        let lhs = self.inner.as_bytes();
        let rhs = other.inner.as_bytes();
        if lhs.len() != rhs.len() {
            return false;
        }
        let mut diff = 0u8;
        for (&a, &b) in lhs.iter().zip(rhs.iter()) {
            diff |= std::hint::black_box(a ^ b);
        }
        std::hint::black_box(diff) == 0
    }
}

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            inner: value.into(),
        }
    }

    /// Explicitly exposes the underlying secret string for authorized use.
    pub fn expose(&self) -> &str {
        &self.inner
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }
}

impl From<String> for SecretValue {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for SecretValue {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(\"[REDACTED]\")")
    }
}

impl fmt::Display for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED_TEXT)
    }
}

/// Low-level key/value credential backend interface.
pub trait SecretBackend: Send + Sync {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError>;
    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError>;
    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError>;

    /// Returns whether `key` exists under `service`. Defaults to calling [`Self::get`].
    fn has(&self, service: &str, key: &str) -> Result<bool, SecretStoreError> {
        match self.get(service, key) {
            Ok(_) => Ok(true),
            Err(SecretStoreError::NotFound { .. }) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Replaces `key` and returns the previous value. Backends should hold one lock across the
    /// read and write. The default implementation is get-then-set.
    fn rotate(
        &self,
        service: &str,
        key: &str,
        value: &SecretValue,
    ) -> Result<Option<SecretValue>, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        validate_secret_value(value)?;
        let previous = match self.get(service, key) {
            Ok(existing) => Some(existing),
            Err(SecretStoreError::NotFound { .. }) => None,
            Err(err) => return Err(err),
        };
        self.set(service, key, value)?;
        Ok(previous)
    }

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

impl<B: SecretBackend + ?Sized> SecretBackend for Arc<B> {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        (**self).get(service, key)
    }

    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError> {
        (**self).set(service, key, value)
    }

    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        (**self).delete(service, key)
    }

    fn has(&self, service: &str, key: &str) -> Result<bool, SecretStoreError> {
        (**self).has(service, key)
    }

    fn rotate(
        &self,
        service: &str,
        key: &str,
        value: &SecretValue,
    ) -> Result<Option<SecretValue>, SecretStoreError> {
        (**self).rotate(service, key, value)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        (**self).supported_engines()
    }
}

/// Native OS credential store backend powered by `keyring` (macOS Keychain, Windows Credential
/// Manager, Linux Secret Service).
#[derive(Debug, Clone, Copy, Default)]
pub struct OsKeyringBackend;

/// Cross-OS platform diagnostic classification for normalizing macOS Keychain, Linux Secret
/// Service (D-Bus), and Windows Credential Manager errors without leaking secrets.
#[cfg(any(not(target_arch = "wasm32"), test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlatformDiagnosticKind {
    NotFound,
    AccessDeniedOrLocked,
    ServiceUnavailable,
    Other,
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn classify_platform_diagnostic(raw: &str) -> PlatformDiagnosticKind {
    let lower = raw.to_ascii_lowercase();

    // macOS Keychain: errSecItemNotFound (-25300)
    // Windows Credential Manager: ERROR_NOT_FOUND (1168 / 0x80070490 / Element not found)
    // Linux Secret Service: NoEntry / item does not exist
    if lower.contains("errsecitemnotfound")
        || lower.contains("-25300")
        || lower.contains("0x80070490")
        || lower.contains("os error 1168")
        || lower.contains("element not found")
        || lower.contains("credential not found")
    {
        return PlatformDiagnosticKind::NotFound;
    }

    // macOS Keychain: errSecInteractionNotAllowed (-25308), errSecAuthFailed (-25293), errSecUserCanceled (-128)
    // Linux Secret Service: locked collection / IsLocked / Prompt dismissed
    // Windows Credential Manager: ERROR_NO_SUCH_LOGON_SESSION (1312 / 0x80070520) / Access is denied (5 / 0x80070005)
    if lower.contains("errsecinteractionnotallowed")
        || lower.contains("-25308")
        || lower.contains("errsecauthfailed")
        || lower.contains("-25293")
        || lower.contains("errsecusercanceled")
        || lower.contains("locked collection")
        || lower.contains("keychain is locked")
        || lower.contains("prompt dismissed")
        || lower.contains("0x80070520")
        || lower.contains("os error 1312")
        || lower.contains("no such logon session")
        || lower.contains("0x80070005")
        || lower.contains("access is denied")
        || lower.contains("permission denied")
    {
        return PlatformDiagnosticKind::AccessDeniedOrLocked;
    }

    // Linux D-Bus / Secret Service daemon absent in headless environments
    if lower.contains("org.freedesktop.dbus.error.serviceunknown")
        || lower.contains("org.freedesktop.secrets")
        || lower.contains("dbus")
        || lower.contains("secret service")
    {
        return PlatformDiagnosticKind::ServiceUnavailable;
    }

    PlatformDiagnosticKind::Other
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn normalize_platform_failure(
    operation: &'static str,
    service: &str,
    key: &str,
    raw_message: &str,
    is_storage_access: bool,
    secret: Option<&SecretValue>,
) -> SecretStoreError {
    let scrubbed = sanitize_error_message(raw_message, secret);
    let kind = classify_platform_diagnostic(&scrubbed);
    match kind {
        PlatformDiagnosticKind::NotFound => SecretStoreError::NotFound {
            service: service.to_string(),
            key: key.to_string(),
        },
        PlatformDiagnosticKind::AccessDeniedOrLocked => SecretStoreError::BackendFailed {
            operation,
            message: format!("credential store access denied or locked: {scrubbed}"),
        },
        PlatformDiagnosticKind::ServiceUnavailable => SecretStoreError::BackendFailed {
            operation,
            message: format!("credential store service unavailable: {scrubbed}"),
        },
        PlatformDiagnosticKind::Other if is_storage_access => SecretStoreError::BackendFailed {
            operation,
            message: format!("credential store access denied or locked: {scrubbed}"),
        },
        PlatformDiagnosticKind::Other => SecretStoreError::BackendFailed {
            operation,
            message: format!("platform credential store failure: {scrubbed}"),
        },
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn normalize_too_long_error(
    operation: &'static str,
    attr: &str,
    max_len: u32,
    secret: Option<&SecretValue>,
) -> SecretStoreError {
    let lower = attr.to_ascii_lowercase();
    if lower.contains("service") || lower.contains("target") {
        SecretStoreError::InvalidService {
            reason: format!("exceeds platform credential store limit of {max_len} bytes"),
        }
    } else if lower.contains("user") || lower.contains("account") || lower.contains("key") {
        SecretStoreError::InvalidKey {
            reason: format!("exceeds platform credential store limit of {max_len} bytes"),
        }
    } else if lower.contains("password") || lower.contains("secret") || lower.contains("blob") {
        SecretStoreError::SecretTooLarge {
            byte_len: secret.map_or((max_len as usize).saturating_add(1), SecretValue::len),
            max_bytes: max_len as usize,
        }
    } else {
        SecretStoreError::BackendFailed {
            operation,
            message: format!(
                "credential attribute `{}` exceeds platform limit ({max_len} bytes)",
                sanitize_error_message(attr, secret)
            ),
        }
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn normalize_invalid_attr_error(
    operation: &'static str,
    attr: &str,
    reason: &str,
    secret: Option<&SecretValue>,
) -> SecretStoreError {
    let clean_reason = sanitize_error_message(reason, secret);
    let lower = attr.to_ascii_lowercase();
    if lower.contains("service") || lower.contains("target") {
        SecretStoreError::InvalidService {
            reason: clean_reason,
        }
    } else if lower.contains("user") || lower.contains("account") || lower.contains("key") {
        SecretStoreError::InvalidKey {
            reason: clean_reason,
        }
    } else {
        let clean_attr = sanitize_error_message(attr, secret);
        SecretStoreError::BackendFailed {
            operation,
            message: format!("invalid credential attribute `{clean_attr}`: {clean_reason}"),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn map_keyring_error(
    operation: &'static str,
    service: &str,
    key: &str,
    err: keyring::Error,
    secret: Option<&SecretValue>,
) -> SecretStoreError {
    match err {
        keyring::Error::NoEntry => SecretStoreError::NotFound {
            service: service.to_string(),
            key: key.to_string(),
        },
        keyring::Error::BadEncoding(mut raw_bytes) => {
            // Immediately zeroize non-UTF-8 secret bytes and never include them in errors.
            raw_bytes.zeroize();
            SecretStoreError::BackendFailed {
                operation,
                message: "stored credential data is not valid UTF-8".to_string(),
            }
        }
        keyring::Error::Ambiguous(items) => {
            // Never call `err.to_string()` on `Ambiguous`, which formats `{items:?}`.
            SecretStoreError::BackendFailed {
                operation,
                message: format!(
                    "ambiguous credential entry ({} matching items)",
                    items.len()
                ),
            }
        }
        keyring::Error::TooLong(attr, max_len) => {
            normalize_too_long_error(operation, &attr, max_len, secret)
        }
        keyring::Error::Invalid(attr, reason) => {
            normalize_invalid_attr_error(operation, &attr, &reason, secret)
        }
        keyring::Error::NoStorageAccess(platform_err) => {
            let mut raw = Zeroizing::new(platform_err.to_string());
            let mapped = normalize_platform_failure(operation, service, key, &raw, true, secret);
            raw.zeroize();
            mapped
        }
        keyring::Error::PlatformFailure(platform_err) => {
            let mut raw = Zeroizing::new(platform_err.to_string());
            let mapped = normalize_platform_failure(operation, service, key, &raw, false, secret);
            raw.zeroize();
            mapped
        }
        other => {
            let mut raw = Zeroizing::new(other.to_string());
            let scrubbed = sanitize_error_message(&raw, secret);
            raw.zeroize();
            SecretStoreError::BackendFailed {
                operation,
                message: scrubbed,
            }
        }
    }
}

fn os_keyring_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    draki_runtime::lock_or_recover(&LOCK)
}

impl OsKeyringBackend {
    fn get_unlocked(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let entry = keyring::Entry::new(service, key)
                .map_err(|err| map_keyring_error("get", service, key, err, None))?;
            let secret = entry
                .get_password()
                .map(SecretValue::new)
                .map_err(|err| map_keyring_error("get", service, key, err, None))?;
            validate_secret_value(&secret)?;
            Ok(secret)
        }
        #[cfg(target_arch = "wasm32")]
        {
            Err(SecretStoreError::BackendFailed {
                operation: "get",
                message: "OS keyring is unsupported on wasm32".to_string(),
            })
        }
    }

    fn set_unlocked(
        &self,
        service: &str,
        key: &str,
        value: &SecretValue,
    ) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        validate_secret_value(value)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let entry = keyring::Entry::new(service, key)
                .map_err(|err| map_keyring_error("set", service, key, err, Some(value)))?;
            entry
                .set_password(value.expose())
                .map_err(|err| map_keyring_error("set", service, key, err, Some(value)))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = value;
            Err(SecretStoreError::BackendFailed {
                operation: "set",
                message: "OS keyring is unsupported on wasm32".to_string(),
            })
        }
    }

    fn delete_unlocked(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let entry = keyring::Entry::new(service, key)
                .map_err(|err| map_keyring_error("delete", service, key, err, None))?;
            entry
                .delete_credential()
                .map_err(|err| map_keyring_error("delete", service, key, err, None))
        }
        #[cfg(target_arch = "wasm32")]
        {
            Err(SecretStoreError::BackendFailed {
                operation: "delete",
                message: "OS keyring is unsupported on wasm32".to_string(),
            })
        }
    }
}

impl SecretBackend for OsKeyringBackend {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        let _guard = os_keyring_lock();
        self.get_unlocked(service, key)
    }

    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError> {
        let _guard = os_keyring_lock();
        self.set_unlocked(service, key, value)
    }

    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        let _guard = os_keyring_lock();
        self.delete_unlocked(service, key)
    }

    fn rotate(
        &self,
        service: &str,
        key: &str,
        value: &SecretValue,
    ) -> Result<Option<SecretValue>, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        validate_secret_value(value)?;
        let _guard = os_keyring_lock();
        let previous = match self.get_unlocked(service, key) {
            Ok(existing) => Some(existing),
            Err(SecretStoreError::NotFound { .. }) => None,
            Err(err) => return Err(err),
        };
        self.set_unlocked(service, key, value)?;
        Ok(previous)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
    }
}

/// Web [`SecretBackend`] for `wasm32` and headless applications.
///
/// By default ([`WebSessionSecretBackend::new`]), secrets are stored **only in ephemeral
/// zeroized WASM/process memory** and are never written to browser `window.sessionStorage`.
///
/// Callers that explicitly want unencrypted, same-origin, tab-scoped persistence across soft
/// page reloads on `wasm32` may opt in via [`WebSessionSecretBackend::with_session_storage`].
///
/// # Security Notice
///
/// Browser `window.sessionStorage` is **unencrypted, tab-scoped, same-origin storage** readable
/// by any script on the same origin and via browser DevTools — NOT an OS hardware-backed
/// keychain. Prefer the default ephemeral in-memory mode for sensitive credentials.
#[derive(Default)]
pub struct WebSessionSecretBackend {
    use_session_storage: bool,
    entries: Mutex<BTreeMap<String, SecretValue>>,
}

impl WebSessionSecretBackend {
    /// Creates an ephemeral in-memory web secret backend (never writes plaintext to
    /// `window.sessionStorage`).
    pub fn new() -> Self {
        Self {
            use_session_storage: false,
            entries: Mutex::new(BTreeMap::new()),
        }
    }

    /// Explicitly opts in to persisting plaintext entries in browser `window.sessionStorage` on
    /// `wasm32`.
    ///
    /// # Security Warning
    ///
    /// Entries stored in `window.sessionStorage` are **unencrypted** and readable by any script
    /// executing in the same origin. Only use this constructor for short-lived, non-master
    /// session tokens when persistence across same-tab reloads is explicitly required.
    pub fn with_session_storage() -> Self {
        Self {
            use_session_storage: true,
            entries: Mutex::new(BTreeMap::new()),
        }
    }

    /// Returns `true` when browser `window.sessionStorage` persistence was explicitly opted into.
    pub fn uses_session_storage(&self) -> bool {
        self.use_session_storage
    }

    /// Formats a collision-free length-prefixed storage key
    /// `"draki:secret:<service_byte_len>:<service>:<account>"`.
    pub fn storage_key(service: &str, account: &str) -> String {
        format!(
            "{WEB_SECRET_KEY_PREFIX}{}:{service}:{account}",
            service.len()
        )
    }
}

impl fmt::Debug for WebSessionSecretBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(target_arch = "wasm32")]
        if self.use_session_storage {
            return f
                .debug_struct("WebSessionSecretBackend")
                .field("storage", &"window.sessionStorage")
                .finish();
        }
        let count = {
            let guard = draki_runtime::lock_or_recover(&self.entries);
            guard.len()
        };
        let storage_mode = if self.use_session_storage {
            "window.sessionStorage"
        } else {
            "ephemeral-in-memory"
        };
        f.debug_struct("WebSessionSecretBackend")
            .field("storage", &storage_mode)
            .field("entry_count", &count)
            .finish()
    }
}

#[cfg(target_arch = "wasm32")]
fn browser_session_storage(operation: &'static str) -> Result<web_sys::Storage, SecretStoreError> {
    let window = web_sys::window().ok_or_else(|| SecretStoreError::BackendFailed {
        operation,
        message: "browser window is unavailable".to_string(),
    })?;
    window
        .session_storage()
        .map_err(|_| SecretStoreError::BackendFailed {
            operation,
            message: "failed to access window.sessionStorage".to_string(),
        })?
        .ok_or_else(|| SecretStoreError::BackendFailed {
            operation,
            message: "window.sessionStorage is unavailable".to_string(),
        })
}

impl SecretBackend for WebSessionSecretBackend {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        let mut namespaced = Self::storage_key(service, key);

        #[cfg(target_arch = "wasm32")]
        if self.use_session_storage {
            let result = (|| {
                let storage = browser_session_storage("get")?;
                let found =
                    storage
                        .get_item(&namespaced)
                        .map_err(|_| SecretStoreError::BackendFailed {
                            operation: "get",
                            message: "sessionStorage.getItem failed".to_string(),
                        })?;
                let secret =
                    found
                        .map(SecretValue::new)
                        .ok_or_else(|| SecretStoreError::NotFound {
                            service: service.to_string(),
                            key: key.to_string(),
                        })?;
                validate_secret_value(&secret)?;
                Ok(secret)
            })();
            namespaced.zeroize();
            return result;
        }

        let found = {
            let guard = draki_runtime::lock_or_recover(&self.entries);
            guard.get(&namespaced).cloned()
        };
        namespaced.zeroize();
        found.ok_or_else(|| SecretStoreError::NotFound {
            service: service.to_string(),
            key: key.to_string(),
        })
    }

    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        validate_secret_value(value)?;
        let mut namespaced = Self::storage_key(service, key);

        #[cfg(target_arch = "wasm32")]
        if self.use_session_storage {
            let result = (|| {
                let storage = browser_session_storage("set")?;
                let mut temp_value = value.expose().to_string();
                let outcome = storage.set_item(&namespaced, &temp_value).map_err(|err| {
                    let mut raw = Zeroizing::new(format!("{err:?}"));
                    let scrubbed = sanitize_error_message(&raw, Some(value));
                    raw.zeroize();
                    SecretStoreError::BackendFailed {
                        operation: "set",
                        message: format!("sessionStorage.setItem failed: {scrubbed}"),
                    }
                });
                temp_value.zeroize();
                outcome
            })();
            namespaced.zeroize();
            return result;
        }

        let secret = value.clone();
        let _replaced = {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.insert(namespaced.clone(), secret)
        };
        namespaced.zeroize();
        Ok(())
    }

    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        let mut namespaced = Self::storage_key(service, key);

        #[cfg(target_arch = "wasm32")]
        if self.use_session_storage {
            let result = (|| {
                let storage = browser_session_storage("delete")?;
                let len = storage
                    .length()
                    .map_err(|_| SecretStoreError::BackendFailed {
                        operation: "delete",
                        message: "sessionStorage.length failed".to_string(),
                    })?;
                let mut found = false;
                for index in 0..len {
                    let key_name =
                        storage
                            .key(index)
                            .map_err(|_| SecretStoreError::BackendFailed {
                                operation: "delete",
                                message: "sessionStorage.key failed".to_string(),
                            })?;
                    if key_name.as_deref() == Some(namespaced.as_str()) {
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Err(SecretStoreError::NotFound {
                        service: service.to_string(),
                        key: key.to_string(),
                    });
                }
                storage
                    .remove_item(&namespaced)
                    .map_err(|_| SecretStoreError::BackendFailed {
                        operation: "delete",
                        message: "sessionStorage.removeItem failed".to_string(),
                    })
            })();
            namespaced.zeroize();
            return result;
        }

        let removed = {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.remove(&namespaced)
        };
        namespaced.zeroize();
        if removed.is_some() {
            Ok(())
        } else {
            Err(SecretStoreError::NotFound {
                service: service.to_string(),
                key: key.to_string(),
            })
        }
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

/// Hermetic in-memory [`SecretBackend`] for testing without accessing real OS credential stores.
#[derive(Default)]
pub struct InMemorySecretBackend {
    entries: Mutex<BTreeMap<(String, String), SecretValue>>,
}

impl InMemorySecretBackend {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for InMemorySecretBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = {
            let guard = draki_runtime::lock_or_recover(&self.entries);
            guard.len()
        };
        f.debug_struct("InMemorySecretBackend")
            .field("entry_count", &count)
            .finish()
    }
}

impl SecretBackend for InMemorySecretBackend {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        let found = {
            let guard = draki_runtime::lock_or_recover(&self.entries);
            guard.get(&(service.to_string(), key.to_string())).cloned()
        };
        found.ok_or_else(|| SecretStoreError::NotFound {
            service: service.to_string(),
            key: key.to_string(),
        })
    }

    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        validate_secret_value(value)?;
        let entry_key = (service.to_string(), key.to_string());
        let secret = value.clone();
        let _replaced = {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.insert(entry_key, secret)
        };
        Ok(())
    }

    fn rotate(
        &self,
        service: &str,
        key: &str,
        value: &SecretValue,
    ) -> Result<Option<SecretValue>, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        validate_secret_value(value)?;
        let mut guard = draki_runtime::lock_or_recover(&self.entries);
        let entry_key = (service.to_string(), key.to_string());
        let previous = guard.get(&entry_key).cloned();
        guard.insert(entry_key, value.clone());
        Ok(previous)
    }

    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        let removed = {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.remove(&(service.to_string(), key.to_string()))
        };
        if removed.is_some() {
            Ok(())
        } else {
            Err(SecretStoreError::NotFound {
                service: service.to_string(),
                key: key.to_string(),
            })
        }
    }
}

fn validate_identifier(
    raw: &str,
    max_bytes: usize,
    build_err: impl FnOnce(String) -> SecretStoreError,
) -> Result<(), SecretStoreError> {
    if raw.trim().is_empty() {
        return Err(build_err(
            "must not be empty or whitespace-only".to_string(),
        ));
    }
    if raw != raw.trim() {
        return Err(build_err(
            "must not have leading or trailing whitespace".to_string(),
        ));
    }
    if raw.bytes().contains(&0) || raw.chars().any(char::is_control) {
        return Err(build_err(
            "must not contain NUL bytes or control characters".to_string(),
        ));
    }
    if raw.len() > max_bytes {
        return Err(build_err(format!(
            "exceeds maximum length of {max_bytes} bytes"
        )));
    }
    Ok(())
}

trait ByteIterContains {
    fn contains(&mut self, needle: &u8) -> bool;
}

impl<I: Iterator<Item = u8>> ByteIterContains for I {
    fn contains(&mut self, needle: &u8) -> bool {
        self.any(|b| b == *needle)
    }
}

fn validate_service(service: &str) -> Result<(), SecretStoreError> {
    validate_identifier(service, MAX_SERVICE_BYTES, |reason| {
        SecretStoreError::InvalidService { reason }
    })
}

fn validate_key(key: &str) -> Result<(), SecretStoreError> {
    validate_identifier(key, MAX_KEY_BYTES, |reason| SecretStoreError::InvalidKey {
        reason,
    })
}

fn validate_secret_value(value: &SecretValue) -> Result<(), SecretStoreError> {
    let byte_len = value.len();
    if byte_len > MAX_SECRET_BYTES {
        return Err(SecretStoreError::SecretTooLarge {
            byte_len,
            max_bytes: MAX_SECRET_BYTES,
        });
    }
    Ok(())
}

/// Deterministic [`SecretBackend`] backed by [`draki_runtime::mock_io::MockIoHub`].
#[derive(Clone)]
pub struct MockIoSecretBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoSecretBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl fmt::Debug for MockIoSecretBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.hub.secret_snapshot().entries.len();
        f.debug_struct("MockIoSecretBackend")
            .field("entry_count", &count)
            .finish()
    }
}

impl SecretBackend for MockIoSecretBackend {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        self.hub
            .secret_get(service, key)
            .map(SecretValue::new)
            .ok_or_else(|| SecretStoreError::NotFound {
                service: service.to_string(),
                key: key.to_string(),
            })
    }

    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        validate_secret_value(value)?;
        self.hub.secret_set(service, key, value.expose());
        Ok(())
    }

    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        if self.hub.secret_delete(service, key) {
            Ok(())
        } else {
            Err(SecretStoreError::NotFound {
                service: service.to_string(),
                key: key.to_string(),
            })
        }
    }

    fn has(&self, service: &str, key: &str) -> Result<bool, SecretStoreError> {
        validate_service(service)?;
        validate_key(key)?;
        Ok(self.hub.secret_has(service, key))
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

/// Default [`SecretBackend`] that automatically selects [`MockIoSecretBackend`] when
/// [`draki_runtime::mock_io::global_hub()`] is active and falls back to [`OsKeyringBackend`]
/// otherwise.
#[derive(Debug, Clone)]
pub enum SystemOrMockSecretBackend {
    System(OsKeyringBackend),
    Mock(MockIoSecretBackend),
}

impl Default for SystemOrMockSecretBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemOrMockSecretBackend {
    pub fn new() -> Self {
        match draki_runtime::mock_io::global_hub() {
            Some(hub) => Self::Mock(MockIoSecretBackend::new(hub)),
            None => Self::System(OsKeyringBackend),
        }
    }
}

impl SecretBackend for SystemOrMockSecretBackend {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        match self {
            Self::System(backend) => backend.get(service, key),
            Self::Mock(backend) => backend.get(service, key),
        }
    }

    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError> {
        match self {
            Self::System(backend) => backend.set(service, key, value),
            Self::Mock(backend) => backend.set(service, key, value),
        }
    }

    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        match self {
            Self::System(backend) => backend.delete(service, key),
            Self::Mock(backend) => backend.delete(service, key),
        }
    }

    fn has(&self, service: &str, key: &str) -> Result<bool, SecretStoreError> {
        match self {
            Self::System(backend) => backend.has(service, key),
            Self::Mock(backend) => backend.has(service, key),
        }
    }

    fn rotate(
        &self,
        service: &str,
        key: &str,
        value: &SecretValue,
    ) -> Result<Option<SecretValue>, SecretStoreError> {
        match self {
            Self::System(backend) => backend.rotate(service, key, value),
            Self::Mock(backend) => backend.rotate(service, key, value),
        }
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        match self {
            Self::System(backend) => backend.supported_targets(),
            Self::Mock(backend) => backend.supported_targets(),
        }
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        match self {
            Self::System(backend) => backend.supported_engines(),
            Self::Mock(backend) => backend.supported_engines(),
        }
    }
}

/// Service-namespaced secret store facade enforcing identifier validation, payload bounds, and
/// secret redaction.
pub struct SecretStore<B: SecretBackend = SystemOrMockSecretBackend> {
    service: String,
    backend: B,
}

impl SecretStore<SystemOrMockSecretBackend> {
    pub fn new(service: impl Into<String>) -> Result<Self, SecretStoreError> {
        Self::with_backend(service, SystemOrMockSecretBackend::new())
    }
}

impl SecretStore<WebSessionSecretBackend> {
    /// Creates a [`SecretStore`] backed by tab-scoped browser [`WebSessionSecretBackend`].
    pub fn web(service: impl Into<String>) -> Result<Self, SecretStoreError> {
        Self::with_backend(service, WebSessionSecretBackend::new())
    }
}

impl<B: SecretBackend> SecretStore<B> {
    pub fn with_backend(service: impl Into<String>, backend: B) -> Result<Self, SecretStoreError> {
        let service = service.into();
        validate_service(&service)?;
        Ok(Self { service, backend })
    }

    pub fn service(&self) -> &str {
        &self.service
    }

    pub fn set(&self, key: &str, value: impl Into<SecretValue>) -> Result<(), SecretStoreError> {
        validate_key(key)?;
        let secret = value.into();
        validate_secret_value(&secret)?;
        self.backend.set(&self.service, key, &secret)
    }

    pub fn get(&self, key: &str) -> Result<SecretValue, SecretStoreError> {
        validate_key(key)?;
        self.backend.get(&self.service, key)
    }

    pub fn delete(&self, key: &str) -> Result<(), SecretStoreError> {
        validate_key(key)?;
        self.backend.delete(&self.service, key)
    }

    pub fn exists(&self, key: &str) -> Result<bool, SecretStoreError> {
        validate_key(key)?;
        self.backend.has(&self.service, key)
    }

    /// Replaces the stored secret for `key` with `new_value`, returning the previous secret if one
    /// existed.
    pub fn rotate(
        &self,
        key: &str,
        new_value: impl Into<SecretValue>,
    ) -> Result<Option<SecretValue>, SecretStoreError> {
        validate_key(key)?;
        let next = new_value.into();
        validate_secret_value(&next)?;
        self.backend.rotate(&self.service, key, &next)
    }
}

/// Desktop plugin integrating [`SecretStore`] and optional macOS Keychain access group metadata.
pub struct SecretStorePlugin<B: SecretBackend = SystemOrMockSecretBackend> {
    store: Arc<SecretStore<B>>,
    keychain_access_group: Option<String>,
    allow_event_get: bool,
    allow_event_write: bool,
    #[cfg(not(target_arch = "wasm32"))]
    worker: draki_runtime::PluginTaskWorker,
}

impl SecretStorePlugin<SystemOrMockSecretBackend> {
    pub fn new(service: impl Into<String>) -> Result<Self, SecretStoreError> {
        Ok(Self::from_store(SecretStore::new(service)?))
    }
}

impl SecretStorePlugin<WebSessionSecretBackend> {
    /// Creates a web secret-store plugin backed by browser tab-scoped [`WebSessionSecretBackend`].
    pub fn web(service: impl Into<String>) -> Result<Self, SecretStoreError> {
        Ok(Self::from_store(SecretStore::web(service)?))
    }
}

impl<B: SecretBackend> SecretStorePlugin<B> {
    pub fn with_backend(service: impl Into<String>, backend: B) -> Result<Self, SecretStoreError> {
        Ok(Self::from_store(SecretStore::with_backend(
            service, backend,
        )?))
    }

    pub fn from_store(store: SecretStore<B>) -> Self {
        Self {
            store: Arc::new(store),
            keychain_access_group: None,
            allow_event_get: false,
            allow_event_write: false,
            #[cfg(not(target_arch = "wasm32"))]
            worker: draki_runtime::PluginTaskWorker::new(PLUGIN_NAME),
        }
    }

    /// Configures a macOS Keychain access group entitlement contributed via [`PluginBundleMetadata`].
    pub fn with_keychain_access_group(
        mut self,
        group: impl Into<String>,
    ) -> Result<Self, SecretStoreError> {
        let group = group.into();
        validate_identifier(&group, MAX_SERVICE_BYTES, |reason| {
            SecretStoreError::InvalidService {
                reason: format!("invalid keychain access group: {reason}"),
            }
        })?;
        self.keychain_access_group = Some(group);
        Ok(self)
    }

    /// Controls whether `on_event("secret-store", "get", ...)` is permitted to broadcast plaintext
    /// secrets over [`SystemEvent::Plugin`]. Defaults to `false`; prefer calling
    /// [`SecretStore::get`] directly unless broadcast event retrieval is explicitly required.
    pub fn with_allow_event_get(mut self, allow: bool) -> Self {
        self.allow_event_get = allow;
        self
    }

    pub fn allows_event_get(&self) -> bool {
        self.allow_event_get
    }

    /// Controls whether broadcast `set` and `delete` events may mutate secrets. Defaults to
    /// `false` so plaintext secrets are not written through the shared event bus.
    pub fn with_allow_event_write(mut self, allow: bool) -> Self {
        self.allow_event_write = allow;
        self
    }

    pub fn allows_event_write(&self) -> bool {
        self.allow_event_write
    }

    pub fn store(&self) -> &SecretStore<B> {
        &self.store
    }
}

fn json_escape_inner(raw: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(raw.len()));
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(&mut *out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn encode_json_string(raw: &str) -> Zeroizing<String> {
    let inner = json_escape_inner(raw);
    let mut out = Zeroizing::new(String::with_capacity(inner.len() + 2));
    out.push('"');
    out.push_str(&inner);
    out.push('"');
    out
}

const CORRELATION_KEYS: &[&str] = &["correlationId", "requestId", "correlation_id", "request_id"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum CorrelationId {
    Number(String),
    String(String),
}

impl CorrelationId {
    fn append_json_field(&self, out: &mut String) {
        out.push_str(",\"correlationId\":");
        match self {
            Self::Number(raw) => out.push_str(raw),
            Self::String(raw) => {
                let escaped = json_escape_inner(raw);
                out.push('"');
                out.push_str(&escaped);
                out.push('"');
            }
        }
    }
}

struct JsonCursor<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> JsonCursor<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn skip_ws(&mut self) {
        let trimmed = self.rest().trim_start_matches([' ', '\t', '\r', '\n']);
        self.pos = self.src.len() - trimmed.len();
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn consume_char(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.pos += expected.len_utf8();
            true
        } else {
            false
        }
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        let rest = self.rest();
        if rest.len() < 4 || !rest.is_char_boundary(4) {
            return None;
        }
        let hex = &rest[..4];
        let val = u16::from_str_radix(hex, 16).ok()?;
        self.pos += 4;
        Some(val)
    }

    fn parse_string(&mut self) -> Option<Zeroizing<String>> {
        self.skip_ws();
        if !self.consume_char('"') {
            return None;
        }
        let mut out = Zeroizing::new(String::new());
        while let Some(ch) = self.next_char() {
            match ch {
                '"' => return Some(out),
                '\\' => match self.next_char()? {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if !self.consume_char('\\') || !self.consume_char('u') {
                                return None;
                            }
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return None;
                            }
                            let combined = 0x10000
                                + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            out.push(char::from_u32(combined)?);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return None;
                        } else {
                            out.push(char::from_u32(u32::from(code))?);
                        }
                    }
                    _ => return None,
                },
                c if (c as u32) < 0x20 => return None,
                c => out.push(c),
            }
        }
        None
    }

    fn parse_number(&mut self) -> Option<Zeroizing<String>> {
        self.skip_ws();
        let start = self.pos;
        let _ = self.consume_char('-');
        match self.peek()? {
            '0' => {
                self.pos += 1;
            }
            '1'..='9' => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.consume_char('.') {
            if !matches!(self.peek(), Some('0'..='9')) {
                return None;
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some('0'..='9')) {
                return None;
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
        }
        Some(Zeroizing::new(self.src[start..self.pos].to_string()))
    }

    fn parse_string_object(&mut self) -> Option<BTreeMap<String, Zeroizing<String>>> {
        self.skip_ws();
        if !self.consume_char('{') {
            return None;
        }
        let mut fields: BTreeMap<String, Zeroizing<String>> = BTreeMap::new();
        self.skip_ws();
        if self.consume_char('}') {
            self.skip_ws();
            return self.rest().is_empty().then_some(fields);
        }
        loop {
            let key = self.parse_string()?;
            self.skip_ws();
            if !self.consume_char(':') {
                return None;
            }
            self.skip_ws();
            let value = if CORRELATION_KEYS.contains(&key.as_str()) {
                if self.peek() == Some('"') {
                    self.parse_string()?
                } else {
                    self.parse_number()?
                }
            } else {
                self.parse_string()?
            };
            if fields.insert((*key).clone(), value).is_some() {
                return None;
            }
            self.skip_ws();
            if self.consume_char(',') {
                continue;
            }
            if self.consume_char('}') {
                self.skip_ws();
                return self.rest().is_empty().then_some(fields);
            }
            return None;
        }
    }

    fn skip_json_value(&mut self) -> bool {
        self.skip_ws();
        match self.peek() {
            Some('"') => self.parse_string().is_some(),
            Some('-' | '0'..='9') => self.parse_number().is_some(),
            Some('{') => {
                self.pos += 1;
                self.skip_ws();
                if self.consume_char('}') {
                    return true;
                }
                loop {
                    if self.parse_string().is_none() {
                        return false;
                    }
                    self.skip_ws();
                    if !self.consume_char(':') || !self.skip_json_value() {
                        return false;
                    }
                    self.skip_ws();
                    if self.consume_char(',') {
                        continue;
                    }
                    return self.consume_char('}');
                }
            }
            Some('[') => {
                self.pos += 1;
                self.skip_ws();
                if self.consume_char(']') {
                    return true;
                }
                loop {
                    if !self.skip_json_value() {
                        return false;
                    }
                    self.skip_ws();
                    if self.consume_char(',') {
                        continue;
                    }
                    return self.consume_char(']');
                }
            }
            _ => {
                for literal in ["true", "false", "null"] {
                    if self.rest().starts_with(literal) {
                        self.pos += literal.len();
                        return true;
                    }
                }
                false
            }
        }
    }
}

fn extract_correlation_id(payload: &str) -> Option<CorrelationId> {
    if payload.len() > MAX_EVENT_PAYLOAD_BYTES {
        return None;
    }
    let mut cursor = JsonCursor::new(payload.trim());
    if !cursor.consume_char('{') {
        return None;
    }
    cursor.skip_ws();
    if cursor.consume_char('}') {
        return None;
    }
    let mut found: Option<CorrelationId> = None;
    loop {
        let key = cursor.parse_string()?;
        cursor.skip_ws();
        if !cursor.consume_char(':') {
            return None;
        }
        cursor.skip_ws();
        if found.is_none() && CORRELATION_KEYS.contains(&key.as_str()) {
            if cursor.peek() == Some('"') {
                let s = cursor.parse_string()?;
                found = Some(CorrelationId::String((*s).clone()));
            } else if matches!(cursor.peek(), Some('-' | '0'..='9')) {
                let n = cursor.parse_number()?;
                found = Some(CorrelationId::Number((*n).clone()));
            } else if !cursor.skip_json_value() {
                return None;
            }
        } else if !cursor.skip_json_value() {
            return None;
        }
        cursor.skip_ws();
        if cursor.consume_char(',') {
            continue;
        }
        if cursor.consume_char('}') {
            cursor.skip_ws();
            return cursor.rest().is_empty().then_some(found).flatten();
        }
        return None;
    }
}

fn format_bool_reply(field: &str, value: bool, correlation_id: Option<&CorrelationId>) -> String {
    match correlation_id {
        None => if value { "true" } else { "false" }.to_string(),
        Some(cid) => {
            let mut out = format!("{{\"{field}\":{}", if value { "true" } else { "false" });
            cid.append_json_field(&mut out);
            out.push('}');
            out
        }
    }
}

fn format_secret_reply(
    secret: &SecretValue,
    correlation_id: Option<&CorrelationId>,
) -> Zeroizing<String> {
    let encoded_value = encode_json_string(secret.expose());
    match correlation_id {
        None => encoded_value,
        Some(cid) => {
            let mut out = Zeroizing::new(String::with_capacity(encoded_value.len() + 32));
            out.push_str("{\"value\":");
            out.push_str(&encoded_value);
            cid.append_json_field(&mut out);
            out.push('}');
            out
        }
    }
}

fn format_error_reply(message: &str, correlation_id: Option<&CorrelationId>) -> String {
    match correlation_id {
        None => message.to_string(),
        Some(cid) => {
            let escaped = json_escape_inner(message);
            let mut out = format!("{{\"error\":\"{}\"", *escaped);
            cid.append_json_field(&mut out);
            out.push('}');
            out
        }
    }
}

fn parse_key_payload(payload: &str) -> Result<String, &'static str> {
    if payload.len() > MAX_EVENT_PAYLOAD_BYTES {
        return Err("secret-store event payload exceeds maximum allowed size");
    }
    let trimmed = payload.trim();
    if trimmed.starts_with('{') {
        let mut fields = JsonCursor::new(trimmed)
            .parse_string_object()
            .ok_or("invalid secret-store payload: expected JSON object with string `key` field")?;
        return fields
            .remove("key")
            .map(|k| (*k).clone())
            .ok_or("invalid secret-store payload: missing required `key` field");
    }
    if trimmed.starts_with('"') {
        let mut cursor = JsonCursor::new(trimmed);
        let parsed = cursor
            .parse_string()
            .ok_or("invalid secret-store key JSON string")?;
        cursor.skip_ws();
        if !cursor.rest().is_empty() {
            return Err("invalid secret-store key JSON string");
        }
        return Ok((*parsed).clone());
    }
    Ok(payload.to_string())
}

fn parse_set_payload(payload: &str) -> Result<(String, SecretValue), &'static str> {
    if payload.len() > MAX_EVENT_PAYLOAD_BYTES {
        return Err("secret-store event payload exceeds maximum allowed size");
    }
    let mut fields = JsonCursor::new(payload).parse_string_object().ok_or(
        "invalid secret-store `set` payload: expected JSON object with string `key` and `value` fields",
    )?;
    let key = fields
        .remove("key")
        .map(|k| (*k).clone())
        .ok_or("invalid secret-store `set` payload: missing required `key` field")?;
    let value = fields
        .remove("value")
        .ok_or("invalid secret-store `set` payload: missing required `value` field")?;
    Ok((key, SecretValue::new(value.as_str())))
}

fn sanitize_error_message(message: &str, secret: Option<&SecretValue>) -> String {
    let Some(value) = secret else {
        return message.to_string();
    };
    if value.is_empty() {
        return message.to_string();
    }
    let raw = value.expose();
    let mut sanitized = message.replace(raw, REDACTED_TEXT);
    let debug_escaped = Zeroizing::new(raw.escape_debug().to_string());
    if !debug_escaped.is_empty() && debug_escaped.as_str() != raw {
        sanitized = sanitized.replace(debug_escaped.as_str(), REDACTED_TEXT);
    }
    let json_escaped = json_escape_inner(raw);
    if !json_escaped.is_empty()
        && json_escaped.as_str() != raw
        && json_escaped.as_str() != debug_escaped.as_str()
    {
        sanitized = sanitized.replace(json_escaped.as_str(), REDACTED_TEXT);
    }
    sanitized
}

impl<B: SecretBackend + 'static> DrakiPlugin for SecretStorePlugin<B> {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.store.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.store.backend.supported_engines()
    }

    fn bundle_metadata(&self) -> PluginBundleMetadata {
        let mut meta = PluginBundleMetadata::default();
        if let Some(group) = &self.keychain_access_group {
            meta.entitlements
                .push(format!("keychain-access-groups:{group}"));
        }
        meta
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        #[cfg(not(target_arch = "wasm32"))]
        self.worker.stop();
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME {
            return;
        }
        if !matches!(plugin_event.kind.as_str(), "has" | "get" | "set" | "delete") {
            return;
        }
        if plugin_event.payload.len() > MAX_EVENT_PAYLOAD_BYTES {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let handle = ctx.handle().clone();
                if let Err(submit_err) = self.worker.submit(move || {
                    let _ = handle.emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        "secret-store event payload exceeds maximum allowed size",
                    );
                }) {
                    let _ = ctx.handle().emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        submit_err.to_string(),
                    );
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = ctx.handle().emit_plugin_event(
                    PLUGIN_NAME,
                    "error",
                    "secret-store event payload exceeds maximum allowed size",
                );
            }
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let store = Arc::clone(&self.store);
            let handle = ctx.handle().clone();
            let allow_get = self.allow_event_get;
            let allow_write = self.allow_event_write;
            let kind = plugin_event.kind.clone();
            let payload = Zeroizing::new(plugin_event.payload.clone());
            if let Err(err) = self.worker.submit(move || {
                dispatch_secret_store_event(
                    &store,
                    allow_get,
                    allow_write,
                    &handle,
                    &kind,
                    payload.as_str(),
                );
            }) {
                let correlation_id = extract_correlation_id(&plugin_event.payload);
                let _ = ctx.handle().emit_plugin_event(
                    PLUGIN_NAME,
                    "error",
                    format_error_reply(&err.to_string(), correlation_id.as_ref()),
                );
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            dispatch_secret_store_event(
                &self.store,
                self.allow_event_get,
                self.allow_event_write,
                ctx.handle(),
                &plugin_event.kind,
                &plugin_event.payload,
            );
        }
    }
}

fn dispatch_secret_store_event<B: SecretBackend>(
    store: &SecretStore<B>,
    allow_event_get: bool,
    allow_event_write: bool,
    handle: &draki_runtime::AppHandle,
    kind: &str,
    payload: &str,
) {
    if payload.len() > MAX_EVENT_PAYLOAD_BYTES {
        let _ = handle.emit_plugin_event(
            PLUGIN_NAME,
            "error",
            "secret-store event payload exceeds maximum allowed size",
        );
        return;
    }

    let correlation_id = extract_correlation_id(payload);

    match kind {
        "has" => match parse_key_payload(payload) {
            Ok(key) => match store.exists(&key) {
                Ok(exists) => {
                    let reply = format_bool_reply("exists", exists, correlation_id.as_ref());
                    let _ = handle.emit_plugin_event(PLUGIN_NAME, "has_result", reply);
                }
                Err(err) => {
                    let sanitized = sanitize_error_message(&err.to_string(), None);
                    let _ = handle.emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        format_error_reply(&sanitized, correlation_id.as_ref()),
                    );
                }
            },
            Err(reason) => {
                let _ = handle.emit_plugin_event(
                    PLUGIN_NAME,
                    "error",
                    format_error_reply(reason, correlation_id.as_ref()),
                );
            }
        },
        "get" => {
            if !allow_event_get {
                let _ = handle.emit_plugin_event(
                    PLUGIN_NAME,
                    "error",
                    format_error_reply(
                        "secret-store `get` over broadcast plugin events is disabled; use SecretStore::get() directly or enable via with_allow_event_get(true)",
                        correlation_id.as_ref(),
                    ),
                );
                return;
            }
            match parse_key_payload(payload) {
                Ok(key) => match store.get(&key) {
                    Ok(secret) => {
                        let encoded = format_secret_reply(&secret, correlation_id.as_ref());
                        let _ =
                            handle.emit_plugin_event(PLUGIN_NAME, "get_result", encoded.as_str());
                    }
                    Err(err) => {
                        let sanitized = sanitize_error_message(&err.to_string(), None);
                        let _ = handle.emit_plugin_event(
                            PLUGIN_NAME,
                            "error",
                            format_error_reply(&sanitized, correlation_id.as_ref()),
                        );
                    }
                },
                Err(reason) => {
                    let _ = handle.emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        format_error_reply(reason, correlation_id.as_ref()),
                    );
                }
            }
        }
        "set" => {
            if !allow_event_write {
                let _ = handle.emit_plugin_event(
                    PLUGIN_NAME,
                    "error",
                    format_error_reply(
                        "secret-store `set` over broadcast plugin events is disabled; use SecretStore::set() directly or enable via with_allow_event_write(true)",
                        correlation_id.as_ref(),
                    ),
                );
                return;
            }
            match parse_set_payload(payload) {
                Ok((key, secret)) => match store.set(&key, secret.clone()) {
                    Ok(()) => {
                        let reply = format_bool_reply("ok", true, correlation_id.as_ref());
                        let _ = handle.emit_plugin_event(PLUGIN_NAME, "set_result", reply);
                    }
                    Err(err) => {
                        let sanitized = sanitize_error_message(&err.to_string(), Some(&secret));
                        let _ = handle.emit_plugin_event(
                            PLUGIN_NAME,
                            "error",
                            format_error_reply(&sanitized, correlation_id.as_ref()),
                        );
                    }
                },
                Err(reason) => {
                    let _ = handle.emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        format_error_reply(reason, correlation_id.as_ref()),
                    );
                }
            }
        }
        "delete" => {
            if !allow_event_write {
                let _ = handle.emit_plugin_event(
                    PLUGIN_NAME,
                    "error",
                    format_error_reply(
                        "secret-store `delete` over broadcast plugin events is disabled; use SecretStore::delete() directly or enable via with_allow_event_write(true)",
                        correlation_id.as_ref(),
                    ),
                );
                return;
            }
            match parse_key_payload(payload) {
                Ok(key) => match store.delete(&key) {
                    Ok(()) => {
                        let reply = format_bool_reply("ok", true, correlation_id.as_ref());
                        let _ = handle.emit_plugin_event(PLUGIN_NAME, "delete_result", reply);
                    }
                    Err(err) => {
                        let sanitized = sanitize_error_message(&err.to_string(), None);
                        let _ = handle.emit_plugin_event(
                            PLUGIN_NAME,
                            "error",
                            format_error_reply(&sanitized, correlation_id.as_ref()),
                        );
                    }
                },
                Err(reason) => {
                    let _ = handle.emit_plugin_event(
                        PLUGIN_NAME,
                        "error",
                        format_error_reply(reason, correlation_id.as_ref()),
                    );
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use draki_runtime::{AppCommand, AppLifecycle, CommandTryRecvError, EngineKind, PluginEvent};

    use super::*;

    struct SetOnlyFailingBackend {
        existing: InMemorySecretBackend,
    }

    impl SecretBackend for SetOnlyFailingBackend {
        fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
            self.existing.get(service, key)
        }

        fn set(
            &self,
            _service: &str,
            _key: &str,
            _value: &SecretValue,
        ) -> Result<(), SecretStoreError> {
            Err(SecretStoreError::BackendFailed {
                operation: "set",
                message: "storage quota exceeded".to_string(),
            })
        }

        fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
            self.existing.delete(service, key)
        }
    }

    struct FailingBackend;

    impl SecretBackend for FailingBackend {
        fn get(&self, _service: &str, _key: &str) -> Result<SecretValue, SecretStoreError> {
            Err(SecretStoreError::BackendFailed {
                operation: "get",
                message: "keychain locked".to_string(),
            })
        }

        fn set(
            &self,
            _service: &str,
            _key: &str,
            _value: &SecretValue,
        ) -> Result<(), SecretStoreError> {
            Err(SecretStoreError::BackendFailed {
                operation: "set",
                message: "keychain locked".to_string(),
            })
        }

        fn delete(&self, _service: &str, _key: &str) -> Result<(), SecretStoreError> {
            Err(SecretStoreError::BackendFailed {
                operation: "delete",
                message: "keychain locked".to_string(),
            })
        }
    }

    #[test]
    fn secret_value_and_in_memory_backend_always_redact_secrets() {
        let raw = "super-secret-api-token-98765";
        let secret = SecretValue::new(raw);

        let debug_repr = format!("{secret:?}");
        let display_repr = format!("{secret}");
        assert_eq!(debug_repr, "SecretValue(\"[REDACTED]\")");
        assert_eq!(display_repr, "[REDACTED]");
        assert!(!debug_repr.contains(raw));
        assert!(!display_repr.contains(raw));
        assert_eq!(secret.expose(), raw);
        assert_eq!(secret.len(), raw.len());
        assert!(!secret.is_empty());

        let backend = InMemorySecretBackend::new();
        backend.set("dev.draki.app", "token", &secret).unwrap();
        let backend_debug = format!("{backend:?}");
        assert!(!backend_debug.contains(raw));
        assert!(backend_debug.contains("entry_count: 1"));
    }

    #[test]
    fn secret_value_constant_time_partial_eq_handles_equal_different_and_mismatched_lengths() {
        let base = SecretValue::new("token-alpha-12345");
        let same = SecretValue::new("token-alpha-12345");
        let diff_first = SecretValue::new("Xoken-alpha-12345");
        let diff_middle = SecretValue::new("token-Xlpha-12345");
        let diff_last = SecretValue::new("token-alpha-1234X");
        let shorter = SecretValue::new("token-alpha-1234");
        let longer = SecretValue::new("token-alpha-123456");
        let empty_a = SecretValue::new("");
        let empty_b = SecretValue::new("");

        assert_eq!(base, base);
        assert_eq!(base, same);
        assert_eq!(same, base);
        assert_eq!(empty_a, empty_b);

        assert_ne!(base, diff_first);
        assert_ne!(base, diff_middle);
        assert_ne!(base, diff_last);
        assert_ne!(base, shorter);
        assert_ne!(shorter, base);
        assert_ne!(base, longer);
        assert_ne!(base, empty_a);
        assert_ne!(empty_a, base);
    }

    #[test]
    fn rejects_empty_whitespace_control_char_and_oversized_identifiers_and_payloads() {
        let backend = Arc::new(InMemorySecretBackend::new());
        let oversized_service = "s".repeat(MAX_SERVICE_BYTES + 1);
        let oversized_key = "k".repeat(MAX_KEY_BYTES + 1);

        for bad_service in [
            "",
            "   ",
            " dev.draki",
            "dev.draki ",
            "bad\nservice",
            "bad\0svc",
            "bad\x1bservice",
            oversized_service.as_str(),
        ] {
            let err = SecretStore::with_backend(bad_service, Arc::clone(&backend))
                .err()
                .expect("invalid service must fail");
            assert!(matches!(err, SecretStoreError::InvalidService { .. }));
            // Direct backend calls also enforce service hygiene.
            assert!(matches!(
                backend.get(bad_service, "valid_key"),
                Err(SecretStoreError::InvalidService { .. })
            ));
        }

        let store = SecretStore::with_backend("dev.draki.app", Arc::clone(&backend)).unwrap();
        for bad_key in [
            "",
            "   ",
            " key",
            "key ",
            "bad\rkey",
            "bad\0key",
            "bad\x07key",
            oversized_key.as_str(),
        ] {
            assert!(matches!(
                store.set(bad_key, "val"),
                Err(SecretStoreError::InvalidKey { .. })
            ));
            assert!(matches!(
                store.get(bad_key),
                Err(SecretStoreError::InvalidKey { .. })
            ));
            assert!(matches!(
                store.delete(bad_key),
                Err(SecretStoreError::InvalidKey { .. })
            ));
            assert!(matches!(
                store.exists(bad_key),
                Err(SecretStoreError::InvalidKey { .. })
            ));
            assert!(matches!(
                store.rotate(bad_key, "next"),
                Err(SecretStoreError::InvalidKey { .. })
            ));
            assert!(matches!(
                backend.set("dev.draki.app", bad_key, &SecretValue::new("val")),
                Err(SecretStoreError::InvalidKey { .. })
            ));
        }

        // Exact boundary succeeds; MAX_SECRET_BYTES + 1 fails without leaking secret contents.
        let exact_secret = "x".repeat(MAX_SECRET_BYTES);
        store
            .set("max_ok", exact_secret.as_str())
            .expect("MAX_SECRET_BYTES secret must succeed");
        assert_eq!(store.get("max_ok").unwrap().len(), MAX_SECRET_BYTES);

        let secret_marker = "SENSITIVE_PAYLOAD_MARKER_DO_NOT_LEAK_";
        let too_big_raw = format!("{secret_marker}{}", "y".repeat(MAX_SECRET_BYTES));
        let err = store
            .set("too_big", too_big_raw.as_str())
            .expect_err("oversized secret must be rejected");
        assert_eq!(
            err,
            SecretStoreError::SecretTooLarge {
                byte_len: too_big_raw.len(),
                max_bytes: MAX_SECRET_BYTES,
            }
        );
        assert!(
            !err.to_string().contains(secret_marker),
            "SecretTooLarge display must never leak secret bytes"
        );
        assert!(matches!(
            store.rotate("max_ok", too_big_raw.as_str()),
            Err(SecretStoreError::SecretTooLarge { .. })
        ));
    }

    #[test]
    fn cross_os_error_normalization_maps_macos_linux_windows_and_never_leaks_secrets() {
        let secret = SecretValue::new("top-secret-credential-value-777");

        // 1. NotFound normalization across macOS (-25300 / errSecItemNotFound) and Windows (0x80070490 / 1168).
        for raw_not_found in [
            "OSStatus -25300: errSecItemNotFound",
            "Windows error 0x80070490: Element not found. (os error 1168)",
            "Credential not found in native store",
        ] {
            assert_eq!(
                normalize_platform_failure(
                    "get",
                    "dev.draki.app",
                    "oauth",
                    raw_not_found,
                    false,
                    Some(&secret),
                ),
                SecretStoreError::NotFound {
                    service: "dev.draki.app".to_string(),
                    key: "oauth".to_string(),
                },
                "expected NotFound for {raw_not_found:?}"
            );
        }

        // 2. Locked / access-denied normalization across macOS Keychain, Linux Secret Service, and Windows Credential Manager.
        for raw_locked in [
            format!(
                "errSecInteractionNotAllowed (-25308) while writing {}",
                secret.expose()
            ),
            format!(
                "Cannot create an item in a locked collection for payload {:?}",
                secret.expose()
            ),
            "ERROR_NO_SUCH_LOGON_SESSION (0x80070520 / os error 1312)".to_string(),
        ] {
            let err = normalize_platform_failure(
                "set",
                "dev.draki.app",
                "oauth",
                &raw_locked,
                false,
                Some(&secret),
            );
            match err {
                SecretStoreError::BackendFailed {
                    operation: "set",
                    message,
                } => {
                    assert!(
                        message.starts_with("credential store access denied or locked:"),
                        "unexpected normalized message: {message}"
                    );
                    assert!(
                        !message.contains(secret.expose()),
                        "secret leaked in normalized error: {message}"
                    );
                }
                other => panic!("expected BackendFailed, got {other:?}"),
            }
        }

        // 3. Headless Linux D-Bus / Secret Service unavailable normalization.
        let dbus_err = normalize_platform_failure(
            "get",
            "dev.draki.app",
            "oauth",
            "org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.secrets was not provided",
            false,
            None,
        );
        assert!(matches!(
            dbus_err,
            SecretStoreError::BackendFailed {
                operation: "get",
                ref message,
            } if message.starts_with("credential store service unavailable:")
        ));

        // 4. Keyring variants (BadEncoding, Ambiguous, TooLong, Invalid, NoEntry) never leak raw bytes or credential structs.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let bad_enc = map_keyring_error(
                "get",
                "dev.draki.app",
                "oauth",
                keyring::Error::BadEncoding(vec![0xff, 0xfe, b's', b'e', b'c', b'r', b'e', b't']),
                None,
            );
            assert_eq!(
                bad_enc,
                SecretStoreError::BackendFailed {
                    operation: "get",
                    message: "stored credential data is not valid UTF-8".to_string(),
                }
            );

            let ambig = map_keyring_error(
                "get",
                "dev.draki.app",
                "oauth",
                keyring::Error::Ambiguous(Vec::new()),
                None,
            );
            assert_eq!(
                ambig,
                SecretStoreError::BackendFailed {
                    operation: "get",
                    message: "ambiguous credential entry (0 matching items)".to_string(),
                }
            );

            let win_blob_too_long = map_keyring_error(
                "set",
                "dev.draki.app",
                "oauth",
                keyring::Error::TooLong("password".to_string(), 2560),
                Some(&secret),
            );
            assert_eq!(
                win_blob_too_long,
                SecretStoreError::SecretTooLarge {
                    byte_len: secret.len(),
                    max_bytes: 2560,
                }
            );

            let invalid_user = map_keyring_error(
                "set",
                "dev.draki.app",
                "oauth",
                keyring::Error::Invalid(
                    "username".to_string(),
                    format!("rejected {}", secret.expose()),
                ),
                Some(&secret),
            );
            assert_eq!(
                invalid_user,
                SecretStoreError::InvalidKey {
                    reason: "rejected [REDACTED]".to_string(),
                }
            );
        }
    }

    #[test]
    fn supports_set_get_exists_rotate_delete_and_service_isolation() {
        let backend = Arc::new(InMemorySecretBackend::new());
        let alpha = SecretStore::with_backend("dev.draki.alpha", Arc::clone(&backend)).unwrap();
        let beta = SecretStore::with_backend("dev.draki.beta", Arc::clone(&backend)).unwrap();

        assert!(!alpha.exists("api_key").unwrap());
        assert_eq!(
            alpha.get("api_key").unwrap_err(),
            SecretStoreError::NotFound {
                service: "dev.draki.alpha".to_string(),
                key: "api_key".to_string(),
            }
        );

        // Rotate on absent key inserts new secret and returns None.
        let prev = alpha.rotate("api_key", "v1-secret").unwrap();
        assert_eq!(prev, None);
        assert!(alpha.exists("api_key").unwrap());
        assert_eq!(alpha.get("api_key").unwrap().expose(), "v1-secret");

        // Rotate on existing key returns old secret and stores new secret.
        let rotated = alpha.rotate("api_key", "v2-secret").unwrap();
        assert_eq!(rotated.as_ref().map(SecretValue::expose), Some("v1-secret"));
        assert_eq!(alpha.get("api_key").unwrap().expose(), "v2-secret");

        // Namespace isolation: beta cannot see alpha's secret and writes independently.
        assert!(!beta.exists("api_key").unwrap());
        beta.set("api_key", "beta-secret").unwrap();
        assert_eq!(alpha.get("api_key").unwrap().expose(), "v2-secret");
        assert_eq!(beta.get("api_key").unwrap().expose(), "beta-secret");

        // Deleting from alpha leaves beta untouched and makes subsequent delete return NotFound.
        alpha.delete("api_key").unwrap();
        assert!(!alpha.exists("api_key").unwrap());
        assert_eq!(beta.get("api_key").unwrap().expose(), "beta-secret");
        assert_eq!(
            alpha.delete("api_key").unwrap_err(),
            SecretStoreError::NotFound {
                service: "dev.draki.alpha".to_string(),
                key: "api_key".to_string(),
            }
        );

        // Direct set() overwrite and intra-service multi-key isolation.
        alpha.set("sibling_key", "stay-intact").unwrap();
        alpha.set("overwrite_key", "initial").unwrap();
        alpha.set("overwrite_key", "updated").unwrap();
        assert_eq!(alpha.get("overwrite_key").unwrap().expose(), "updated");
        alpha.delete("overwrite_key").unwrap();
        assert!(!alpha.exists("overwrite_key").unwrap());
        assert_eq!(alpha.get("sibling_key").unwrap().expose(), "stay-intact");

        // Empty string secrets are valid and still redacted.
        alpha.set("empty_secret", "").unwrap();
        let empty = alpha.get("empty_secret").unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.expose(), "");
        assert_eq!(format!("{empty:?}"), "SecretValue(\"[REDACTED]\")");

        // Backend failures preserve exact operation and message across every store method.
        let failing = SecretStore::with_backend("dev.draki.fail", FailingBackend).unwrap();
        let expected_err = |operation: &'static str| SecretStoreError::BackendFailed {
            operation,
            message: "keychain locked".to_string(),
        };
        assert_eq!(
            failing.set("token", "val").unwrap_err(),
            expected_err("set")
        );
        assert_eq!(failing.get("token").unwrap_err(), expected_err("get"));
        assert_eq!(failing.delete("token").unwrap_err(), expected_err("delete"));
        assert_eq!(failing.exists("token").unwrap_err(), expected_err("get"));
        assert_eq!(
            failing.rotate("token", "next").unwrap_err(),
            expected_err("get")
        );

        // Rotate propagates write errors even when reading the previous value succeeded.
        let partial_backend = SetOnlyFailingBackend {
            existing: InMemorySecretBackend::new(),
        };
        partial_backend
            .existing
            .set("dev.draki.partial", "token", &SecretValue::new("old-val"))
            .unwrap();
        let partial_store =
            SecretStore::with_backend("dev.draki.partial", partial_backend).unwrap();
        assert!(matches!(
            partial_store.rotate("token", "new-val"),
            Err(SecretStoreError::BackendFailed {
                operation: "set",
                ..
            })
        ));
        assert_eq!(partial_store.get("token").unwrap().expose(), "old-val");
    }

    #[test]
    fn plugin_registers_across_all_engines_and_targets_and_contributes_keychain_metadata() {
        let backend = Arc::new(InMemorySecretBackend::new());

        let web_plugin = SecretStorePlugin::web("dev.draki.web").unwrap();
        assert_eq!(web_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(web_plugin.supported_engines(), ALL_ENGINES);
        let meta = web_plugin.metadata();
        assert!(meta.supports_target(TargetPlatform::Wasm));
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));

        web_plugin
            .store()
            .set("session_token", "web-tok-123")
            .unwrap();
        assert_eq!(
            web_plugin.store().get("session_token").unwrap().expose(),
            "web-tok-123"
        );

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        wasm_host
            .register_plugin(web_plugin)
            .expect("secret-store plugin must register on web engine + wasm target");
        wasm_host.boot().expect("web lifecycle boots cleanly");
        assert_eq!(wasm_host.plugin_names(), vec![PLUGIN_NAME]);

        for bad_group in ["", "   ", " TEAM123", "TEAM123 ", "TEAM\n123"] {
            let invalid_group =
                SecretStorePlugin::with_backend("dev.draki.app", Arc::clone(&backend))
                    .unwrap()
                    .with_keychain_access_group(bad_group);
            assert!(matches!(
                invalid_group,
                Err(SecretStoreError::InvalidService { ref reason })
                    if reason.contains("invalid keychain access group")
            ));
        }

        // Default plugin without keychain access group emits empty bundle metadata.
        let default_plugin =
            SecretStorePlugin::with_backend("dev.draki.default", Arc::clone(&backend)).unwrap();
        assert_eq!(
            default_plugin.bundle_metadata(),
            PluginBundleMetadata::default()
        );

        let mut host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let plugin = SecretStorePlugin::with_backend("dev.draki.app", Arc::clone(&backend))
            .unwrap()
            .with_keychain_access_group("TEAM123.dev.draki.app")
            .unwrap();
        plugin.store().set("refresh_token", "tok-abc").unwrap();

        host.register_plugin(plugin)
            .expect("register secret-store plugin");
        host.boot().expect("boot lifecycle");

        assert_eq!(host.plugin_names(), vec![PLUGIN_NAME]);
        let meta = host.merged_bundle_metadata();
        assert_eq!(
            meta.entitlements,
            vec!["keychain-access-groups:TEAM123.dev.draki.app"]
        );
        assert_eq!(
            backend
                .get("dev.draki.app", "refresh_token")
                .unwrap()
                .expose(),
            "tok-abc"
        );
    }

    #[test]
    fn web_session_secret_backend_namespaces_keys_redacts_debug_and_supports_crud() {
        assert_eq!(
            WebSessionSecretBackend::storage_key("dev.draki.app", "oauth"),
            "draki:secret:13:dev.draki.app:oauth"
        );
        assert_ne!(
            WebSessionSecretBackend::storage_key("a:b", "c"),
            WebSessionSecretBackend::storage_key("a", "b:c")
        );

        let backend = Arc::new(WebSessionSecretBackend::new());
        assert!(!backend.uses_session_storage());
        assert!(WebSessionSecretBackend::with_session_storage().uses_session_storage());
        let alpha = SecretStore::with_backend("dev.draki.alpha", Arc::clone(&backend)).unwrap();
        let beta = SecretStore::with_backend("dev.draki.beta", Arc::clone(&backend)).unwrap();

        assert!(!alpha.exists("token").unwrap());
        alpha.set("token", "secret-web-token-xyz").unwrap();
        assert!(alpha.exists("token").unwrap());
        assert_eq!(alpha.get("token").unwrap().expose(), "secret-web-token-xyz");
        assert!(!beta.exists("token").unwrap());

        // Debug representation must never leak secret contents.
        let debug_str = format!("{backend:?}");
        assert!(!debug_str.contains("secret-web-token-xyz"));
        assert!(debug_str.contains("entry_count: 1"));

        let prev = alpha.rotate("token", "secret-web-token-v2").unwrap();
        assert_eq!(
            prev.as_ref().map(SecretValue::expose),
            Some("secret-web-token-xyz")
        );
        assert_eq!(alpha.get("token").unwrap().expose(), "secret-web-token-v2");

        alpha.delete("token").unwrap();
        assert!(!alpha.exists("token").unwrap());
        assert_eq!(
            alpha.delete("token").unwrap_err(),
            SecretStoreError::NotFound {
                service: "dev.draki.alpha".to_string(),
                key: "token".to_string(),
            }
        );
    }

    struct SecretLeakingErrorBackend;

    impl SecretBackend for SecretLeakingErrorBackend {
        fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
            Err(SecretStoreError::NotFound {
                service: service.to_string(),
                key: key.to_string(),
            })
        }

        fn set(
            &self,
            _service: &str,
            _key: &str,
            value: &SecretValue,
        ) -> Result<(), SecretStoreError> {
            Err(SecretStoreError::BackendFailed {
                operation: "set",
                message: format!("rejected credential value `{}`", value.expose()),
            })
        }

        fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
            Err(SecretStoreError::NotFound {
                service: service.to_string(),
                key: key.to_string(),
            })
        }
    }

    #[test]
    fn on_event_handles_has_set_get_opt_in_delete_and_ignores_unrelated_or_reply_events() {
        let backend = Arc::new(InMemorySecretBackend::new());
        let mut default_host = AppLifecycle::with_target_and_capacity(
            "SecretDefaultGetDisabled",
            "dev.draki.secret.default",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let default_rx = default_host.command_receiver();
        let default_plugin =
            SecretStorePlugin::with_backend("dev.draki.secret.default", Arc::clone(&backend))
                .expect("create default secret-store plugin");
        assert!(!default_plugin.allows_event_get());
        default_plugin
            .store()
            .set("private_key", "never-broadcast")
            .unwrap();
        default_host
            .register_plugin(default_plugin)
            .expect("register default plugin");
        default_host.boot().expect("boot default lifecycle");

        // Broadcast `get` is denied by default so secrets are not exposed to arbitrary listeners.
        default_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "get",
            "private_key",
        )));
        assert_eq!(
            default_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                "secret-store `get` over broadcast plugin events is disabled; use SecretStore::get() directly or enable via with_allow_event_get(true)"
            ))
        );

        let mut host = AppLifecycle::with_target_and_capacity(
            "SecretEvents",
            "dev.draki.secret.events",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        let plugin =
            SecretStorePlugin::with_backend("dev.draki.secret.events", Arc::clone(&backend))
                .expect("create secret-store plugin")
                .with_allow_event_get(true)
                .with_allow_event_write(true);
        assert!(plugin.allows_event_get());
        host.register_plugin(plugin).expect("register plugin");
        host.boot().expect("boot lifecycle");

        // 1. `has` returns false before secret exists.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "has",
            "api_token",
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "has_result", "false"))
        );

        // 2. `set` decodes literal spec JSON escapes, persists exact raw value, and never echoes it.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set",
            r#"{"key":"api_token","value":"tok-\"line1\"\n\\end"}"#,
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "set_result", "true"))
        );
        assert_eq!(
            backend
                .get("dev.draki.secret.events", "api_token")
                .expect("secret must be persisted in backend")
                .expose(),
            "tok-\"line1\"\n\\end"
        );

        // 3. `has` accepts JSON object or JSON string payloads and returns true.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "has",
            r#"{"key":"api_token"}"#,
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "has_result", "true"))
        );

        // 4. Opt-in `get` returns exact RFC 8259 JSON-escaped string literal.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "get",
            r#""api_token""#,
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "get_result",
                r#""tok-\"line1\"\n\\end""#
            ))
        );

        // 5. `delete` removes the secret from the backend and subsequent `has` / `get` reflect removal.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "delete",
            "api_token",
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "delete_result", "true"))
        );
        assert!(matches!(
            backend.get("dev.draki.secret.events", "api_token"),
            Err(SecretStoreError::NotFound { .. })
        ));

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "has",
            "api_token",
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(PLUGIN_NAME, "has_result", "false"))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "get",
            "api_token",
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                "secret `api_token` was not found in service `dev.draki.secret.events`"
            ))
        );

        // 6. Oversized event payloads fail fast without leaking any secret text.
        let huge_payload = format!(
            r#"{{"key":"api_token","value":"NEVER_LEAK_{}"}}"#,
            "z".repeat(MAX_EVENT_PAYLOAD_BYTES)
        );
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set",
            huge_payload,
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                "secret-store event payload exceeds maximum allowed size"
            ))
        );

        // 7. Reply events, unknown commands, and other plugins are ignored cleanly.
        for (plugin, kind) in [
            (PLUGIN_NAME, "has_result"),
            (PLUGIN_NAME, "get_result"),
            (PLUGIN_NAME, "set_result"),
            (PLUGIN_NAME, "delete_result"),
            (PLUGIN_NAME, "error"),
            (PLUGIN_NAME, "unknown_op"),
            ("other-plugin", "get"),
        ] {
            host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                plugin,
                kind,
                "api_token",
            )));
        }
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
    }

    #[test]
    fn on_event_redacts_raw_debug_and_json_escaped_secrets_and_validates_json_cursor() {
        let mut host = AppLifecycle::with_target_and_capacity(
            "SecretRedact",
            "dev.draki.secret.redact",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        let plugin =
            SecretStorePlugin::with_backend("dev.draki.secret.redact", SecretLeakingErrorBackend)
                .expect("create plugin")
                .with_allow_event_write(true);
        host.register_plugin(plugin).expect("register plugin");
        host.boot().expect("boot lifecycle");

        let sensitive = "ultra-secret-password-9999";

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set",
            format!(r#"{{"key":"token","value":"{sensitive}"}}"#),
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                "secret backend failed during `set`: rejected credential value `[REDACTED]`"
            ))
        );

        // Debug-escaped and JSON-escaped secret forms are also redacted; empty secret is a no-op.
        let multiline_secret = SecretValue::new("line1\n\"quoted\"\\tail");
        let debug_leaked = format!("backend err: {:?}", multiline_secret.expose());
        let sanitized_debug = sanitize_error_message(&debug_leaked, Some(&multiline_secret));
        assert_eq!(sanitized_debug, "backend err: \"[REDACTED]\"");
        let json_leaked = r#"failed value=line1\n\"quoted\"\\tail"#;
        let sanitized_json = sanitize_error_message(json_leaked, Some(&multiline_secret));
        assert_eq!(sanitized_json, "failed value=[REDACTED]");
        assert_eq!(
            sanitize_error_message("keep message intact", Some(&SecretValue::new(""))),
            "keep message intact"
        );

        // Malformed `set` payload emits exact parse error without echoing secret text.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set",
            format!(r#"{{"key":"token","value":"{sensitive}"#),
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                "invalid secret-store `set` payload: expected JSON object with string `key` and `value` fields"
            ))
        );

        // Missing `value` field and invalid whitespace key emit exact reasons.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set",
            r#"{"key":"token"}"#,
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                "invalid secret-store `set` payload: missing required `value` field"
            ))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "delete",
            " bad_key ",
        )));
        assert_eq!(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                "invalid secret key: must not have leading or trailing whitespace"
            ))
        );
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));

        // JsonCursor Unicode escapes, surrogate pairs, and strict rejection boundaries.
        assert_eq!(
            JsonCursor::new(r#""\u0041\uD83D\uDE00\/\b\f\t\r\n""#)
                .parse_string()
                .as_deref()
                .map(String::as_str),
            Some("A\u{1F600}/\u{0008}\u{000c}\t\r\n")
        );
        for malformed in [
            r#""\uD83D""#,       // lone high surrogate
            r#""\uDE00""#,       // lone low surrogate
            r#""\uD83D\u0041""#, // high surrogate followed by non-low
            "\"\\u\u{1F600}\"",  // multi-byte UTF-8 after \u (char boundary check)
            "\"raw\nnewline\"",  // unescaped control char
            "\"raw\0nul\"",      // unescaped NUL
            r#""\q""#,           // unknown escape
        ] {
            assert!(
                JsonCursor::new(malformed).parse_string().is_none(),
                "malformed JSON string `{malformed:?}` must be rejected"
            );
        }
        assert!(
            JsonCursor::new(r#"{"key":"a","key":"b"}"#)
                .parse_string_object()
                .is_none()
        );
        assert!(
            JsonCursor::new(r#"{"key":"a"} trailing"#)
                .parse_string_object()
                .is_none()
        );
        assert!(parse_key_payload(r#"{"other":"x"}"#).is_err());
        assert!(parse_key_payload(r#""k" extra"#).is_err());
        assert!(parse_set_payload(r#"{"value":"only-val"}"#).is_err());
    }

    #[test]
    fn web_secret_backend_prevents_key_collisions_defaults_ephemeral_and_os_keyring_is_desktop_only()
     {
        // Length-prefixed keys prevent `(service="a:b", key="c")` from colliding with `(service="a", key="b:c")`.
        assert_eq!(
            WebSessionSecretBackend::storage_key("a:b", "c"),
            "draki:secret:3:a:b:c"
        );
        assert_eq!(
            WebSessionSecretBackend::storage_key("a", "b:c"),
            "draki:secret:1:a:b:c"
        );

        let shared_web = Arc::new(WebSessionSecretBackend::new());
        assert!(!shared_web.uses_session_storage());
        assert!(format!("{shared_web:?}").contains("ephemeral-in-memory"));
        let store_ab = SecretStore::with_backend("a:b", Arc::clone(&shared_web)).unwrap();
        let store_a = SecretStore::with_backend("a", Arc::clone(&shared_web)).unwrap();
        store_ab.set("c", "secret-from-ab").unwrap();
        store_a.set("b:c", "secret-from-a").unwrap();
        assert_eq!(store_ab.get("c").unwrap().expose(), "secret-from-ab");
        assert_eq!(store_a.get("b:c").unwrap().expose(), "secret-from-a");
        store_ab.delete("c").unwrap();
        assert!(!store_ab.exists("c").unwrap());
        assert_eq!(store_a.get("b:c").unwrap().expose(), "secret-from-a");

        // Explicit sessionStorage opt-in constructor reports mode and keeps debug redacted.
        let opt_in = WebSessionSecretBackend::with_session_storage();
        assert!(opt_in.uses_session_storage());
        assert!(format!("{opt_in:?}").contains("window.sessionStorage"));
        opt_in
            .set("svc", "tok", &SecretValue::new("opt-in-val"))
            .unwrap();
        assert_eq!(opt_in.get("svc", "tok").unwrap().expose(), "opt-in-val");
        assert!(!format!("{opt_in:?}").contains("opt-in-val"));

        // Backend-driven capabilities: OsKeyringBackend is desktop-only, rejecting Web/Wasm.
        let os_plugin = SecretStorePlugin::new("dev.draki.os").unwrap();
        assert_eq!(os_plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(os_plugin.supported_engines(), DESKTOP_ENGINES);
        assert!(!os_plugin.metadata().supports_target(TargetPlatform::Wasm));
        assert!(os_plugin.metadata().supports_engine(EngineKind::Iced));
        assert!(os_plugin.metadata().supports_engine(EngineKind::Gpui));

        let mut web_host = AppLifecycle::with_target_and_capacity(
            "WebHost",
            "dev.draki.webhost",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        assert!(matches!(
            web_host.register_plugin(os_plugin),
            Err(draki_runtime::PluginError::UnsupportedPlatform {
                plugin: PLUGIN_NAME,
                target: TargetPlatform::Wasm,
            })
        ));
    }

    #[test]
    fn mock_io_routes_default_constructor_echoes_correlation_ids_and_journals_monotonically() {
        let hub = Arc::new(MockIoHub::new());
        let _guard = draki_runtime::mock_io::install_scoped(Arc::clone(&hub));

        let plugin = SecretStorePlugin::new("dev.draki.mock")
            .expect("create mock secret-store plugin")
            .with_allow_event_get(true)
            .with_allow_event_write(true);
        assert_eq!(plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(plugin.supported_engines(), ALL_ENGINES);

        let mut host = AppLifecycle::with_target_and_capacity(
            "MockSecret",
            "dev.draki.mocksecret",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("mock secret-store must register on ALL_TARGETS");
        host.boot().expect("boot mock secret-store");

        // Numeric correlationId / requestId are accepted and echoed in replies.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "has",
            r#"{"key":"api_key","correlationId":1}"#,
        )));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "has_result",
                r#"{"exists":false,"correlationId":1}"#
            ))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "set",
            r#"{"key":"api_key","value":"s3cr3t","requestId":2}"#,
        )));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "set_result",
                r#"{"ok":true,"correlationId":2}"#
            ))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "get",
            r#"{"key":"api_key","correlationId":3}"#,
        )));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "get_result",
                r#"{"value":"s3cr3t","correlationId":3}"#
            ))
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "delete",
            r#"{"key":"api_key","correlation_id":"req-4"}"#,
        )));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "delete_result",
                r#"{"ok":true,"correlationId":"req-4"}"#
            ))
        );

        // Error reply also echoes numeric correlationId.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "get",
            r#"{"key":"api_key","correlationId":5}"#,
        )));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "error",
                r#"{"error":"secret `api_key` was not found in service `dev.draki.mock`","correlationId":5}"#
            ))
        );

        // Non-correlation numeric fields remain rejected.
        assert!(parse_key_payload(r#"{"key":123}"#).is_err());
        assert!(parse_set_payload(r#"{"key":"k","value":123}"#).is_err());

        // Debug representation of MockIoSecretBackend never leaks secrets.
        let mock_backend = MockIoSecretBackend::new(Arc::clone(&hub));
        mock_backend
            .set("dev.draki.mock", "dbg", &SecretValue::new("never-print-me"))
            .unwrap();
        let dbg_str = format!("{mock_backend:?}");
        assert!(!dbg_str.contains("never-print-me"));
        assert!(dbg_str.contains("entry_count: 1"));

        let journal = hub.journal();
        let ops: Vec<&str> = journal.iter().map(|e| e.op.as_str()).collect();
        assert_eq!(ops, vec!["has", "set", "get", "delete", "get", "set"]);
        let seqs: Vec<u64> = journal.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn on_event_offloads_blocking_keyring_io_without_stalling_caller_thread() {
        struct GatedSecretBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: Mutex<std::sync::mpsc::Receiver<()>>,
        }

        impl SecretBackend for GatedSecretBackend {
            fn get(&self, _service: &str, _key: &str) -> Result<SecretValue, SecretStoreError> {
                let _ = self.entered_tx.send(());
                let _ = draki_runtime::lock_or_recover(&self.release_rx).recv();
                Ok(SecretValue::new("offloaded-token"))
            }

            fn set(
                &self,
                _service: &str,
                _key: &str,
                _value: &SecretValue,
            ) -> Result<(), SecretStoreError> {
                Ok(())
            }

            fn delete(&self, _service: &str, _key: &str) -> Result<(), SecretStoreError> {
                Ok(())
            }
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let backend = GatedSecretBackend {
            entered_tx,
            release_rx: Mutex::new(release_rx),
        };

        let mut host = AppLifecycle::with_target_and_capacity(
            "OffloadSecret",
            "dev.draki.secret.offload",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            8,
        );
        let rx = host.command_receiver();
        let plugin = SecretStorePlugin::with_backend("dev.draki.secret.offload", backend)
            .expect("valid service")
            .with_allow_event_get(true);
        host.register_plugin(plugin).expect("register");
        host.boot().expect("boot");

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            "get",
            r#"{"key":"session","correlationId":"req-offload"}"#,
        )));

        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker thread must enter backend without blocking caller");
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        release_tx.send(()).expect("release worker");
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected offloaded get_result"),
            AppCommand::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                "get_result",
                r#"{"value":"offloaded-token","correlationId":"req-offload"}"#
            ))
        );
        host.shutdown();
    }

    #[test]
    fn cargo_manifest_gates_linux_secret_service_strictly_to_linux_target() {
        fn target_section(raw_manifest: &str, header: &str) -> String {
            let normalized = raw_manifest.replace("\r\n", "\n");
            let after_header = normalized
                .split_once(header)
                .map(|(_, rest)| rest.trim_start_matches('\n'))
                .unwrap_or_else(|| panic!("missing manifest section {header}"));
            after_header
                .split("\n[")
                .next()
                .unwrap_or(after_header)
                .to_string()
        }

        let manifest = include_str!("../Cargo.toml");
        let crlf_manifest = manifest.replace("\r\n", "\n").replace('\n', "\r\n");

        for candidate in [manifest, crlf_manifest.as_str()] {
            let linux_section = target_section(
                candidate,
                r#"[target.'cfg(target_os = "linux")'.dependencies]"#,
            );
            assert!(
                linux_section.contains("sync-secret-service"),
                "Linux target section must enable sync-secret-service"
            );
            assert!(
                linux_section.contains("vendored"),
                "Linux target section must enable vendored"
            );

            for non_linux_header in [
                r#"[target.'cfg(target_os = "macos")'.dependencies]"#,
                r#"[target.'cfg(target_os = "windows")'.dependencies]"#,
            ] {
                let section = target_section(candidate, non_linux_header);
                assert!(!section.contains("sync-secret-service"));
                assert!(!section.contains("vendored"));
            }
        }
    }
}
