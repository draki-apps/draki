use draki_runtime::{json_escape_string, parse_plugin_result_payload};
use serde::Deserialize;

use crate::MenuError;
use crate::config::{validate_identifier, validate_menu_label};

/// Maximum permitted raw byte length for a `"menu"` plugin command payload (64 KiB).
pub const MAX_MENU_PAYLOAD_BYTES: usize = 64 * 1024;

fn check_raw_payload_bounds(kind: &str, raw: &str) -> Result<(), MenuError> {
    if raw.len() > MAX_MENU_PAYLOAD_BYTES {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: format!(
                "payload exceeds maximum length ({} > {MAX_MENU_PAYLOAD_BYTES} bytes)",
                raw.len()
            ),
        });
    }
    if raw.contains('\0') {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: "payload must not contain NUL bytes".to_string(),
        });
    }
    Ok(())
}

fn validate_parsed_id(kind: &str, raw_id: &str, is_menu: bool) -> Result<String, MenuError> {
    let trimmed = raw_id.trim();
    if trimmed.is_empty() {
        return Err(if is_menu {
            MenuError::EmptyMenuId
        } else {
            MenuError::EmptyItemId
        });
    }
    validate_identifier(trimmed, is_menu).map_err(|err| match err {
        MenuError::InvalidPayload { reason, .. } => MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason,
        },
        other => other,
    })?;
    Ok(trimmed.to_string())
}

fn decode_json_string_payload(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('"') || !trimmed.ends_with('"') {
        return None;
    }
    let decoded = parse_plugin_result_payload(trimmed);
    let roundtrip = format!("\"{}\"", json_escape_string(&decoded));
    (roundtrip == trimmed).then_some(decoded)
}

#[derive(Deserialize)]
struct PopupJsonPayload {
    id: String,
    #[serde(default)]
    x: Option<f32>,
    #[serde(default)]
    y: Option<f32>,
}

#[derive(Deserialize)]
struct SetEnabledJsonPayload {
    id: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct SetCheckedJsonPayload {
    id: String,
    checked: bool,
}

#[derive(Deserialize)]
struct SetLabelJsonPayload {
    id: String,
    label: String,
}

#[derive(Deserialize)]
struct IdJsonPayload {
    id: String,
}

#[derive(Clone, Copy)]
pub(crate) enum BoolMutationKind {
    Enabled,
    Checked,
}

impl BoolMutationKind {
    const fn event_kind(self) -> &'static str {
        match self {
            Self::Enabled => "set_enabled",
            Self::Checked => "set_checked",
        }
    }

    const fn field_name(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Checked => "checked",
        }
    }
}

pub(crate) fn validate_finite_position(
    kind: &str,
    position: Option<(f32, f32)>,
) -> Result<(), MenuError> {
    if let Some((x, y)) = position
        && (!x.is_finite() || !y.is_finite())
    {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: "coordinates must be finite".to_string(),
        });
    }
    Ok(())
}

pub(crate) fn parse_popup_payload(raw: &str) -> Result<(String, Option<(f32, f32)>), MenuError> {
    check_raw_payload_bounds("popup", raw)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MenuError::InvalidPayload {
            kind: "popup".to_string(),
            reason: "menu id must not be empty".to_string(),
        });
    }
    if trimmed.starts_with('{') {
        let parsed: PopupJsonPayload =
            serde_json::from_str(trimmed).map_err(|err| MenuError::InvalidPayload {
                kind: "popup".to_string(),
                reason: err.to_string(),
            })?;
        let clean_id = validate_parsed_id("popup", &parsed.id, true)?;
        let pos = match (parsed.x, parsed.y) {
            (Some(x), Some(y)) => {
                validate_finite_position("popup", Some((x, y)))?;
                Some((x, y))
            }
            (None, None) => None,
            _ => {
                return Err(MenuError::InvalidPayload {
                    kind: "popup".to_string(),
                    reason: "x and y must both be finite numbers or both omitted".to_string(),
                });
            }
        };
        return Ok((clean_id, pos));
    }

    let lines: Vec<&str> = raw.split('\n').collect();
    match lines.as_slice() {
        [id] => {
            let clean = validate_parsed_id("popup", id, true)?;
            Ok((clean, None))
        }
        [id, x_raw, y_raw] => {
            let clean = validate_parsed_id("popup", id, true)?;
            let x: f32 = x_raw
                .trim()
                .parse()
                .map_err(|_| MenuError::InvalidPayload {
                    kind: "popup".to_string(),
                    reason: format!("invalid x coordinate `{x_raw}`"),
                })?;
            let y: f32 = y_raw
                .trim()
                .parse()
                .map_err(|_| MenuError::InvalidPayload {
                    kind: "popup".to_string(),
                    reason: format!("invalid y coordinate `{y_raw}`"),
                })?;
            validate_finite_position("popup", Some((x, y)))?;
            Ok((clean, Some((x, y))))
        }
        _ => Err(MenuError::InvalidPayload {
            kind: "popup".to_string(),
            reason: "expected menu id, `id\\nx\\ny`, or JSON object".to_string(),
        }),
    }
}

pub(crate) fn parse_bool_mutation_payload(
    mutation: BoolMutationKind,
    raw: &str,
) -> Result<(String, bool), MenuError> {
    let kind = mutation.event_kind();
    check_raw_payload_bounds(kind, raw)?;
    let field = mutation.field_name();
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let (id, flag) = match mutation {
            BoolMutationKind::Enabled => {
                let parsed: SetEnabledJsonPayload =
                    serde_json::from_str(trimmed).map_err(|err| MenuError::InvalidPayload {
                        kind: kind.to_string(),
                        reason: err.to_string(),
                    })?;
                (parsed.id, parsed.enabled)
            }
            BoolMutationKind::Checked => {
                let parsed: SetCheckedJsonPayload =
                    serde_json::from_str(trimmed).map_err(|err| MenuError::InvalidPayload {
                        kind: kind.to_string(),
                        reason: err.to_string(),
                    })?;
                (parsed.id, parsed.checked)
            }
        };
        let clean_id = validate_parsed_id(kind, &id, false)?;
        return Ok((clean_id, flag));
    }

    let Some((id, flag_raw)) = raw.split_once('\n') else {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: format!("expected `id\\n<{field}>` or JSON object"),
        });
    };
    let clean_id = validate_parsed_id(kind, id, false)?;
    let flag = match flag_raw.trim() {
        "true" => true,
        "false" => false,
        other => {
            return Err(MenuError::InvalidPayload {
                kind: kind.to_string(),
                reason: format!("invalid boolean `{other}`"),
            });
        }
    };
    Ok((clean_id, flag))
}

pub(crate) fn parse_label_payload(raw: &str) -> Result<(String, String), MenuError> {
    check_raw_payload_bounds("set_label", raw)?;
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: SetLabelJsonPayload =
            serde_json::from_str(trimmed).map_err(|err| MenuError::InvalidPayload {
                kind: "set_label".to_string(),
                reason: err.to_string(),
            })?;
        let clean_id = validate_parsed_id("set_label", &parsed.id, false)?;
        validate_menu_label(&clean_id, &parsed.label).map_err(|err| match err {
            MenuError::InvalidPayload { reason, .. } => MenuError::InvalidPayload {
                kind: "set_label".to_string(),
                reason,
            },
            other => other,
        })?;
        return Ok((clean_id, parsed.label));
    }

    let Some((id, label)) = raw.split_once('\n') else {
        return Err(MenuError::InvalidPayload {
            kind: "set_label".to_string(),
            reason: "expected `id\\n<label>` or JSON object".to_string(),
        });
    };
    let clean_id = validate_parsed_id("set_label", id, false)?;
    validate_menu_label(&clean_id, label).map_err(|err| match err {
        MenuError::InvalidPayload { reason, .. } => MenuError::InvalidPayload {
            kind: "set_label".to_string(),
            reason,
        },
        other => other,
    })?;
    Ok((clean_id, label.to_string()))
}

pub(crate) fn parse_id_payload(kind: &str, raw: &str) -> Result<String, MenuError> {
    check_raw_payload_bounds(kind, raw)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MenuError::EmptyItemId);
    }
    if let Some(decoded) = decode_json_string_payload(trimmed) {
        return validate_parsed_id(kind, &decoded, false);
    }
    if trimmed.starts_with('{') {
        let parsed: IdJsonPayload =
            serde_json::from_str(trimmed).map_err(|err| MenuError::InvalidPayload {
                kind: kind.to_string(),
                reason: err.to_string(),
            })?;
        return validate_parsed_id(kind, &parsed.id, false);
    }
    if raw.contains('\n') || raw.contains('\r') {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: "item id must not contain newlines".to_string(),
        });
    }
    validate_parsed_id(kind, trimmed, false)
}
