use draki_runtime::{AppHandle, WindowCommand};

use crate::WindowError;

/// Ergonomic wrapper over [`AppHandle`] for dispatching validated window commands.
#[derive(Debug, Clone)]
pub struct WindowController {
    handle: AppHandle,
}

impl WindowController {
    pub fn new(handle: AppHandle) -> Self {
        Self { handle }
    }

    pub fn handle(&self) -> &AppHandle {
        &self.handle
    }

    pub fn set_title(&self, title: impl Into<String>) -> Result<(), WindowError> {
        let raw = title.into();
        let sanitized = crate::state::sanitize_window_title(&raw);
        self.handle.window(WindowCommand::SetTitle(sanitized))?;
        Ok(())
    }

    pub fn set_size(&self, width: f32, height: f32) -> Result<(), WindowError> {
        let (width, height) = crate::state::clamp_dimensions(width, height)?;
        self.handle
            .window(WindowCommand::SetSize { width, height })?;
        Ok(())
    }

    pub fn set_position(&self, x: f32, y: f32) -> Result<(), WindowError> {
        let (x, y) = crate::state::clamp_position(x, y)?;
        self.handle.window(WindowCommand::SetPosition { x, y })?;
        Ok(())
    }

    pub fn minimize(&self) -> Result<(), WindowError> {
        self.handle.window(WindowCommand::SetMinimized(true))?;
        Ok(())
    }

    pub fn unminimize(&self) -> Result<(), WindowError> {
        self.handle.window(WindowCommand::SetMinimized(false))?;
        Ok(())
    }

    pub fn maximize(&self) -> Result<(), WindowError> {
        self.handle.window(WindowCommand::SetMaximized(true))?;
        Ok(())
    }

    pub fn unmaximize(&self) -> Result<(), WindowError> {
        self.handle.window(WindowCommand::SetMaximized(false))?;
        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), WindowError> {
        self.handle.window(WindowCommand::SetVisible(visible))?;
        Ok(())
    }

    pub fn set_always_on_top(&self, always_on_top: bool) -> Result<(), WindowError> {
        self.handle
            .window(WindowCommand::SetAlwaysOnTop(always_on_top))?;
        Ok(())
    }

    pub fn set_decorations(&self, decorations: bool) -> Result<(), WindowError> {
        self.handle
            .window(WindowCommand::SetDecorations(decorations))?;
        Ok(())
    }

    pub fn focus(&self) -> Result<(), WindowError> {
        self.handle.window(WindowCommand::Focus)?;
        Ok(())
    }

    pub fn close(&self) -> Result<(), WindowError> {
        self.handle.window(WindowCommand::Close)?;
        Ok(())
    }

    pub fn hide_to_tray(&self) -> Result<(), WindowError> {
        self.set_visible(false)
    }

    pub fn restore_from_tray(&self) -> Result<(), WindowError> {
        self.set_visible(true)?;
        self.unminimize()?;
        self.focus()
    }
}
