//! RAII terminal lifecycle guard entering raw mode, alternate screen, and optional mouse capture.

use std::io::{self, Stdout, Write};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::error::TuiError;

static PANIC_HOOK_ONCE: Once = Once::new();
static ACTIVE_TERMINAL_GUARDS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_MOUSE_GUARDS: AtomicUsize = AtomicUsize::new(0);
static PANIC_RESTORE_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Restores active terminal state through `ops` before invoking `prev` when any
/// [`TerminalGuard`] is active, with re-entrancy protection via `PANIC_RESTORE_IN_PROGRESS`.
fn restore_active_terminal_with<O: TerminalLifecycleOps>(ops: &mut O, prev: impl FnOnce()) {
    if ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire) > 0
        && PANIC_RESTORE_IN_PROGRESS
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        scopeguard::defer! {
            PANIC_RESTORE_IN_PROGRESS.store(false, Ordering::Release);
        }
        let disable_mouse = ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire) > 0;
        let _ = ops.show_cursor();
        if disable_mouse {
            let _ = ops.disable_mouse_capture();
        }
        let _ = ops.leave_alternate_screen();
        let _ = ops.leave_raw_mode();
    }
    prev();
}

fn install_panic_hook_once(once: &Once, install: impl FnOnce()) {
    once.call_once(install);
}

/// Installs a one-time chained panic hook that restores any active [`TerminalGuard`] before
/// forwarding to the previously installed panic hook. Calling this repeatedly is a no-op and
/// never leaks or stacks hooks.
pub fn ensure_panic_hook_installed() {
    install_panic_hook_once(&PANIC_HOOK_ONCE, || {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let mut ops = CrosstermTerminalOps;
            restore_active_terminal_with(&mut ops, || prev(info));
        }));
    });
}

/// RAII token tracking active [`TerminalGuard`] instances for the panic-restore hook.
#[derive(Debug)]
struct ActiveTerminalToken {
    mouse_capture: bool,
    active: bool,
}

impl ActiveTerminalToken {
    fn acquire(mouse_capture: bool) -> Self {
        if mouse_capture {
            ACTIVE_MOUSE_GUARDS.fetch_add(1, Ordering::AcqRel);
        }
        ACTIVE_TERMINAL_GUARDS.fetch_add(1, Ordering::AcqRel);
        Self {
            mouse_capture,
            active: true,
        }
    }

    fn release(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        ACTIVE_TERMINAL_GUARDS.fetch_sub(1, Ordering::AcqRel);
        if self.mouse_capture {
            ACTIVE_MOUSE_GUARDS.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

impl Drop for ActiveTerminalToken {
    fn drop(&mut self) {
        self.release();
    }
}

/// Low-level terminal mode operations abstracted for deterministic RAII testing without a TTY.
pub trait TerminalLifecycleOps {
    fn enter_raw_mode(&mut self) -> io::Result<()>;
    fn leave_raw_mode(&mut self) -> io::Result<()>;
    fn enter_alternate_screen(&mut self) -> io::Result<()>;
    fn leave_alternate_screen(&mut self) -> io::Result<()>;
    fn enable_mouse_capture(&mut self) -> io::Result<()>;
    fn disable_mouse_capture(&mut self) -> io::Result<()>;
    fn hide_cursor(&mut self) -> io::Result<()>;
    fn show_cursor(&mut self) -> io::Result<()>;
}

/// Real terminal operations backed by `crossterm` on stdout.
#[derive(Debug, Default)]
pub struct CrosstermTerminalOps;

impl TerminalLifecycleOps for CrosstermTerminalOps {
    fn enter_raw_mode(&mut self) -> io::Result<()> {
        enable_raw_mode()
    }

    fn leave_raw_mode(&mut self) -> io::Result<()> {
        disable_raw_mode()
    }

    fn enter_alternate_screen(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        execute!(out, EnterAlternateScreen)?;
        out.flush()
    }

    fn leave_alternate_screen(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        execute!(out, LeaveAlternateScreen)?;
        out.flush()
    }

    fn enable_mouse_capture(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        execute!(out, EnableMouseCapture)?;
        out.flush()
    }

    fn disable_mouse_capture(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        execute!(out, DisableMouseCapture)?;
        out.flush()
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        execute!(out, Hide)?;
        out.flush()
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        execute!(out, Show)?;
        out.flush()
    }
}

/// Generic RAII guard tracking entered terminal modes and rolling back cleanly on failure or `Drop`.
#[derive(Debug)]
pub struct RawModeGuard<O: TerminalLifecycleOps> {
    ops: O,
    raw_mode_entered: bool,
    alt_screen_entered: bool,
    mouse_capture_enabled: bool,
    cursor_hidden: bool,
    restored: bool,
}

impl<O: TerminalLifecycleOps> RawModeGuard<O> {
    /// Enters raw mode, alternate screen, hidden cursor, and optional mouse capture.
    /// Automatically rolls back any already-entered mode if a later step fails.
    pub fn enter(ops: O, mouse_capture: bool) -> Result<Self, TuiError> {
        let mut guard = Self {
            ops,
            raw_mode_entered: false,
            alt_screen_entered: false,
            mouse_capture_enabled: false,
            cursor_hidden: false,
            restored: false,
        };

        if let Err(err) = guard.ops.enter_raw_mode() {
            guard.restored = true;
            return Err(TuiError::Io(err));
        }
        guard.raw_mode_entered = true;

        if let Err(err) = guard.ops.enter_alternate_screen() {
            let _ = guard.restore();
            return Err(TuiError::Io(err));
        }
        guard.alt_screen_entered = true;

        if mouse_capture {
            if let Err(err) = guard.ops.enable_mouse_capture() {
                let _ = guard.restore();
                return Err(TuiError::Io(err));
            }
            guard.mouse_capture_enabled = true;
        }

        if let Err(err) = guard.ops.hide_cursor() {
            let _ = guard.restore();
            return Err(TuiError::Io(err));
        }
        guard.cursor_hidden = true;

        Ok(guard)
    }

    pub fn mouse_capture_enabled(&self) -> bool {
        self.mouse_capture_enabled
    }

    pub fn is_restored(&self) -> bool {
        self.restored
    }

    /// Explicitly restores all entered terminal modes in reverse order (idempotent).
    pub fn restore(&mut self) -> Result<(), TuiError> {
        if self.restored {
            return Ok(());
        }
        self.restored = true;

        let mut first_err: Option<io::Error> = None;
        let mut capture = |res: io::Result<()>| {
            if let Err(err) = res
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        };

        if self.cursor_hidden {
            capture(self.ops.show_cursor());
            self.cursor_hidden = false;
        }
        if self.mouse_capture_enabled {
            capture(self.ops.disable_mouse_capture());
            self.mouse_capture_enabled = false;
        }
        if self.alt_screen_entered {
            capture(self.ops.leave_alternate_screen());
            self.alt_screen_entered = false;
        }
        if self.raw_mode_entered {
            capture(self.ops.leave_raw_mode());
            self.raw_mode_entered = false;
        }

        match first_err {
            Some(err) => Err(TuiError::Io(err)),
            None => Ok(()),
        }
    }
}

impl<O: TerminalLifecycleOps> Drop for RawModeGuard<O> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

/// RAII terminal guard owning a `ratatui::Terminal<CrosstermBackend<Stdout>>`.
///
/// Enters raw mode, alternate screen, hidden cursor, and optional mouse capture on
/// construction, installs a one-time chained panic hook so panics restore the terminal
/// before printing diagnostics, and ALWAYS restores the host terminal cleanly on `Drop`.
pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    raw_guard: RawModeGuard<CrosstermTerminalOps>,
    active_token: ActiveTerminalToken,
}

impl TerminalGuard {
    /// Initializes raw mode, alternate screen, optional mouse capture, and constructs the Ratatui terminal.
    pub fn enter(mouse_capture: bool) -> Result<Self, TuiError> {
        ensure_panic_hook_installed();
        let raw_guard = RawModeGuard::enter(CrosstermTerminalOps, mouse_capture)?;
        let active_token = ActiveTerminalToken::acquire(mouse_capture);
        let backend = CrosstermBackend::new(io::stdout());
        let terminal = Terminal::new(backend).map_err(TuiError::Io)?;
        let mut guard = Self {
            terminal,
            raw_guard,
            active_token,
        };
        guard.terminal.clear().map_err(TuiError::Io)?;
        Ok(guard)
    }

    /// Mutable access to the underlying Ratatui terminal for drawing frames.
    pub fn terminal_mut(&mut self) -> &mut Terminal<CrosstermBackend<Stdout>> {
        &mut self.terminal
    }

    pub fn mouse_capture_enabled(&self) -> bool {
        self.raw_guard.mouse_capture_enabled()
    }

    /// Explicitly restores the terminal before dropping (idempotent).
    pub fn restore(&mut self) -> Result<(), TuiError> {
        let res = if self.raw_guard.is_restored() {
            Ok(())
        } else {
            self.raw_guard.restore()
        };
        self.active_token.release();
        res
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Arc, Mutex};

    static GLOBAL_COUNTER_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[derive(Debug, Default)]
    struct RecordingOps {
        log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl TerminalLifecycleOps for RecordingOps {
        fn enter_raw_mode(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("enter_raw");
            Ok(())
        }
        fn leave_raw_mode(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("leave_raw");
            Ok(())
        }
        fn enter_alternate_screen(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("enter_alt");
            Ok(())
        }
        fn leave_alternate_screen(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("leave_alt");
            Ok(())
        }
        fn enable_mouse_capture(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("enable_mouse");
            Ok(())
        }
        fn disable_mouse_capture(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("disable_mouse");
            Ok(())
        }
        fn hide_cursor(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("hide_cursor");
            Ok(())
        }
        fn show_cursor(&mut self) -> io::Result<()> {
            self.log.lock().unwrap().push("show_cursor");
            Ok(())
        }
    }

    #[test]
    fn restore_active_terminal_with_respects_active_and_mouse_flags_and_orders_before_prev_hook() {
        let _lock = GLOBAL_COUNTER_TEST_LOCK.lock().unwrap();
        assert_eq!(ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire), 0);
        assert_eq!(ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire), 0);

        // 1. Inactive -> skips terminal restore, calls prev_hook only.
        let inactive_log = Arc::new(Mutex::new(Vec::new()));
        let mut inactive_ops = RecordingOps {
            log: Arc::clone(&inactive_log),
        };
        let p_log = Arc::clone(&inactive_log);
        restore_active_terminal_with(&mut inactive_ops, move || {
            p_log.lock().unwrap().push("prev_hook");
        });
        assert_eq!(*inactive_log.lock().unwrap(), vec!["prev_hook"]);

        // 2. Active with mouse capture -> restores all 4 steps before prev_hook.
        {
            let _token = ActiveTerminalToken::acquire(true);
            let mouse_log = Arc::new(Mutex::new(Vec::new()));
            let mut mouse_ops = RecordingOps {
                log: Arc::clone(&mouse_log),
            };
            let p_log = Arc::clone(&mouse_log);
            restore_active_terminal_with(&mut mouse_ops, move || {
                p_log.lock().unwrap().push("prev_hook");
            });
            assert_eq!(
                *mouse_log.lock().unwrap(),
                vec![
                    "show_cursor",
                    "disable_mouse",
                    "leave_alt",
                    "leave_raw",
                    "prev_hook",
                ]
            );
        }

        // 3. Active without mouse capture -> omits disable_mouse and restores before prev_hook.
        {
            let _token = ActiveTerminalToken::acquire(false);
            let no_mouse_log = Arc::new(Mutex::new(Vec::new()));
            let mut no_mouse_ops = RecordingOps {
                log: Arc::clone(&no_mouse_log),
            };
            let p_log = Arc::clone(&no_mouse_log);
            restore_active_terminal_with(&mut no_mouse_ops, move || {
                p_log.lock().unwrap().push("prev_hook");
            });
            assert_eq!(
                *no_mouse_log.lock().unwrap(),
                vec!["show_cursor", "leave_alt", "leave_raw", "prev_hook"]
            );
        }

        assert_eq!(ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire), 0);
        assert_eq!(ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire), 0);
    }

    #[test]
    fn restore_active_terminal_with_guards_reentrancy_and_resets_flag_on_op_panic() {
        let _lock = GLOBAL_COUNTER_TEST_LOCK.lock().unwrap();
        let _token = ActiveTerminalToken::acquire(false);

        // 1. Re-entrant invocation inside show_cursor skips duplicate restore ops, still runs nested_prev,
        //    and resets PANIC_RESTORE_IN_PROGRESS when outer completes.
        struct ReentrantOps {
            log: Arc<Mutex<Vec<&'static str>>>,
        }
        impl TerminalLifecycleOps for ReentrantOps {
            fn enter_raw_mode(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn leave_raw_mode(&mut self) -> io::Result<()> {
                self.log.lock().unwrap().push("leave_raw");
                Ok(())
            }
            fn enter_alternate_screen(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn leave_alternate_screen(&mut self) -> io::Result<()> {
                self.log.lock().unwrap().push("leave_alt");
                Ok(())
            }
            fn enable_mouse_capture(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn disable_mouse_capture(&mut self) -> io::Result<()> {
                self.log.lock().unwrap().push("disable_mouse");
                Ok(())
            }
            fn hide_cursor(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn show_cursor(&mut self) -> io::Result<()> {
                self.log.lock().unwrap().push("show_cursor");
                let mut nested = RecordingOps {
                    log: Arc::clone(&self.log),
                };
                let nested_log = Arc::clone(&self.log);
                restore_active_terminal_with(&mut nested, move || {
                    nested_log.lock().unwrap().push("nested_prev");
                });
                Ok(())
            }
        }

        let reentrant_log = Arc::new(Mutex::new(Vec::new()));
        let mut reentrant_ops = ReentrantOps {
            log: Arc::clone(&reentrant_log),
        };
        let outer_log = Arc::clone(&reentrant_log);
        restore_active_terminal_with(&mut reentrant_ops, move || {
            outer_log.lock().unwrap().push("outer_prev");
        });
        assert_eq!(
            *reentrant_log.lock().unwrap(),
            vec![
                "show_cursor",
                "nested_prev",
                "leave_alt",
                "leave_raw",
                "outer_prev",
            ]
        );
        assert!(!PANIC_RESTORE_IN_PROGRESS.load(Ordering::Acquire));

        // 2. Panic inside an op resets PANIC_RESTORE_IN_PROGRESS via scopeguard so subsequent restores still run.
        struct PanickingOps;
        impl TerminalLifecycleOps for PanickingOps {
            fn enter_raw_mode(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn leave_raw_mode(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn enter_alternate_screen(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn leave_alternate_screen(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn enable_mouse_capture(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn disable_mouse_capture(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn hide_cursor(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn show_cursor(&mut self) -> io::Result<()> {
                panic!("show_cursor op panicked");
            }
        }

        let panic_res = catch_unwind(AssertUnwindSafe(|| {
            let mut ops = PanickingOps;
            restore_active_terminal_with(&mut ops, || {});
        }));
        assert!(panic_res.is_err());
        assert!(!PANIC_RESTORE_IN_PROGRESS.load(Ordering::Acquire));

        let recovery_log = Arc::new(Mutex::new(Vec::new()));
        let mut recovery_ops = RecordingOps {
            log: Arc::clone(&recovery_log),
        };
        restore_active_terminal_with(&mut recovery_ops, || {});
        assert_eq!(
            *recovery_log.lock().unwrap(),
            vec!["show_cursor", "leave_alt", "leave_raw"]
        );
    }

    #[test]
    fn active_terminal_token_counters_and_panic_hook_install_idempotency() {
        let _lock = GLOBAL_COUNTER_TEST_LOCK.lock().unwrap();
        let before_guards = ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire);
        let before_mouse = ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire);

        // With mouse capture: exact increment, explicit release, and idempotent second release.
        {
            let mut token = ActiveTerminalToken::acquire(true);
            assert_eq!(
                ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire),
                before_guards + 1
            );
            assert_eq!(
                ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire),
                before_mouse + 1
            );
            token.release();
            assert_eq!(
                ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire),
                before_guards
            );
            assert_eq!(ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire), before_mouse);
            token.release();
            assert_eq!(
                ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire),
                before_guards
            );
            assert_eq!(ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire), before_mouse);
        }

        // Without mouse capture: mouse counter remains unchanged and never underflows on drop.
        {
            let _token = ActiveTerminalToken::acquire(false);
            assert_eq!(
                ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire),
                before_guards + 1
            );
            assert_eq!(ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire), before_mouse);
        }
        assert_eq!(
            ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire),
            before_guards
        );
        assert_eq!(ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire), before_mouse);

        // Panic unwind drops token cleanly and restores counters.
        let unwind_res = catch_unwind(AssertUnwindSafe(|| {
            let _token = ActiveTerminalToken::acquire(true);
            panic!("simulated panic while terminal active");
        }));
        assert!(unwind_res.is_err());
        assert_eq!(
            ACTIVE_TERMINAL_GUARDS.load(Ordering::Acquire),
            before_guards
        );
        assert_eq!(ACTIVE_MOUSE_GUARDS.load(Ordering::Acquire), before_mouse);

        // One-time panic hook installation helper runs its installer strictly once.
        let local_once = Once::new();
        let install_count = AtomicUsize::new(0);
        install_panic_hook_once(&local_once, || {
            install_count.fetch_add(1, Ordering::AcqRel);
        });
        install_panic_hook_once(&local_once, || {
            install_count.fetch_add(1, Ordering::AcqRel);
        });
        assert_eq!(install_count.load(Ordering::Acquire), 1);
    }
}
