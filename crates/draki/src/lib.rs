//! Top-level umbrella facade crate for **Draki**, a compile-time TSX-to-Native
//! declarative routing and view framework for Rust UI engines (Iced, GPUI,
//! and Web/WebAssembly).
//!
//! This crate re-exports the target-agnostic core modules so Rust application logic can
//! depend directly on `draki`:
//!
//! - [`contract`]: Zero-dependency proc-macros (`#[draki_model]`, `#[draki_actions]`, `#[draki_enum]`)
//! - [`ops`]: Pure, borrow-friendly derivation operators mapped 1-to-1 from TypeScript expressions
//! - [`runtime`]: Target-agnostic router, theme, lifecycle, plugin, shortcut, and animation clock primitives
//! - [`prelude`]: Common re-exports for concise imports
//!
//! ```
//! use draki::ops;
//! use draki::prelude::*;
//! use draki::runtime;
//!
//! #[draki_model]
//! #[derive(Default)]
//! struct Counter {
//!     #[draki(set)]
//!     count: i32,
//! }
//!
//! let mut mode = ThemeMode::default();
//! assert!(mode.is_dark());
//! mode.toggle();
//! assert_eq!(mode, runtime::ThemeMode::Light);
//! assert!(ops::str_contains_ci("Draki", "drak"));
//! ```

pub use draki_contract as contract;
pub use draki_ops as ops;
pub use draki_runtime as runtime;

pub use draki_contract::{draki_actions, draki_enum, draki_model};

/// Commonly used Draki macros and target-agnostic runtime types.
pub mod prelude {
    pub use draki_contract::{draki_actions, draki_enum, draki_model};
    pub use draki_runtime::{
        AnimClock, AppCommand, AppHandle, AppLifecycle, BootContext, DrakiPlugin, DrakiRoute,
        EngineKind, GuardDecision, HostWindowConfig, KeyCode, Location, NavigationResult,
        PluginBundleMetadata, PluginError, PluginEvent, PluginMetadata, RouteEvent, RouteGuard,
        Router, RouterMessage, Shortcut, ShortcutBinding, ShortcutModifiers, SystemEvent,
        SystemEventListener, TargetPlatform, ThemeContext, ThemeMessage, ThemeMode,
        ThemePreference, WindowCommand, WindowOpenOptions,
    };
}
