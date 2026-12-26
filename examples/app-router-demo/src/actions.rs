//! Pure UI-agnostic Rust business actions — ZERO `iced::*` imports!
//! These async functions can be unit-tested independently and reused across any Draki target.

/// Structured section metadata loaded asynchronously for `/settings/[section]`.
#[derive(Debug, Clone, Default)]
pub struct SectionInfo {
    pub description: String,
    pub badge: String,
}

/// Runs automatically when entering `/widgets` via `#[draki(on_mount, then = "on_runtime_loaded")]`.
pub async fn load_runtime_info() -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    format!("Native target ready · {os}/{arch} · zero JS runtime")
}

/// Runs automatically when entering `/settings/[section]` via `#[draki(on_mount, then = "on_loaded")]`.
pub async fn load_section(section: String) -> Result<SectionInfo, String> {
    let (description, badge) = match section.as_str() {
        "general" => (
            "Configure workspace name, startup route, and language preferences.",
            "Core Workspace",
        ),
        "appearance" => (
            "Customize dark palette tokens, font scaling, and window vibrancy.",
            "Visual Theme",
        ),
        "security" => (
            "Manage hardware keys, session timeouts, and static evaluation guards.",
            "Hardened",
        ),
        _ => (
            "Custom dynamic settings section resolved at compile time.",
            "Dynamic Route",
        ),
    };
    Ok(SectionInfo {
        description: description.to_string(),
        badge: badge.to_string(),
    })
}

/// Triggered imperatively on submit via `#[draki(then = "on_saved")]`.
pub async fn save_note(title: String, language: String) -> Result<String, String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err("Title cannot be empty — enter a note title first.".to_string());
    }
    Ok(format!(
        "Saved \"{trimmed}\" for {language} ({} bytes)",
        trimmed.len()
    ))
}
