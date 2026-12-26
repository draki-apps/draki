//! Target-agnostic, zero-dependency core runtime primitives shared across all Draki targets.

pub mod clock;
pub mod router;
pub mod theme;

pub use clock::AnimClock;
pub use router::{Location, RouteEvent, Router, RouterMessage, DrakiRoute};
pub use theme::{ThemeContext, ThemeMessage, ThemeMode, ThemePreference};
