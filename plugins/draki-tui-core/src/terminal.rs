//! RAII terminal lifecycle guard entering raw mode, alternate screen, and optional mouse capture.

use std::io::{self, Stdout, Write};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::error::TuiError;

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
/// construction, and ALWAYS restores the host terminal cleanly on `Drop` (even during panics).
pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    raw_guard: RawModeGuard<CrosstermTerminalOps>,
}

impl TerminalGuard {
    /// Initializes raw mode, alternate screen, optional mouse capture, and constructs the Ratatui terminal.
    pub fn enter(mouse_capture: bool) -> Result<Self, TuiError> {
        let mut raw_guard = RawModeGuard::enter(CrosstermTerminalOps, mouse_capture)?;
        let backend = CrosstermBackend::new(io::stdout());
        let mut terminal = match Terminal::new(backend) {
            Ok(term) => term,
            Err(err) => {
                let _ = raw_guard.restore();
                return Err(TuiError::Io(err));
            }
        };
        if let Err(err) = terminal.clear() {
            let _ = raw_guard.restore();
            return Err(TuiError::Io(err));
        }
        Ok(Self {
            terminal,
            raw_guard,
        })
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
        if self.raw_guard.is_restored() {
            return Ok(());
        }
        self.raw_guard.restore()
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}
