//! Launch-at-login / autostart management plugin for Draki desktop applications.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::MockIoHub;
use draki_runtime::{
    ALL_TARGETS, AppHandle, BootContext, DESKTOP_ENGINES, DESKTOP_TARGETS, DrakiPlugin, EngineKind,
    PluginError, SystemEvent, TargetPlatform, validate_app_id,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Canonical plugin name registered in [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "autostart";

/// Incoming [`draki_runtime::PluginEvent::kind`] values handled by [`AutostartPlugin`].
pub const CMD_ENABLE: &str = "enable";
pub const CMD_DISABLE: &str = "disable";
pub const CMD_TOGGLE: &str = "toggle";
pub const CMD_QUERY: &str = "query";

/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after status changes or queries.
pub const EVENT_STATUS: &str = "status";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_ENABLE`] succeeds.
pub const EVENT_ENABLE_RESULT: &str = "enable_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_DISABLE`] succeeds.
pub const EVENT_DISABLE_RESULT: &str = "disable_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_TOGGLE`] succeeds.
pub const EVENT_TOGGLE_RESULT: &str = "toggle_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted after [`CMD_QUERY`] succeeds.
pub const EVENT_QUERY_RESULT: &str = "query_result";
/// Outgoing [`draki_runtime::PluginEvent::kind`] emitted when an event-driven backend call fails.
pub const EVENT_ERROR: &str = "error";

/// Maximum UTF-8 byte length permitted for an autostart application identifier.
pub const MAX_APP_NAME_BYTES: usize = 128;
/// Maximum UTF-8 byte length permitted for an autostart executable path.
pub const MAX_EXECUTABLE_PATH_BYTES: usize = 4096;
/// Maximum number of startup arguments permitted in [`AutostartConfig`].
pub const MAX_ARGS_COUNT: usize = 128;
/// Maximum UTF-8 byte length permitted for a single startup argument.
pub const MAX_ARG_BYTES: usize = 4096;

/// Errors produced when validating autostart configuration or invoking an OS backend.
#[derive(Debug, Error)]
pub enum AutostartError {
    #[error("invalid application name: {reason}")]
    InvalidAppName { reason: String },

    #[error("invalid executable path `{path}`: {reason}")]
    InvalidExecutablePath { path: PathBuf, reason: String },

    #[error("invalid launch argument: {reason}")]
    InvalidArg { reason: String },

    #[error("autostart backend failed during `{operation}`: {message}")]
    BackendFailed {
        operation: &'static str,
        message: String,
    },
}

/// Validated configuration describing an autostart registration entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartConfig {
    app_name: String,
    app_path: PathBuf,
    args: Vec<String>,
    hidden: bool,
}

impl AutostartConfig {
    /// Creates and validates an autostart configuration.
    pub fn new(
        app_name: impl Into<String>,
        app_path: impl Into<PathBuf>,
    ) -> Result<Self, AutostartError> {
        let app_name = app_name.into();
        let app_path = app_path.into();
        validate_app_name(&app_name)?;
        validate_executable_path(&app_path)?;
        Ok(Self {
            app_name,
            app_path,
            args: Vec::new(),
            hidden: false,
        })
    }

    pub fn with_arg(mut self, arg: impl Into<String>) -> Result<Self, AutostartError> {
        if self.args.len() >= MAX_ARGS_COUNT {
            return Err(AutostartError::InvalidArg {
                reason: format!("launch arguments exceed maximum count of {MAX_ARGS_COUNT}"),
            });
        }
        let arg = arg.into();
        validate_arg(&arg)?;
        self.args.push(arg);
        Ok(self)
    }

    pub fn with_args<I, S>(mut self, args: I) -> Result<Self, AutostartError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut validated = Vec::new();
        for arg in args {
            if validated.len() >= MAX_ARGS_COUNT {
                return Err(AutostartError::InvalidArg {
                    reason: format!("launch arguments exceed maximum count of {MAX_ARGS_COUNT}"),
                });
            }
            let arg = arg.into();
            validate_arg(&arg)?;
            validated.push(arg);
        }
        self.args = validated;
        Ok(self)
    }

    /// Validates all invariants on `app_name`, `app_path`, and `args`.
    pub fn validate(&self) -> Result<(), AutostartError> {
        validate_app_name(&self.app_name)?;
        validate_executable_path(&self.app_path)?;
        if self.args.len() > MAX_ARGS_COUNT {
            return Err(AutostartError::InvalidArg {
                reason: format!("launch arguments exceed maximum count of {MAX_ARGS_COUNT}"),
            });
        }
        for arg in &self.args {
            validate_arg(arg)?;
        }
        Ok(())
    }

    pub fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    pub fn app_name(&self) -> &str {
        &self.app_name
    }

    pub fn app_path(&self) -> &Path {
        &self.app_path
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Returns launch arguments including `--hidden` when `hidden` is enabled.
    pub fn effective_args(&self) -> Vec<String> {
        let mut combined = self.args.clone();
        if self.hidden && !combined.iter().any(|arg| arg == "--hidden") {
            combined.push("--hidden".to_string());
        }
        combined
    }

    /// Optionally verifies that the configured executable exists on disk.
    pub fn verify_executable_exists(&self) -> Result<(), AutostartError> {
        if !self.app_path.exists() {
            return Err(AutostartError::InvalidExecutablePath {
                path: self.app_path.clone(),
                reason: "executable path does not exist".to_string(),
            });
        }
        Ok(())
    }
}

fn validate_app_name(app_name: &str) -> Result<(), AutostartError> {
    validate_app_id(app_name).map_err(|reason| AutostartError::InvalidAppName { reason })?;
    if app_name.len() > MAX_APP_NAME_BYTES {
        return Err(AutostartError::InvalidAppName {
            reason: format!("identifier exceeds maximum length of {MAX_APP_NAME_BYTES} bytes"),
        });
    }
    Ok(())
}

fn validate_arg(arg: &str) -> Result<(), AutostartError> {
    if arg.len() > MAX_ARG_BYTES {
        return Err(AutostartError::InvalidArg {
            reason: format!("launch argument exceeds maximum length of {MAX_ARG_BYTES} bytes"),
        });
    }
    if arg.chars().any(char::is_control) {
        return Err(AutostartError::InvalidArg {
            reason: "launch argument must not contain NUL, CR, or LF or other control characters"
                .to_string(),
        });
    }
    Ok(())
}

fn validate_executable_path(app_path: &Path) -> Result<(), AutostartError> {
    if app_path.as_os_str().is_empty() {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must not be empty".to_string(),
        });
    }
    if !app_path.is_absolute() {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must be absolute".to_string(),
        });
    }
    let Some(path_str) = app_path.to_str() else {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must be valid UTF-8".to_string(),
        });
    };
    if path_str.len() > MAX_EXECUTABLE_PATH_BYTES {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: format!(
                "executable path exceeds maximum length of {MAX_EXECUTABLE_PATH_BYTES} bytes"
            ),
        });
    }
    if path_str.contains('\0') {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must not contain NUL bytes".to_string(),
        });
    }
    if path_str.chars().any(char::is_control) {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must not contain control characters".to_string(),
        });
    }
    if path_str.contains('"') {
        return Err(AutostartError::InvalidExecutablePath {
            path: app_path.to_path_buf(),
            reason: "executable path must not contain double quotes".to_string(),
        });
    }
    Ok(())
}

/// Escapes `raw` for safe inclusion inside an XML 1.0 `<string>` element in a macOS LaunchAgent
/// `.plist`, rejecting illegal XML 1.0 control characters (`0x00..0x1F` except `\t`/`\n`/`\r`,
/// `0x7F..0x9F`, `U+FFFE`, `U+FFFF`).
pub fn escape_plist_xml_text(raw: &str) -> Result<String, AutostartError> {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let code = ch as u32;
        let xml_illegal = ch.is_control() || matches!(code, 0xFFFE | 0xFFFF);
        if xml_illegal {
            return Err(AutostartError::InvalidArg {
                reason:
                    "plist string must not contain NUL, CR, or LF or illegal XML control characters"
                        .to_string(),
            });
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    Ok(out)
}

/// Renders a hardened macOS LaunchAgent `.plist` XML document for `config`.
pub fn render_macos_launch_agent_plist(config: &AutostartConfig) -> Result<String, AutostartError> {
    config.validate()?;
    let app_path_str =
        config
            .app_path()
            .to_str()
            .ok_or_else(|| AutostartError::InvalidExecutablePath {
                path: config.app_path().to_path_buf(),
                reason: "executable path must be valid UTF-8".to_string(),
            })?;
    let label = escape_plist_xml_text(config.app_name())?;
    let escaped_exe = escape_plist_xml_text(app_path_str)?;

    let mut program_args_xml = format!("      <string>{escaped_exe}</string>\n");
    for arg in config.effective_args() {
        let escaped_arg = escape_plist_xml_text(&arg)?;
        program_args_xml.push_str("      <string>");
        program_args_xml.push_str(&escaped_arg);
        program_args_xml.push_str("</string>\n");
    }

    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
           <key>Label</key>\n\
           <string>{label}</string>\n\
           <key>ProgramArguments</key>\n\
           <array>\n\
         {program_args_xml}  </array>\n\
           <key>RunAtLoad</key>\n\
           <true/>\n\
         </dict>\n\
         </plist>\n"
    ))
}

/// Escapes a Freedesktop `.desktop` `string` value (such as `Name=` or `Comment=`), rejecting
/// control characters / newlines so values can never inject extra keys or sections.
pub fn escape_desktop_entry_string(raw: &str) -> Result<String, AutostartError> {
    if raw.chars().any(char::is_control) {
        return Err(AutostartError::InvalidAppName {
            reason: "desktop entry string must not contain control characters".to_string(),
        });
    }
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        let is_edge_space = ch == ' ' && (idx == 0 || idx + 1 == chars.len());
        if is_edge_space {
            out.push_str("\\s");
        } else if ch == '\\' {
            out.push_str("\\\\");
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

/// Quotes and double-escapes one argument for a Freedesktop `.desktop` `Exec=` line
/// (Desktop Entry Specification v1.5), doubling `%` field codes (`%%`) and escaping
/// `\`, `"`, `` ` ``, and `$` across both the `string` value parser and the `Exec` tokenizer.
pub fn quote_freedesktop_exec_arg(arg: &str) -> Result<String, AutostartError> {
    if arg.chars().any(char::is_control) {
        return Err(AutostartError::InvalidArg {
            reason: "Exec= argument must not contain NUL, CR, or LF or control characters"
                .to_string(),
        });
    }
    const EXEC_RESERVED: &str = " \t\"'\\><~|&;$*?#()`=";
    let needs_quotes = arg.is_empty() || arg.chars().any(|ch| EXEC_RESERVED.contains(ch));
    if !needs_quotes {
        return Ok(arg.replace('%', "%%"));
    }

    let mut out = String::with_capacity(arg.len() + 8);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '\\' => out.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    out.push('"');
    Ok(out)
}

/// Renders a hardened Freedesktop XDG autostart `.desktop` file for `config`.
pub fn render_linux_desktop_entry(config: &AutostartConfig) -> Result<String, AutostartError> {
    config.validate()?;
    let app_path_str =
        config
            .app_path()
            .to_str()
            .ok_or_else(|| AutostartError::InvalidExecutablePath {
                path: config.app_path().to_path_buf(),
                reason: "executable path must be valid UTF-8".to_string(),
            })?;

    let escaped_name = escape_desktop_entry_string(config.app_name())?;
    let escaped_comment =
        escape_desktop_entry_string(&format!("{} startup entry", config.app_name()))?;
    let mut exec_tokens = Vec::new();
    exec_tokens.push(quote_freedesktop_exec_arg(app_path_str)?);
    for arg in config.effective_args() {
        exec_tokens.push(quote_freedesktop_exec_arg(&arg)?);
    }
    let exec_line = exec_tokens.join(" ");

    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={escaped_name}\n\
         Comment={escaped_comment}\n\
         Exec={exec_line}\n\
         StartupNotify=false\n\
         Terminal=false\n"
    ))
}

/// Resolves the Linux XDG autostart directory per the XDG Base Directory Specification:
/// uses `$XDG_CONFIG_HOME/autostart` when `$XDG_CONFIG_HOME` is set, non-empty, free of control
/// characters, and absolute; otherwise falls back to `$HOME/.config/autostart`.
pub fn resolve_linux_xdg_autostart_dir(
    xdg_config_home: Option<&std::ffi::OsStr>,
    home_dir: Option<&Path>,
) -> Result<PathBuf, AutostartError> {
    if let Some(raw_xdg) = xdg_config_home
        && !raw_xdg.is_empty()
    {
        let xdg_path = Path::new(raw_xdg);
        let lossy = xdg_path.to_string_lossy();
        if !lossy.chars().any(char::is_control) && xdg_path.is_absolute() {
            return Ok(xdg_path.join("autostart"));
        }
    }

    let Some(home) = home_dir.filter(|p| !p.as_os_str().is_empty() && p.is_absolute()) else {
        return Err(AutostartError::BackendFailed {
            operation: "resolve_xdg_autostart_dir",
            message: "failed to resolve an absolute XDG_CONFIG_HOME or HOME directory".to_string(),
        });
    };
    if home.to_string_lossy().chars().any(char::is_control) {
        return Err(AutostartError::BackendFailed {
            operation: "resolve_xdg_autostart_dir",
            message: "HOME directory contains invalid control characters".to_string(),
        });
    }
    Ok(home.join(".config").join("autostart"))
}

/// Quotes one Windows command-line argument according to Win32 `CommandLineToArgvW` / MSVCRT
/// rules (`2n` backslashes before closing quote, `2n + 1` backslashes before literal `"`),
/// also quoting `cmd.exe` metacharacters (`&`, `|`, `<`, `>`, `^`, `(`, `)`, `%`, `!`) so
/// Registry `Run` values remain immune to argument/shell injection.
pub fn quote_windows_argv_arg(arg: &str) -> Result<String, AutostartError> {
    if arg.chars().any(char::is_control) {
        return Err(AutostartError::InvalidArg {
            reason: "Windows Run argument must not contain NUL, CR, or LF or control characters"
                .to_string(),
        });
    }
    let needs_quotes = arg.is_empty()
        || arg
            .chars()
            .any(|ch| ch.is_whitespace() || "\"'&|<>^()%!".contains(ch));
    if !needs_quotes {
        return Ok(arg.to_string());
    }

    let mut out = String::with_capacity(arg.len() + 4);
    out.push('"');
    let mut pending_backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => pending_backslashes += 1,
            '"' => {
                for _ in 0..(pending_backslashes * 2 + 1) {
                    out.push('\\');
                }
                pending_backslashes = 0;
                out.push('"');
            }
            other => {
                for _ in 0..pending_backslashes {
                    out.push('\\');
                }
                pending_backslashes = 0;
                out.push(other);
            }
        }
    }
    for _ in 0..(pending_backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    Ok(out)
}

/// Formats a hardened Windows Registry `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
/// command line (`"<exe_path>" [quoted_args...]`).
pub fn format_windows_run_command(config: &AutostartConfig) -> Result<String, AutostartError> {
    config.validate()?;
    let exe_str =
        config
            .app_path()
            .to_str()
            .ok_or_else(|| AutostartError::InvalidExecutablePath {
                path: config.app_path().to_path_buf(),
                reason: "executable path must be valid UTF-8".to_string(),
            })?;
    if exe_str.contains('"') || exe_str.chars().any(char::is_control) {
        return Err(AutostartError::InvalidExecutablePath {
            path: config.app_path().to_path_buf(),
            reason: "Windows executable path must not contain double quotes or control characters"
                .to_string(),
        });
    }

    let mut command = format!("\"{exe_str}\"");
    for arg in config.effective_args() {
        let quoted = quote_windows_argv_arg(&arg)?;
        command.push(' ');
        command.push_str(&quoted);
    }
    Ok(command)
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn verify_non_symlink_ancestors(dir: &Path, operation: &'static str) -> Result<(), AutostartError> {
    let mut accum = PathBuf::new();
    for comp in dir.components() {
        accum.push(comp);
        if let Ok(meta) = std::fs::symlink_metadata(&accum)
            && meta.file_type().is_symlink()
        {
            // Allow standard OS root symlinks such as macOS `/var -> private/var` or `/tmp -> private/tmp`
            // only at depth 1 (`/tmp`, `/var`, `/etc`), while rejecting any symlink deeper in user space.
            let is_system_root_alias = accum.parent() == Some(Path::new("/"))
                && matches!(
                    accum.file_name().and_then(|n| n.to_str()),
                    Some("var" | "tmp" | "etc")
                );
            if !is_system_root_alias {
                return Err(AutostartError::BackendFailed {
                    operation,
                    message: format!("refusing to traverse symbolic link `{}`", accum.display()),
                });
            }
        }
    }
    Ok(())
}

#[cfg(all(unix, any(target_os = "macos", target_os = "linux", test)))]
fn ensure_autostart_dir_unix(dir: &Path, operation: &'static str) -> Result<(), AutostartError> {
    verify_non_symlink_ancestors(dir, operation)?;
    draki_runtime::ensure_secure_unix_dir(dir).map_err(|err| AutostartError::BackendFailed {
        operation,
        message: format!(
            "failed to prepare secure autostart directory `{}`: {err}",
            dir.display()
        ),
    })
}

#[cfg(all(unix, any(target_os = "macos", target_os = "linux", test)))]
fn write_autostart_entry_atomic_unix(
    dir: &Path,
    filename: &str,
    contents: &str,
    operation: &'static str,
) -> Result<PathBuf, AutostartError> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;

    ensure_autostart_dir_unix(dir, operation)?;
    let target = dir.join(filename);
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(AutostartError::BackendFailed {
                operation,
                message: format!(
                    "refusing to overwrite symbolic link at autostart entry `{}`",
                    target.display()
                ),
            });
        }
        if !meta.file_type().is_file() {
            return Err(AutostartError::BackendFailed {
                operation,
                message: format!(
                    "autostart entry path `{}` is not a regular file",
                    target.display()
                ),
            });
        }
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging = dir.join(format!(".{filename}.tmp-{}-{nonce}", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&staging)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&staging);
        return Err(AutostartError::BackendFailed {
            operation,
            message: format!(
                "failed to stage autostart entry `{}`: {err}",
                target.display()
            ),
        });
    }

    if std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
        let _ = std::fs::remove_file(&staging);
        return Err(AutostartError::BackendFailed {
            operation,
            message: format!(
                "refusing to replace symbolic link at autostart entry `{}`",
                target.display()
            ),
        });
    }

    if let Err(err) = std::fs::rename(&staging, &target) {
        let _ = std::fs::remove_file(&staging);
        return Err(AutostartError::BackendFailed {
            operation,
            message: format!(
                "failed to commit autostart entry `{}`: {err}",
                target.display()
            ),
        });
    }

    Ok(target)
}

#[cfg(all(unix, any(target_os = "macos", target_os = "linux", test)))]
fn remove_autostart_entry_no_symlink_unix(
    target: &Path,
    operation: &'static str,
) -> Result<(), AutostartError> {
    if let Some(parent) = target.parent() {
        verify_non_symlink_ancestors(parent, operation)?;
    }
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(AutostartError::BackendFailed {
                    operation,
                    message: format!(
                        "refusing to unlink symbolic link at autostart entry `{}`",
                        target.display()
                    ),
                });
            }
            if !meta.file_type().is_file() {
                return Err(AutostartError::BackendFailed {
                    operation,
                    message: format!(
                        "refusing to remove non-regular file at autostart entry `{}`",
                        target.display()
                    ),
                });
            }
            std::fs::remove_file(target).map_err(|err| AutostartError::BackendFailed {
                operation,
                message: err.to_string(),
            })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(AutostartError::BackendFailed {
            operation,
            message: err.to_string(),
        }),
    }
}

#[cfg(all(unix, any(target_os = "macos", target_os = "linux", test)))]
fn is_autostart_entry_enabled_no_symlink_unix(
    target: &Path,
    operation: &'static str,
) -> Result<bool, AutostartError> {
    if let Some(parent) = target.parent() {
        verify_non_symlink_ancestors(parent, operation)?;
    }
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(AutostartError::BackendFailed {
                    operation,
                    message: format!("autostart entry `{}` is a symbolic link", target.display()),
                });
            }
            Ok(meta.file_type().is_file())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(AutostartError::BackendFailed {
            operation,
            message: err.to_string(),
        }),
    }
}

#[cfg(target_os = "macos")]
fn resolve_macos_launch_agents_dir(operation: &'static str) -> Result<PathBuf, AutostartError> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && !p.to_string_lossy().chars().any(char::is_control))
        .ok_or_else(|| AutostartError::BackendFailed {
            operation,
            message: "failed to resolve an absolute HOME directory for LaunchAgents".to_string(),
        })?;
    Ok(home.join("Library").join("LaunchAgents"))
}

#[cfg(target_os = "linux")]
fn resolve_host_linux_xdg_autostart_dir() -> Result<PathBuf, AutostartError> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_linux_xdg_autostart_dir(xdg.as_deref(), home.as_deref())
}

/// Platform backend interface for enabling, disabling, and querying autostart entries.
pub trait AutostartBackend: Send + Sync {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError>;
    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError>;
    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError>;

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }
}

impl<B: AutostartBackend + ?Sized> AutostartBackend for Arc<B> {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        (**self).enable(config)
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        (**self).disable(config)
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        (**self).is_enabled(config)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }
}

/// Native OS autostart backend (macOS LaunchAgents `.plist`, Linux XDG `.desktop`, Windows Registry `Run` key).
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemAutostartBackend;

#[cfg(not(target_arch = "wasm32"))]
impl SystemAutostartBackend {
    fn build_launcher(
        config: &AutostartConfig,
        operation: &'static str,
    ) -> Result<auto_launch::AutoLaunch, AutostartError> {
        config.validate()?;
        let _ = format_windows_run_command(config)?;
        let _ = render_macos_launch_agent_plist(config)?;
        let _ = render_linux_desktop_entry(config)?;

        let app_path =
            config
                .app_path()
                .to_str()
                .ok_or_else(|| AutostartError::InvalidExecutablePath {
                    path: config.app_path().to_path_buf(),
                    reason: "executable path must be valid UTF-8".to_string(),
                })?;
        let effective_args = config.effective_args();

        let mut builder = auto_launch::AutoLaunchBuilder::new();
        builder
            .set_app_name(config.app_name())
            .set_app_path(app_path)
            .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
            .set_args(&effective_args);
        #[cfg(target_os = "macos")]
        builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
        builder
            .build()
            .map_err(|err| AutostartError::BackendFailed {
                operation,
                message: err.to_string(),
            })
    }
}

impl AutostartBackend for SystemAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        #[cfg(target_os = "macos")]
        {
            let _launcher = Self::build_launcher(config, "enable")?;
            config.verify_executable_exists()?;
            let plist = render_macos_launch_agent_plist(config)?;
            let dir = resolve_macos_launch_agents_dir("enable")?;
            let filename = format!("{}.plist", config.app_name());
            write_autostart_entry_atomic_unix(&dir, &filename, &plist, "enable")?;
            Ok(())
        }
        #[cfg(target_os = "linux")]
        {
            let _launcher = Self::build_launcher(config, "enable")?;
            let desktop = render_linux_desktop_entry(config)?;
            let dir = resolve_host_linux_xdg_autostart_dir()?;
            let filename = format!("{}.desktop", config.app_name());
            write_autostart_entry_atomic_unix(&dir, &filename, &desktop, "enable")?;
            Ok(())
        }
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(any(target_os = "macos", target_os = "linux"))
        ))]
        {
            let launcher = Self::build_launcher(config, "enable")?;
            launcher
                .enable()
                .map_err(|err| AutostartError::BackendFailed {
                    operation: "enable",
                    message: err.to_string(),
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = config;
            Err(AutostartError::BackendFailed {
                operation: "enable",
                message: "autostart is unsupported on wasm32".to_string(),
            })
        }
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        #[cfg(target_os = "macos")]
        {
            let _launcher = Self::build_launcher(config, "disable")?;
            let dir = resolve_macos_launch_agents_dir("disable")?;
            let target = dir.join(format!("{}.plist", config.app_name()));
            remove_autostart_entry_no_symlink_unix(&target, "disable")
        }
        #[cfg(target_os = "linux")]
        {
            let _launcher = Self::build_launcher(config, "disable")?;
            let dir = resolve_host_linux_xdg_autostart_dir()?;
            let target = dir.join(format!("{}.desktop", config.app_name()));
            remove_autostart_entry_no_symlink_unix(&target, "disable")
        }
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(any(target_os = "macos", target_os = "linux"))
        ))]
        {
            let launcher = Self::build_launcher(config, "disable")?;
            launcher
                .disable()
                .map_err(|err| AutostartError::BackendFailed {
                    operation: "disable",
                    message: err.to_string(),
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = config;
            Err(AutostartError::BackendFailed {
                operation: "disable",
                message: "autostart is unsupported on wasm32".to_string(),
            })
        }
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        #[cfg(target_os = "macos")]
        {
            let _launcher = Self::build_launcher(config, "is_enabled")?;
            let dir = resolve_macos_launch_agents_dir("is_enabled")?;
            let target = dir.join(format!("{}.plist", config.app_name()));
            is_autostart_entry_enabled_no_symlink_unix(&target, "is_enabled")
        }
        #[cfg(target_os = "linux")]
        {
            let _launcher = Self::build_launcher(config, "is_enabled")?;
            let dir = resolve_host_linux_xdg_autostart_dir()?;
            let target = dir.join(format!("{}.desktop", config.app_name()));
            is_autostart_entry_enabled_no_symlink_unix(&target, "is_enabled")
        }
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(any(target_os = "macos", target_os = "linux"))
        ))]
        {
            let launcher = Self::build_launcher(config, "is_enabled")?;
            launcher
                .is_enabled()
                .map_err(|err| AutostartError::BackendFailed {
                    operation: "is_enabled",
                    message: err.to_string(),
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = config;
            Err(AutostartError::BackendFailed {
                operation: "is_enabled",
                message: "autostart is unsupported on wasm32".to_string(),
            })
        }
    }
}

/// Hermetic in-memory [`AutostartBackend`] for unit and integration testing without touching OS state.
#[derive(Debug, Default)]
pub struct InMemoryAutostartBackend {
    entries: Mutex<BTreeMap<String, AutostartConfig>>,
}

impl InMemoryAutostartBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a snapshot of the stored configuration for `app_name`, if enabled.
    pub fn registered_config(&self, app_name: &str) -> Option<AutostartConfig> {
        let guard = draki_runtime::lock_or_recover(&self.entries);
        guard.get(app_name).cloned()
    }
}

impl AutostartBackend for InMemoryAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        config.validate()?;
        let key = config.app_name().to_string();
        let value = config.clone();
        {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.insert(key, value);
        }
        Ok(())
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        config.validate()?;
        {
            let mut guard = draki_runtime::lock_or_recover(&self.entries);
            guard.remove(config.app_name());
        }
        Ok(())
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        config.validate()?;
        let enabled = {
            let guard = draki_runtime::lock_or_recover(&self.entries);
            guard.contains_key(config.app_name())
        };
        Ok(enabled)
    }
}

/// Deterministic [`AutostartBackend`] backed by [`draki_runtime::mock_io::MockIoHub`].
#[derive(Debug, Clone)]
pub struct MockIoAutostartBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoAutostartBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

impl AutostartBackend for MockIoAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        config.validate()?;
        self.hub.autostart_enable();
        Ok(())
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        config.validate()?;
        self.hub.autostart_disable();
        Ok(())
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        config.validate()?;
        Ok(self.hub.autostart_is_enabled())
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }
}

/// Default [`AutostartBackend`] that automatically selects [`MockIoAutostartBackend`] when
/// [`draki_runtime::mock_io::global_hub()`] is active and falls back to
/// [`SystemAutostartBackend`] otherwise.
#[derive(Debug, Clone)]
pub enum SystemOrMockAutostartBackend {
    System(SystemAutostartBackend),
    Mock(MockIoAutostartBackend),
}

impl Default for SystemOrMockAutostartBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemOrMockAutostartBackend {
    pub fn new() -> Self {
        match draki_runtime::mock_io::global_hub() {
            Some(hub) => Self::Mock(MockIoAutostartBackend::new(hub)),
            None => Self::System(SystemAutostartBackend),
        }
    }
}

impl AutostartBackend for SystemOrMockAutostartBackend {
    fn enable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        match self {
            Self::System(backend) => backend.enable(config),
            Self::Mock(backend) => backend.enable(config),
        }
    }

    fn disable(&self, config: &AutostartConfig) -> Result<(), AutostartError> {
        match self {
            Self::System(backend) => backend.disable(config),
            Self::Mock(backend) => backend.disable(config),
        }
    }

    fn is_enabled(&self, config: &AutostartConfig) -> Result<bool, AutostartError> {
        match self {
            Self::System(backend) => backend.is_enabled(config),
            Self::Mock(backend) => backend.is_enabled(config),
        }
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        match self {
            Self::System(backend) => backend.supported_targets(),
            Self::Mock(backend) => backend.supported_targets(),
        }
    }
}

/// Structured status event payload emitted by [`AutostartPlugin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartStatus {
    pub app_name: String,
    pub enabled: bool,
}

/// Default maximum wait for [`AutostartPlugin::with_desired_on_boot`] during [`DrakiPlugin::on_boot`]
/// before letting slow OS launch-item IPC complete asynchronously on the background worker.
pub const DEFAULT_BOOT_RECONCILE_TIMEOUT: std::time::Duration =
    std::time::Duration::from_millis(150);

/// Desktop plugin managing OS launch-at-login state and reacting to runtime autostart events.
pub struct AutostartPlugin<B: AutostartBackend = SystemOrMockAutostartBackend> {
    config: AutostartConfig,
    backend: Arc<B>,
    desired_on_boot: Option<bool>,
    boot_reconcile_timeout: std::time::Duration,
    #[cfg(not(target_arch = "wasm32"))]
    worker: draki_runtime::PluginTaskWorker,
}

impl AutostartPlugin<SystemOrMockAutostartBackend> {
    pub fn new(config: AutostartConfig) -> Self {
        Self::with_backend(config, SystemOrMockAutostartBackend::new())
    }
}

impl<B: AutostartBackend> AutostartPlugin<B> {
    pub fn with_backend(config: AutostartConfig, backend: B) -> Self {
        Self {
            config,
            backend: Arc::new(backend),
            desired_on_boot: None,
            boot_reconcile_timeout: DEFAULT_BOOT_RECONCILE_TIMEOUT,
            #[cfg(not(target_arch = "wasm32"))]
            worker: draki_runtime::PluginTaskWorker::new(PLUGIN_NAME),
        }
    }

    /// Reconciles autostart to `enabled` automatically during [`DrakiPlugin::on_boot`].
    pub fn with_desired_on_boot(mut self, enabled: bool) -> Self {
        self.desired_on_boot = Some(enabled);
        self
    }

    /// Sets the maximum time [`DrakiPlugin::on_boot`] waits synchronously for OS autostart
    /// reconciliation before letting it finish asynchronously on the background worker.
    pub fn with_boot_reconcile_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.boot_reconcile_timeout = timeout;
        self
    }

    pub fn config(&self) -> &AutostartConfig {
        &self.config
    }

    pub fn enable(&self) -> Result<(), AutostartError> {
        enable_with(&*self.backend, &self.config)
    }

    pub fn disable(&self) -> Result<(), AutostartError> {
        disable_with(&*self.backend, &self.config)
    }

    pub fn is_enabled(&self) -> Result<bool, AutostartError> {
        is_enabled_with(&*self.backend, &self.config)
    }

    pub fn toggle(&self) -> Result<bool, AutostartError> {
        toggle_with(&*self.backend, &self.config)
    }
}

fn enable_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<(), AutostartError> {
    config.validate()?;
    backend.enable(config)
}

fn disable_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<(), AutostartError> {
    config.validate()?;
    backend.disable(config)
}

fn is_enabled_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<bool, AutostartError> {
    config.validate()?;
    backend.is_enabled(config)
}

fn toggle_with<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
) -> Result<bool, AutostartError> {
    let currently_enabled = is_enabled_with(backend, config)?;
    if currently_enabled {
        disable_with(backend, config)?;
        Ok(false)
    } else {
        enable_with(backend, config)?;
        Ok(true)
    }
}

fn reconcile_autostart<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
    desired: bool,
) -> Result<(), AutostartError> {
    let current = is_enabled_with(backend, config)?;
    if desired && !current {
        enable_with(backend, config)?;
    } else if !desired && current {
        disable_with(backend, config)?;
    }
    Ok(())
}

fn emit_autostart_status(config: &AutostartConfig, handle: &AppHandle, enabled: bool) {
    let payload = AutostartStatus {
        app_name: config.app_name().to_string(),
        enabled,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        let _ = handle.emit_plugin_event(PLUGIN_NAME, EVENT_STATUS, json);
    }
}

fn emit_autostart_command_result(handle: &AppHandle, result_kind: &str, enabled: bool) {
    let _ = handle.emit_plugin_event(
        PLUGIN_NAME,
        result_kind,
        if enabled { "true" } else { "false" },
    );
}

fn emit_autostart_error(handle: &AppHandle, err: &AutostartError) {
    let _ = handle.emit_plugin_event(PLUGIN_NAME, EVENT_ERROR, err.to_string());
}

fn execute_autostart_command<B: AutostartBackend>(
    backend: &B,
    config: &AutostartConfig,
    kind: &str,
    result_kind: &'static str,
    handle: &AppHandle,
) {
    let outcome = match kind {
        CMD_ENABLE => enable_with(backend, config).map(|()| true),
        CMD_DISABLE => disable_with(backend, config).map(|()| false),
        CMD_TOGGLE => toggle_with(backend, config),
        CMD_QUERY => is_enabled_with(backend, config),
        _ => return,
    };
    match outcome {
        Ok(enabled) => {
            emit_autostart_status(config, handle, enabled);
            emit_autostart_command_result(handle, result_kind, enabled);
        }
        Err(err) => emit_autostart_error(handle, &err),
    }
}

impl<B: AutostartBackend + 'static> DrakiPlugin for AutostartPlugin<B> {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        DESKTOP_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        let Some(desired) = self.desired_on_boot else {
            return Ok(());
        };
        self.config
            .validate()
            .map_err(|err| PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                message: err.to_string(),
            })?;

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = Arc::clone(&self.backend);
            let config = self.config.clone();
            let handle = ctx.handle().clone();
            let timed_out_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let timed_out_worker = Arc::clone(&timed_out_flag);
            let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<Result<(), AutostartError>>(1);

            self.worker
                .submit(move || {
                    let res = reconcile_autostart(&*backend, &config, desired);
                    if timed_out_worker.load(std::sync::atomic::Ordering::Acquire) {
                        match &res {
                            Ok(()) => emit_autostart_status(&config, &handle, desired),
                            Err(err) => emit_autostart_error(&handle, err),
                        }
                    } else if let Err(std::sync::mpsc::SendError(unsent)) = done_tx.send(res) {
                        match &unsent {
                            Ok(()) => emit_autostart_status(&config, &handle, desired),
                            Err(err) => emit_autostart_error(&handle, err),
                        }
                    }
                })
                .map_err(|err| PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                })?;

            match done_rx.recv_timeout(self.boot_reconcile_timeout) {
                Ok(Ok(())) => {
                    emit_autostart_status(&self.config, ctx.handle(), desired);
                    Ok(())
                }
                Ok(Err(err)) => Err(PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                }),
                Err(_) => {
                    timed_out_flag.store(true, std::sync::atomic::Ordering::Release);
                    // Drain late arrival if worker sent right before store so status isn't dropped.
                    if let Ok(late) = done_rx.try_recv() {
                        match late {
                            Ok(()) => emit_autostart_status(&self.config, ctx.handle(), desired),
                            Err(err) => emit_autostart_error(ctx.handle(), &err),
                        }
                    }
                    Ok(())
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            reconcile_autostart(&*self.backend, &self.config, desired).map_err(|err| {
                PluginError::InitFailed {
                    plugin: PLUGIN_NAME,
                    message: err.to_string(),
                }
            })?;
            emit_autostart_status(&self.config, ctx.handle(), desired);
            Ok(())
        }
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
        let result_kind = match plugin_event.kind.as_str() {
            CMD_ENABLE => EVENT_ENABLE_RESULT,
            CMD_DISABLE => EVENT_DISABLE_RESULT,
            CMD_TOGGLE => EVENT_TOGGLE_RESULT,
            CMD_QUERY => EVENT_QUERY_RESULT,
            _ => return,
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = Arc::clone(&self.backend);
            let config = self.config.clone();
            let kind = plugin_event.kind.clone();
            let handle = ctx.handle().clone();
            if let Err(err) = self.worker.submit(move || {
                execute_autostart_command(&*backend, &config, &kind, result_kind, &handle);
            }) {
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, EVENT_ERROR, err.to_string());
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            execute_autostart_command(
                &*self.backend,
                &self.config,
                &plugin_event.kind,
                result_kind,
                ctx.handle(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use draki_runtime::{AppCommand, AppLifecycle, EngineKind, PluginEvent};

    use super::*;

    fn sample_abs_path() -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(r"C:\Program Files\Draki\draki.exe")
        }
        #[cfg(not(windows))]
        {
            PathBuf::from("/Applications/Draki.app/Contents/MacOS/draki")
        }
    }

    struct ConfigurableBackend {
        enabled: AtomicBool,
        fail_enable: bool,
        fail_disable: bool,
        fail_is_enabled: bool,
        enable_calls: AtomicUsize,
        disable_calls: AtomicUsize,
    }

    impl ConfigurableBackend {
        fn new(initial: bool) -> Self {
            Self {
                enabled: AtomicBool::new(initial),
                fail_enable: false,
                fail_disable: false,
                fail_is_enabled: false,
                enable_calls: AtomicUsize::new(0),
                disable_calls: AtomicUsize::new(0),
            }
        }
    }

    impl AutostartBackend for ConfigurableBackend {
        fn enable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
            self.enable_calls.fetch_add(1, Ordering::Relaxed);
            if self.fail_enable {
                return Err(AutostartError::BackendFailed {
                    operation: "enable",
                    message: "simulated enable failure".to_string(),
                });
            }
            self.enabled.store(true, Ordering::Relaxed);
            Ok(())
        }

        fn disable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
            self.disable_calls.fetch_add(1, Ordering::Relaxed);
            if self.fail_disable {
                return Err(AutostartError::BackendFailed {
                    operation: "disable",
                    message: "simulated disable failure".to_string(),
                });
            }
            self.enabled.store(false, Ordering::Relaxed);
            Ok(())
        }

        fn is_enabled(&self, _config: &AutostartConfig) -> Result<bool, AutostartError> {
            if self.fail_is_enabled {
                return Err(AutostartError::BackendFailed {
                    operation: "is_enabled",
                    message: "simulated query failure".to_string(),
                });
            }
            Ok(self.enabled.load(Ordering::Relaxed))
        }
    }

    #[test]
    fn validates_config_name_path_and_effective_args() {
        for (bad_name, expected_reason) in [
            ("", "must not be empty"),
            ("   ", "must not be empty"),
            (" Draki", "leading or trailing whitespace"),
            ("Draki ", "leading or trailing whitespace"),
            (".", "contain `..`"),
            ("..", "contain `..`"),
            ("Draki..App", "contain `..`"),
            ("..Draki", "contain `..`"),
            ("Draki/App", "control characters or path separators"),
            ("Draki\\App", "control characters or path separators"),
            ("Bad\nName", "control characters or path separators"),
        ] {
            let err = AutostartConfig::new(bad_name, sample_abs_path())
                .expect_err("invalid app name must fail");
            assert!(matches!(
                err,
                AutostartError::InvalidAppName { ref reason } if reason.contains(expected_reason)
            ));
        }

        let mut nul_path = sample_abs_path().into_os_string();
        nul_path.push("\0bad");
        let mut nl_path = sample_abs_path().into_os_string();
        nl_path.push("\nbad");
        let mut quoted_path = sample_abs_path().into_os_string();
        quoted_path.push("\"evil");
        for (bad_path, expected_reason) in [
            (PathBuf::new(), "must not be empty"),
            (PathBuf::from("relative/bin/draki"), "must be absolute"),
            (PathBuf::from(nul_path), "NUL bytes"),
            (PathBuf::from(nl_path), "control characters"),
            (PathBuf::from(quoted_path), "double quotes"),
        ] {
            let err = AutostartConfig::new("Draki", bad_path.clone())
                .expect_err("invalid path must fail");
            assert!(matches!(
                err,
                AutostartError::InvalidExecutablePath { ref path, ref reason }
                    if path == &bad_path && reason.contains(expected_reason)
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let non_utf8 = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/draki-\xff"));
            let err = AutostartConfig::new("Draki", non_utf8.clone())
                .expect_err("non-UTF-8 path must fail");
            assert!(matches!(
                err,
                AutostartError::InvalidExecutablePath { ref path, ref reason }
                    if path == &non_utf8 && reason.contains("valid UTF-8")
            ));
        }

        // Default hidden == false never injects `--hidden`.
        let visible_cfg = AutostartConfig::new("Draki", sample_abs_path())
            .expect("valid config")
            .with_args(["--minimized"])
            .expect("valid args")
            .with_arg("--quiet")
            .expect("valid single arg");
        assert!(!visible_cfg.hidden());
        assert_eq!(visible_cfg.effective_args(), vec!["--minimized", "--quiet"]);

        let cfg = visible_cfg.with_hidden(true);
        assert_eq!(
            cfg.effective_args(),
            vec!["--minimized", "--quiet", "--hidden"]
        );

        // Reject NUL, CR, LF, and other C0/C1 control chars in launch arguments.
        for bad_arg in [
            "--flag\0evil",
            "--flag\revil",
            "--flag\nevil",
            "--flag\x07evil",
        ] {
            let single_err = AutostartConfig::new("Draki", sample_abs_path())
                .unwrap()
                .with_arg(bad_arg)
                .expect_err("invalid single arg must fail");
            assert!(matches!(single_err, AutostartError::InvalidArg { .. }));

            let multi_err = AutostartConfig::new("Draki", sample_abs_path())
                .unwrap()
                .with_args(["--ok", bad_arg])
                .expect_err("invalid args slice must fail");
            assert!(matches!(multi_err, AutostartError::InvalidArg { .. }));
        }

        // Does not duplicate `--hidden` if already supplied.
        let dedup = AutostartConfig::new("Draki", sample_abs_path())
            .expect("valid config")
            .with_args(["--hidden", "--tray"])
            .expect("valid args")
            .with_hidden(true);
        assert_eq!(dedup.effective_args(), vec!["--hidden", "--tray"]);

        // verify_executable_exists rejects nonexistent paths and accepts existing executables.
        let missing_path = std::env::temp_dir().join(format!(
            "draki-nonexistent-executable-{}-9f2a7c",
            std::process::id()
        ));
        let missing_cfg = AutostartConfig::new("Draki", missing_path.clone()).unwrap();
        assert!(matches!(
            missing_cfg.verify_executable_exists(),
            Err(AutostartError::InvalidExecutablePath { ref path, ref reason })
                if path == &missing_path && reason.contains("does not exist")
        ));
        let current_exe = std::env::current_exe().expect("resolve test executable path");
        let existing_cfg = AutostartConfig::new("Draki", current_exe).unwrap();
        existing_cfg
            .verify_executable_exists()
            .expect("current test executable must exist");
    }

    #[test]
    fn cross_os_autostart_renderers_escape_xml_desktop_exec_xdg_dirs_and_windows_run_keys() {
        #[cfg(windows)]
        let tricky_exe = PathBuf::from(r"C:\Program Files (x86)\Draki & Co <Dev>\draki 100%.exe");
        #[cfg(not(windows))]
        let tricky_exe =
            PathBuf::from("/Applications/Draki & Co <Dev> '100%'/Contents/MacOS/draki");

        let injection_args = [
            "",
            "two words",
            "</string><key>KeepAlive</key><true/><string>",
            r#"--filter="a\"b\c""#,
            "path\\trailing\\",
            "$HOME `uname` %f %U & calc.exe | rem",
        ];
        let cfg = AutostartConfig::new("dev.draki.desktop_1", &tricky_exe)
            .expect("valid tricky config")
            .with_args(injection_args)
            .expect("valid injection-attempt args")
            .with_hidden(true);

        // 1. macOS LaunchAgent `.plist` XML escaping prevents tag injection and validates via `plutil`.
        let plist = render_macos_launch_agent_plist(&cfg).expect("render plist");
        assert!(
            !plist.contains("<key>KeepAlive</key>"),
            "XML tag injection must be escaped inside <string>: {plist}"
        );
        assert!(plist.contains("&lt;/string&gt;&lt;key&gt;KeepAlive&lt;/key&gt;"));
        assert!(plist.contains("&amp; Co &lt;Dev&gt;"));

        #[cfg(target_os = "macos")]
        {
            use std::io::Write as _;
            use std::process::{Command, Stdio};

            let mut lint = Command::new("/usr/bin/plutil")
                .args(["-lint", "-s", "--", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn plutil");
            lint.stdin
                .take()
                .unwrap()
                .write_all(plist.as_bytes())
                .unwrap();
            let out = lint.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "plutil rejected generated plist: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        // 2. Linux XDG `.desktop` Exec= escaping and XDG_CONFIG_HOME directory hygiene.
        let desktop = render_linux_desktop_entry(&cfg).expect("render desktop entry");
        assert!(desktop.starts_with("[Desktop Entry]\n"));
        assert!(
            desktop.contains("100%%"),
            "percent field codes must be doubled in Exec=: {desktop}"
        );
        assert!(
            desktop.contains(r#"\\$HOME \\`uname\\` %%f %%U & calc.exe | rem"#),
            "shell specials and field codes inside quoted Exec= arg must be double-escaped: {desktop}"
        );

        let no_args_cfg = AutostartConfig::new("dev.draki.noargs", sample_abs_path()).unwrap();
        let no_args_desktop = render_linux_desktop_entry(&no_args_cfg).unwrap();
        for line in no_args_desktop.lines() {
            if line.starts_with("Exec=") {
                assert!(
                    !line.ends_with(' '),
                    "Exec= line with zero args must not have trailing space: {line:?}"
                );
            }
        }

        // XDG Base Directory Specification: absolute XDG_CONFIG_HOME wins; empty/relative falls back.
        assert_eq!(
            resolve_linux_xdg_autostart_dir(
                Some(std::ffi::OsStr::new("/var/lib/draki-xdg")),
                Some(Path::new("/var/lib/fallback-home")),
            )
            .unwrap(),
            PathBuf::from("/var/lib/draki-xdg/autostart")
        );
        assert_eq!(
            resolve_linux_xdg_autostart_dir(
                Some(std::ffi::OsStr::new("relative/config")),
                Some(Path::new("/var/lib/fallback-home")),
            )
            .unwrap(),
            PathBuf::from("/var/lib/fallback-home/.config/autostart")
        );
        assert!(resolve_linux_xdg_autostart_dir(None, Some(Path::new("rel/home"))).is_err());

        // 3. Windows Registry `Run` command-line quoting preserves CommandLineToArgvW round-trip rules.
        let win_cmd = format_windows_run_command(&cfg).expect("format Windows Run command");
        let exe_display = tricky_exe.to_str().unwrap();
        assert!(
            win_cmd.starts_with(&format!("\"{exe_display}\" ")),
            "Windows Run command must start with quoted executable path: {win_cmd}"
        );
        assert_eq!(quote_windows_argv_arg("").unwrap(), "\"\"");
        assert_eq!(quote_windows_argv_arg("--quiet").unwrap(), "--quiet");
        assert_eq!(
            quote_windows_argv_arg(r#"C:\Dir With Spaces\"#).unwrap(),
            r#""C:\Dir With Spaces\\""#
        );
        assert_eq!(quote_windows_argv_arg(r#"a\"b"#).unwrap(), r#""a\\\"b""#);
        assert_eq!(
            quote_windows_argv_arg("foo&calc.exe").unwrap(),
            "\"foo&calc.exe\""
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomic_unix_autostart_writer_enforces_0700_dir_and_refuses_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        struct TempRoot(PathBuf);
        impl Drop for TempRoot {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root_path = std::env::temp_dir().join(format!(
            "draki-autostart-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root_path).expect("create temp root");
        let root = TempRoot(root_path);
        let autostart_dir = root.0.join("xdg-config").join("autostart");
        let cfg = AutostartConfig::new("dev.draki.app", sample_abs_path())
            .unwrap()
            .with_hidden(true);
        let desktop = render_linux_desktop_entry(&cfg).unwrap();

        let written = write_autostart_entry_atomic_unix(
            &autostart_dir,
            "dev.draki.app.desktop",
            &desktop,
            "enable",
        )
        .expect("atomic autostart write");
        assert_eq!(
            std::fs::symlink_metadata(&autostart_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert!(is_autostart_entry_enabled_no_symlink_unix(&written, "is_enabled").unwrap());
        remove_autostart_entry_no_symlink_unix(&written, "disable").expect("clean remove");
        assert!(!is_autostart_entry_enabled_no_symlink_unix(&written, "is_enabled").unwrap());

        // Symlink at target file path MUST NOT be overwritten or unlinked.
        let victim = root.0.join("victim.txt");
        std::fs::write(&victim, b"protected").unwrap();
        let squatted = autostart_dir.join("squatted.desktop");
        symlink(&victim, &squatted).unwrap();

        assert!(
            write_autostart_entry_atomic_unix(
                &autostart_dir,
                "squatted.desktop",
                &desktop,
                "enable",
            )
            .is_err()
        );
        assert!(is_autostart_entry_enabled_no_symlink_unix(&squatted, "is_enabled").is_err());
        assert!(remove_autostart_entry_no_symlink_unix(&squatted, "disable").is_err());
        assert_eq!(std::fs::read(&victim).unwrap(), b"protected");
    }

    #[test]
    fn in_memory_backend_supports_enable_disable_toggle_isolation_and_idempotency() {
        let backend = Arc::new(InMemoryAutostartBackend::new());
        let cfg = AutostartConfig::new("DrakiMark", sample_abs_path())
            .unwrap()
            .with_args(["--background"])
            .unwrap()
            .with_hidden(true);
        let other_cfg = AutostartConfig::new("DrakiNotes", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&backend));
        let other_plugin = AutostartPlugin::with_backend(other_cfg, Arc::clone(&backend));

        assert!(!plugin.is_enabled().unwrap());
        plugin.enable().unwrap();
        assert!(plugin.is_enabled().unwrap());
        assert!(!other_plugin.is_enabled().unwrap());
        assert_eq!(backend.registered_config("DrakiMark"), Some(cfg));

        other_plugin.enable().unwrap();
        assert!(other_plugin.is_enabled().unwrap());

        // Repeated enable is idempotent.
        plugin.enable().unwrap();
        assert!(plugin.is_enabled().unwrap());

        assert!(!plugin.toggle().unwrap());
        assert!(!plugin.is_enabled().unwrap());
        assert!(other_plugin.is_enabled().unwrap());

        assert!(plugin.toggle().unwrap());
        assert!(plugin.is_enabled().unwrap());

        plugin.disable().unwrap();
        assert!(!plugin.is_enabled().unwrap());
        assert!(other_plugin.is_enabled().unwrap());
        // Repeated disable is idempotent.
        plugin.disable().unwrap();
        assert!(!plugin.is_enabled().unwrap());
    }

    #[test]
    fn lifecycle_reconciles_on_boot_handles_commands_and_propagates_errors() {
        let backend = Arc::new(InMemoryAutostartBackend::new());
        let cfg = AutostartConfig::new("Draki", sample_abs_path()).unwrap();

        // Reject on WASM target.
        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebDraki",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let wasm_err = wasm_host
            .register_plugin(AutostartPlugin::with_backend(
                cfg.clone(),
                Arc::clone(&backend),
            ))
            .err()
            .expect("autostart plugin must be rejected on wasm");
        assert!(matches!(
            wasm_err,
            PluginError::UnsupportedPlatform {
                plugin: PLUGIN_NAME,
                target: TargetPlatform::Wasm
            }
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        host.register_plugin(
            AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&backend))
                .with_desired_on_boot(true),
        )
        .expect("register autostart plugin");
        host.boot()
            .expect("boot must reconcile autostart to enabled");

        assert!(backend.is_enabled(&cfg).unwrap());
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("boot status event"),
            "Draki",
            true,
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_TOGGLE,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("toggle status event"),
            "Draki",
            false,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("toggle result event"),
            EVENT_TOGGLE_RESULT,
            false,
        );
        assert!(!backend.is_enabled(&cfg).unwrap());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_ENABLE,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("enable status event"),
            "Draki",
            true,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("enable result event"),
            EVENT_ENABLE_RESULT,
            true,
        );
        assert!(backend.is_enabled(&cfg).unwrap());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_DISABLE,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("disable status event"),
            "Draki",
            false,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("disable result event"),
            EVENT_DISABLE_RESULT,
            false,
        );
        assert!(!backend.is_enabled(&cfg).unwrap());

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_QUERY,
            "",
        )));
        assert_status_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("query status event"),
            "Draki",
            false,
        );
        assert_result_event(
            cmd_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("query result event"),
            EVENT_QUERY_RESULT,
            false,
        );

        // Emitted status/result events and unrelated plugin events are ignored without looping.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            EVENT_STATUS,
            r#"{"app_name":"Draki","enabled":false}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            EVENT_QUERY_RESULT,
            "false",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "unrelated",
            CMD_ENABLE,
            "",
        )));
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Reconciling desired_on_boot(false) disables a previously enabled backend entry.
        backend.enable(&cfg).unwrap();
        let mut disable_on_boot_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Windows,
            8,
        );
        let disable_rx = disable_on_boot_host.command_receiver();
        disable_on_boot_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&backend))
                    .with_desired_on_boot(false),
            )
            .unwrap();
        disable_on_boot_host.boot().unwrap();
        assert!(!backend.is_enabled(&cfg).unwrap());
        assert_status_event(
            disable_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("disable-on-boot status event"),
            "Draki",
            false,
        );

        // Idempotent boot reconciliation: already-enabled backend skips `enable()` but emits status.
        let already_enabled = Arc::new(ConfigurableBackend::new(true));
        let mut noop_boot_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let noop_rx = noop_boot_host.command_receiver();
        noop_boot_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), Arc::clone(&already_enabled))
                    .with_desired_on_boot(true),
            )
            .unwrap();
        noop_boot_host.boot().unwrap();
        assert_eq!(already_enabled.enable_calls.load(Ordering::Relaxed), 0);
        assert_eq!(already_enabled.disable_calls.load(Ordering::Relaxed), 0);
        assert_status_event(
            noop_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("idempotent status event"),
            "Draki",
            true,
        );

        // Without desired_on_boot, boot leaves existing backend state untouched and emits nothing.
        backend.enable(&cfg).unwrap();
        let mut passive_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let passive_rx = passive_host.command_receiver();
        passive_host
            .register_plugin(AutostartPlugin::with_backend(
                cfg.clone(),
                Arc::clone(&backend),
            ))
            .unwrap();
        passive_host.boot().unwrap();
        assert!(backend.is_enabled(&cfg).unwrap());
        assert_eq!(
            passive_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        // Boot reconciliation failures propagate exact error causes for is_enabled, enable, disable.
        let mut query_fail = ConfigurableBackend::new(false);
        query_fail.fail_is_enabled = true;
        let mut query_fail_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        query_fail_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), query_fail).with_desired_on_boot(true),
            )
            .unwrap();
        let query_err = query_fail_host
            .boot()
            .expect_err("query failure during boot reconciliation must fail boot");
        assert!(matches!(
            query_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("is_enabled") && message.contains("simulated query failure")
        ));

        let mut enable_fail = ConfigurableBackend::new(false);
        enable_fail.fail_enable = true;
        let mut enable_fail_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        enable_fail_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), enable_fail).with_desired_on_boot(true),
            )
            .unwrap();
        let enable_err = enable_fail_host
            .boot()
            .expect_err("enable failure during boot reconciliation must fail boot");
        assert!(matches!(
            enable_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("enable") && message.contains("simulated enable failure")
        ));

        let mut disable_fail = ConfigurableBackend::new(true);
        disable_fail.fail_disable = true;
        let mut disable_fail_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        disable_fail_host
            .register_plugin(
                AutostartPlugin::with_backend(cfg.clone(), disable_fail)
                    .with_desired_on_boot(false),
            )
            .unwrap();
        let disable_err = disable_fail_host
            .boot()
            .expect_err("disable failure during boot reconciliation must fail boot");
        assert!(matches!(
            disable_err,
            PluginError::InitFailed {
                plugin: PLUGIN_NAME,
                ref message
            } if message.contains("disable") && message.contains("simulated disable failure")
        ));

        // Partial toggle() failures propagate exact operation and message.
        let mut toggle_enable_fail = ConfigurableBackend::new(false);
        toggle_enable_fail.fail_enable = true;
        let toggle_enable_plugin = AutostartPlugin::with_backend(cfg.clone(), toggle_enable_fail);
        assert!(matches!(
            toggle_enable_plugin.toggle(),
            Err(AutostartError::BackendFailed {
                operation: "enable",
                ref message
            }) if message.contains("simulated enable failure")
        ));

        let mut toggle_disable_fail = ConfigurableBackend::new(true);
        toggle_disable_fail.fail_disable = true;
        let toggle_disable_plugin = AutostartPlugin::with_backend(cfg.clone(), toggle_disable_fail);
        assert!(matches!(
            toggle_disable_plugin.toggle(),
            Err(AutostartError::BackendFailed {
                operation: "disable",
                ref message
            }) if message.contains("simulated disable failure")
        ));

        // Runtime event commands emit EVENT_ERROR for enable, disable, toggle, and query failures.
        let mut all_fail = ConfigurableBackend::new(false);
        all_fail.fail_enable = true;
        all_fail.fail_disable = true;
        all_fail.fail_is_enabled = true;
        let mut failing_event_host = AppLifecycle::with_target_and_capacity(
            "Draki",
            "dev.draki.app",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        let fail_rx = failing_event_host.command_receiver();
        failing_event_host
            .register_plugin(AutostartPlugin::with_backend(cfg, all_fail))
            .unwrap();
        failing_event_host.boot().unwrap();
        for (cmd, expected_substr) in [
            (CMD_ENABLE, "simulated enable failure"),
            (CMD_DISABLE, "simulated disable failure"),
            (CMD_TOGGLE, "simulated query failure"),
            (CMD_QUERY, "simulated query failure"),
        ] {
            failing_event_host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                PLUGIN_NAME,
                cmd,
                "",
            )));
            match fail_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("error event must be emitted")
            {
                AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) => {
                    assert_eq!(plugin, PLUGIN_NAME);
                    assert_eq!(kind, EVENT_ERROR);
                    assert!(
                        payload.contains(expected_substr),
                        "expected `{expected_substr}` in `{payload}`"
                    );
                }
                other => panic!("expected error PluginEvent, got {other:?}"),
            }
        }
    }

    #[test]
    fn rejects_deserialized_invalid_configs_in_plugin_and_system_backend() {
        #[derive(Clone, Copy)]
        enum ExpectedValidationError {
            AppName(&'static str),
            ExecutablePath(&'static str),
            Arg(&'static str),
        }

        let assert_expected_err =
            |err: AutostartError, expected: ExpectedValidationError| match (expected, err) {
                (
                    ExpectedValidationError::AppName(substr),
                    AutostartError::InvalidAppName { reason },
                ) => assert!(
                    reason.contains(substr),
                    "expected `{substr}` in InvalidAppName reason `{reason}`"
                ),
                (
                    ExpectedValidationError::ExecutablePath(substr),
                    AutostartError::InvalidExecutablePath { reason, .. },
                ) => assert!(
                    reason.contains(substr),
                    "expected `{substr}` in InvalidExecutablePath reason `{reason}`"
                ),
                (ExpectedValidationError::Arg(substr), AutostartError::InvalidArg { reason }) => {
                    assert!(
                        reason.contains(substr),
                        "expected `{substr}` in InvalidArg reason `{reason}`"
                    )
                }
                (_, actual) => panic!("unexpected AutostartError variant: {actual:?}"),
            };

        let abs_path = sample_abs_path();
        let invalid_cases = [
            (
                serde_json::json!({
                    "app_name": "..",
                    "app_path": abs_path,
                    "args": [],
                    "hidden": false,
                }),
                ExpectedValidationError::AppName("contain `..`"),
            ),
            (
                serde_json::json!({
                    "app_name": ".",
                    "app_path": abs_path,
                    "args": [],
                    "hidden": false,
                }),
                ExpectedValidationError::AppName("contain `..`"),
            ),
            (
                serde_json::json!({
                    "app_name": "Draki",
                    "app_path": "relative/draki",
                    "args": [],
                    "hidden": false,
                }),
                ExpectedValidationError::ExecutablePath("must be absolute"),
            ),
            (
                serde_json::json!({
                    "app_name": "Draki",
                    "app_path": abs_path,
                    "args": ["--ok", "--bad\0arg"],
                    "hidden": false,
                }),
                ExpectedValidationError::Arg("NUL, CR, or LF"),
            ),
            (
                serde_json::json!({
                    "app_name": "Draki",
                    "app_path": abs_path,
                    "args": ["--bad\narg"],
                    "hidden": false,
                }),
                ExpectedValidationError::Arg("NUL, CR, or LF"),
            ),
        ];

        for (json_val, expected) in invalid_cases {
            let untrusted: AutostartConfig =
                serde_json::from_value(json_val).expect("deserialize raw AutostartConfig");
            assert_expected_err(
                untrusted
                    .validate()
                    .expect_err("deserialized invalid config must fail validate()"),
                expected,
            );

            let backend = Arc::new(ConfigurableBackend::new(false));
            let plugin = AutostartPlugin::with_backend(untrusted.clone(), Arc::clone(&backend));
            assert_expected_err(
                plugin
                    .enable()
                    .expect_err("enable must reject invalid config"),
                expected,
            );
            assert_expected_err(
                plugin
                    .disable()
                    .expect_err("disable must reject invalid config"),
                expected,
            );
            assert_expected_err(
                plugin
                    .is_enabled()
                    .expect_err("is_enabled must reject invalid config"),
                expected,
            );
            assert_expected_err(
                plugin
                    .toggle()
                    .expect_err("toggle must reject invalid config"),
                expected,
            );
            assert_eq!(backend.enable_calls.load(Ordering::Relaxed), 0);
            assert_eq!(backend.disable_calls.load(Ordering::Relaxed), 0);

            #[cfg(not(target_arch = "wasm32"))]
            assert_expected_err(
                SystemAutostartBackend::build_launcher(&untrusted, "enable").expect_err(
                    "SystemAutostartBackend::build_launcher must reject invalid config",
                ),
                expected,
            );
        }
    }

    #[test]
    fn declares_desktop_only_engines_and_rejects_web_engine() {
        let backend = Arc::new(InMemoryAutostartBackend::new());
        let cfg = AutostartConfig::new("Draki", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::with_backend(cfg, backend);

        assert_eq!(plugin.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(plugin.supported_engines(), DESKTOP_ENGINES);
        let meta = plugin.metadata();
        assert!(meta.supports_engine(EngineKind::Iced));
        assert!(meta.supports_engine(EngineKind::Gpui));
        assert!(!meta.supports_target(TargetPlatform::Wasm));
    }

    fn assert_status_event(cmd: AppCommand, expected_app: &str, expected_enabled: bool) {
        match cmd {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_STATUS);
                let status: AutostartStatus =
                    serde_json::from_str(&payload).expect("valid AutostartStatus JSON");
                assert_eq!(status.app_name, expected_app);
                assert_eq!(status.enabled, expected_enabled);
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
    }

    fn assert_result_event(cmd: AppCommand, expected_kind: &str, expected_enabled: bool) {
        match cmd {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, expected_kind);
                assert!(draki_runtime::is_plugin_result_kind(&kind));
                assert_eq!(payload, if expected_enabled { "true" } else { "false" });
            }
            other => panic!("expected PluginEvent result, got {other:?}"),
        }
    }

    #[test]
    fn mock_io_routes_default_constructor_with_all_targets_and_monotonic_journal() {
        let hub = Arc::new(MockIoHub::new());
        let _guard = draki_runtime::mock_io::install_scoped(Arc::clone(&hub));

        let cfg = AutostartConfig::new("MockDraki", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::new(cfg);
        assert_eq!(plugin.supported_targets(), ALL_TARGETS);
        assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

        let mut host = AppLifecycle::with_target_and_capacity(
            "MockAuto",
            "dev.draki.mockauto",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin)
            .expect("mock autostart must register on ALL_TARGETS");
        host.boot().expect("boot mock autostart");

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_QUERY,
            "",
        )));
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "MockDraki",
            false,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_QUERY_RESULT,
            false,
        );

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_ENABLE,
            "",
        )));
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "MockDraki",
            true,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_ENABLE_RESULT,
            true,
        );
        assert!(hub.autostart_snapshot().enabled);

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_DISABLE,
            "",
        )));
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "MockDraki",
            false,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_DISABLE_RESULT,
            false,
        );
        assert!(!hub.autostart_snapshot().enabled);

        let journal = hub.journal();
        assert_eq!(journal.len(), 3);
        let seqs: Vec<u64> = journal.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3]);
        assert_eq!(journal[0].plugin, "autostart");
        assert_eq!(journal[0].op, "is_enabled");
        assert_eq!(journal[1].op, "enable");
        assert_eq!(journal[2].op, "disable");
    }

    #[test]
    fn on_event_and_stalled_on_boot_do_not_stall_ui_thread() {
        struct GatedAutostartBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
            state: AtomicBool,
        }

        impl AutostartBackend for GatedAutostartBackend {
            fn enable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
                let _ = self.entered_tx.send(());
                let _ = draki_runtime::lock_or_recover(&self.release_rx).recv();
                self.state.store(true, Ordering::SeqCst);
                Ok(())
            }

            fn disable(&self, _config: &AutostartConfig) -> Result<(), AutostartError> {
                self.state.store(false, Ordering::SeqCst);
                Ok(())
            }

            fn is_enabled(&self, _config: &AutostartConfig) -> Result<bool, AutostartError> {
                Ok(self.state.load(Ordering::SeqCst))
            }
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(2);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(2);
        let backend = Arc::new(GatedAutostartBackend {
            entered_tx,
            release_rx: std::sync::Mutex::new(release_rx),
            state: AtomicBool::new(false),
        });

        let config = AutostartConfig::new("DrakiOffload", sample_abs_path()).unwrap();
        let plugin = AutostartPlugin::with_backend(config, Arc::clone(&backend))
            .with_desired_on_boot(true)
            .with_boot_reconcile_timeout(std::time::Duration::from_millis(25));

        let mut host = AppLifecycle::with_target_and_capacity(
            "AutostartOffload",
            "dev.draki.autostart.offload",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(plugin).unwrap();

        let boot_start = std::time::Instant::now();
        host.boot()
            .expect("stalled backend must not fail or hang UI boot");
        assert!(boot_start.elapsed() < std::time::Duration::from_millis(500));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker entered boot enable");
        release_tx.send(()).unwrap();
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "DrakiOffload",
            true,
        );

        // Now reset state=false and test non-blocking on_event("enable").
        backend.state.store(false, Ordering::SeqCst);
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            CMD_ENABLE,
            "",
        )));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker entered on_event enable without stalling caller");
        assert!(rx.try_recv().is_err());

        release_tx.send(()).unwrap();
        assert_status_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            "DrakiOffload",
            true,
        );
        assert_result_event(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            EVENT_ENABLE_RESULT,
            true,
        );
        host.shutdown();
    }
}
