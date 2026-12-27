//! Executable BDD runner for `tests/bdd/specs/plugin_secret_store.feature`.

use std::sync::Arc;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_secret_store::{
    InMemorySecretBackend, SecretBackend, SecretStore, SecretStoreError, SecretStorePlugin,
    SecretValue, WebSessionSecretBackend,
};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppLifecycle, DrakiPlugin, EngineKind, TargetPlatform,
};

enum DynamicBackend {
    InMemory(Arc<InMemorySecretBackend>),
    WebSession(Arc<WebSessionSecretBackend>),
}

impl SecretBackend for DynamicBackend {
    fn get(&self, service: &str, key: &str) -> Result<SecretValue, SecretStoreError> {
        match self {
            Self::InMemory(b) => b.get(service, key),
            Self::WebSession(b) => b.get(service, key),
        }
    }

    fn set(&self, service: &str, key: &str, value: &SecretValue) -> Result<(), SecretStoreError> {
        match self {
            Self::InMemory(b) => b.set(service, key, value),
            Self::WebSession(b) => b.set(service, key, value),
        }
    }

    fn delete(&self, service: &str, key: &str) -> Result<(), SecretStoreError> {
        match self {
            Self::InMemory(b) => b.delete(service, key),
            Self::WebSession(b) => b.delete(service, key),
        }
    }
}

fn expand_bad_ident(raw: &str) -> &'static str {
    match raw {
        "" => "",
        "blank" => "   ",
        "padded" => " padded ",
        "newline" => "bad\nident",
        "cr" => "bad\rident",
        "nul" => "bad\0ident",
        other => panic!("unexpected bad identifier token `{other}`"),
    }
}

#[derive(Default)]
struct SecretStoreWorld {
    store: Option<SecretStore<DynamicBackend>>,
    last_rotated_prev: Option<Option<SecretValue>>,
    secret: Option<SecretValue>,
    raw_secret: String,
    keychain_group: Option<String>,
}

impl SecretStoreWorld {
    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "SecretStore rejects invalid service identifiers with InvalidService:" => {
                let backend = Arc::new(InMemorySecretBackend::new());
                for token in step.table_column("service") {
                    let bad = expand_bad_ident(&token);
                    let err = SecretStore::with_backend(bad, Arc::clone(&backend))
                        .err()
                        .expect("invalid service must fail");
                    assert!(matches!(err, SecretStoreError::InvalidService { .. }));
                }
                return;
            }
            "SecretStore rejects invalid keys on set, get, exists, rotate, and delete with InvalidKey:" => {
                let store = SecretStore::with_backend(
                    "dev.draki.valid",
                    Arc::new(InMemorySecretBackend::new()),
                )
                .unwrap();
                for token in step.table_column("key") {
                    let bad = expand_bad_ident(&token);
                    assert!(matches!(
                        store.set(bad, "val"),
                        Err(SecretStoreError::InvalidKey { .. })
                    ));
                    assert!(matches!(
                        store.get(bad),
                        Err(SecretStoreError::InvalidKey { .. })
                    ));
                    assert!(matches!(
                        store.exists(bad),
                        Err(SecretStoreError::InvalidKey { .. })
                    ));
                    assert!(matches!(
                        store.rotate(bad, "val"),
                        Err(SecretStoreError::InvalidKey { .. })
                    ));
                    assert!(matches!(
                        store.delete(bad),
                        Err(SecretStoreError::InvalidKey { .. })
                    ));
                }
                return;
            }
            "Debug formatting equals \"SecretValue(\\\"[REDACTED]\\\")\" and Display equals \"[REDACTED]\"" => {
                let secret = self.secret.as_ref().expect("secret");
                assert_eq!(format!("{secret:?}"), "SecretValue(\"[REDACTED]\")");
                assert_eq!(format!("{secret}"), "[REDACTED]");
                return;
            }
            "neither Debug nor Display nor backend Debug leaks the raw secret" => {
                let secret = self.secret.as_ref().expect("secret");
                assert!(!format!("{secret:?}").contains(&self.raw_secret));
                assert!(!format!("{secret}").contains(&self.raw_secret));
                assert_eq!(secret.expose(), self.raw_secret);
                assert_eq!(secret.len(), self.raw_secret.len());
                assert!(!secret.is_empty());

                let mem = InMemorySecretBackend::new();
                mem.set("dev.draki.app", "token", secret).unwrap();
                assert!(!format!("{mem:?}").contains(&self.raw_secret));

                let web = WebSessionSecretBackend::new();
                web.set("dev.draki.app", "token", secret).unwrap();
                assert!(!format!("{web:?}").contains(&self.raw_secret));
                assert_eq!(
                    WebSessionSecretBackend::storage_key("dev.draki.app", "token"),
                    "draki:secret:13:dev.draki.app:token"
                );
                assert_ne!(
                    WebSessionSecretBackend::storage_key("a:b", "c"),
                    WebSessionSecretBackend::storage_key("a", "b:c")
                );
                return;
            }
            "constant-time equality matches equal values and rejects differing bytes and lengths" => {
                let base = self.secret.as_ref().expect("secret").clone();
                let same = SecretValue::new(self.raw_secret.clone());
                let diff_first = SecretValue::new(format!("X{}", &self.raw_secret[1..]));
                let diff_last = SecretValue::new(format!(
                    "{}X",
                    &self.raw_secret[..self.raw_secret.len() - 1]
                ));
                let shorter = SecretValue::new(&self.raw_secret[..self.raw_secret.len() - 1]);
                let longer = SecretValue::new(format!("{}!", self.raw_secret));

                assert_eq!(base, same);
                assert_ne!(base, diff_first);
                assert_ne!(base, diff_last);
                assert_ne!(base, shorter);
                assert_ne!(base, longer);
                assert_eq!(SecretValue::new(""), SecretValue::new(""));
                assert!(SecretValue::new("").is_empty());
                return;
            }
            "configuring a blank keychain access group fails with InvalidService" => {
                let plugin = SecretStorePlugin::with_backend(
                    "dev.draki.app",
                    InMemorySecretBackend::new(),
                )
                .unwrap();
                let err = plugin
                    .with_keychain_access_group("   ")
                    .err()
                    .expect("blank keychain access group must fail");
                assert!(matches!(err, SecretStoreError::InvalidService { .. }));
                return;
            }
            "SecretStorePlugin registers cleanly across ALL_ENGINES including Iced, Gpui, Tui, and Web on Wasm" => {
                let probe = SecretStorePlugin::web("dev.draki.all").unwrap();
                assert_eq!(probe.supported_targets(), ALL_TARGETS);
                assert_eq!(probe.supported_engines(), ALL_ENGINES);
                for (engine, target) in [
                    (EngineKind::Iced, TargetPlatform::Linux),
                    (EngineKind::Gpui, TargetPlatform::Macos),
                    (EngineKind::Tui, TargetPlatform::Windows),
                    (EngineKind::Web, TargetPlatform::Wasm),
                ] {
                    let mut host = AppLifecycle::with_target_and_capacity(
                        "SecretAll",
                        "dev.draki.secret.all",
                        engine,
                        target,
                        8,
                    );
                    host.register_plugin(SecretStorePlugin::web("dev.draki.all").unwrap())
                        .expect("ALL_ENGINES must accept SecretStorePlugin");
                }
                return;
            }
            _ => {}
        }

        if text.starts_with("a SecretStore backed by \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let backend = match quoted[1] {
                "in-memory" => DynamicBackend::InMemory(Arc::new(InMemorySecretBackend::new())),
                "web-session" => {
                    DynamicBackend::WebSession(Arc::new(WebSessionSecretBackend::new()))
                }
                other => panic!("unknown secret backend `{other}`"),
            };
            self.store = Some(SecretStore::with_backend(quoted[3], backend).unwrap());
            return;
        }

        if let Some(rest) = text.strip_prefix("key \"")
            && let Some(key) = rest.strip_suffix("\" does not exist and get/delete return NotFound")
        {
            let store = self.store.as_ref().expect("store");
            assert!(!store.exists(key).unwrap());
            assert!(matches!(
                store.get(key),
                Err(SecretStoreError::NotFound { key: ref k, .. }) if k == key
            ));
            assert!(matches!(
                store.delete(key),
                Err(SecretStoreError::NotFound { key: ref k, .. }) if k == key
            ));
            return;
        }

        if text.starts_with("I set key \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            self.store
                .as_ref()
                .expect("store")
                .set(quoted[1], quoted[3])
                .expect("set secret");
            return;
        }

        if text.starts_with("key \"") && text.contains("\" exists and exposes \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let store = self.store.as_ref().expect("store");
            assert!(store.exists(quoted[1]).unwrap());
            assert_eq!(store.get(quoted[1]).unwrap().expose(), quoted[3]);
            return;
        }

        if text.starts_with("I rotate key \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let prev = self
                .store
                .as_ref()
                .expect("store")
                .rotate(quoted[1], quoted[3])
                .expect("rotate secret");
            self.last_rotated_prev = Some(prev);
            return;
        }

        if text.starts_with("rotate returned previous secret \"") {
            let quoted: Vec<&str> = text.split('"').collect();
            let prev = self
                .last_rotated_prev
                .as_ref()
                .expect("rotate result")
                .as_ref()
                .expect("previous secret");
            assert_eq!(prev.expose(), quoted[1]);
            assert_eq!(
                self.store
                    .as_ref()
                    .expect("store")
                    .get("api_token")
                    .unwrap()
                    .expose(),
                quoted[3]
            );
            return;
        }

        if let Some(rest) = text.strip_prefix("I delete key \"")
            && let Some(key) = rest.strip_suffix('"')
        {
            self.store
                .as_ref()
                .expect("store")
                .delete(key)
                .expect("delete secret");
            return;
        }

        if let Some(rest) = text.strip_prefix("a SecretValue holding \"")
            && let Some(raw) = rest.strip_suffix('"')
        {
            self.raw_secret = raw.to_string();
            self.secret = Some(SecretValue::new(raw));
            return;
        }

        if let Some(rest) =
            text.strip_prefix("I configure SecretStorePlugin with keychain access group \"")
            && let Some(group) = rest.strip_suffix('"')
        {
            self.keychain_group = Some(group.to_string());
            return;
        }

        if let Some(rest) = text.strip_prefix("merged bundle metadata contains entitlement \"")
            && let Some(expected) = rest.strip_suffix('"')
        {
            let group = self.keychain_group.as_ref().expect("keychain group");
            let plugin = SecretStorePlugin::with_backend(
                "dev.draki.meta",
                InMemorySecretBackend::new(),
            )
            .unwrap()
            .with_keychain_access_group(group.clone())
            .unwrap();
            let mut host = AppLifecycle::with_target_and_capacity(
                "SecretMeta",
                "dev.draki.secret.meta",
                EngineKind::Iced,
                TargetPlatform::Macos,
                8,
            );
            host.register_plugin(plugin).unwrap();
            let merged = host.merged_bundle_metadata();
            assert_eq!(merged.entitlements, vec![expected.to_string()]);
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_secret_store_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_secret_store.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<SecretStoreWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(
        executed, 5,
        "expected all 5 secret-store BDD scenarios (including 2 outline examples) to execute"
    );
}
