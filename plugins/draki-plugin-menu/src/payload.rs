use draki_runtime::{json_escape_string, parse_plugin_result_payload};
use serde::Deserialize;

use crate::MenuError;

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
        let clean_id = parsed.id.trim();
        if clean_id.is_empty() {
            return Err(MenuError::EmptyMenuId);
        }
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
        return Ok((clean_id.to_string(), pos));
    }

    let lines: Vec<&str> = raw.split('\n').collect();
    match lines.as_slice() {
        [id] => {
            let clean = id.trim();
            if clean.is_empty() {
                return Err(MenuError::EmptyMenuId);
            }
            Ok((clean.to_string(), None))
        }
        [id, x_raw, y_raw] => {
            let clean = id.trim();
            if clean.is_empty() {
                return Err(MenuError::EmptyMenuId);
            }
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
            Ok((clean.to_string(), Some((x, y))))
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
        let clean_id = id.trim();
        if clean_id.is_empty() {
            return Err(MenuError::EmptyItemId);
        }
        return Ok((clean_id.to_string(), flag));
    }

    let Some((id, flag_raw)) = raw.split_once('\n') else {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: format!("expected `id\\n<{field}>` or JSON object"),
        });
    };
    let clean_id = id.trim();
    if clean_id.is_empty() {
        return Err(MenuError::EmptyItemId);
    }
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
    Ok((clean_id.to_string(), flag))
}

pub(crate) fn parse_label_payload(raw: &str) -> Result<(String, String), MenuError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: SetLabelJsonPayload =
            serde_json::from_str(trimmed).map_err(|err| MenuError::InvalidPayload {
                kind: "set_label".to_string(),
                reason: err.to_string(),
            })?;
        let clean_id = parsed.id.trim();
        if clean_id.is_empty() {
            return Err(MenuError::EmptyItemId);
        }
        return Ok((clean_id.to_string(), parsed.label));
    }

    let Some((id, label)) = raw.split_once('\n') else {
        return Err(MenuError::InvalidPayload {
            kind: "set_label".to_string(),
            reason: "expected `id\\n<label>` or JSON object".to_string(),
        });
    };
    let clean_id = id.trim();
    if clean_id.is_empty() {
        return Err(MenuError::EmptyItemId);
    }
    Ok((clean_id.to_string(), label.to_string()))
}

pub(crate) fn parse_id_payload(kind: &str, raw: &str) -> Result<String, MenuError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MenuError::EmptyItemId);
    }
    if let Some(decoded) = decode_json_string_payload(trimmed) {
        let clean_id = decoded.trim();
        if clean_id.is_empty() {
            return Err(MenuError::EmptyItemId);
        }
        return Ok(clean_id.to_string());
    }
    if trimmed.starts_with('{') {
        let parsed: IdJsonPayload =
            serde_json::from_str(trimmed).map_err(|err| MenuError::InvalidPayload {
                kind: kind.to_string(),
                reason: err.to_string(),
            })?;
        let clean_id = parsed.id.trim();
        if clean_id.is_empty() {
            return Err(MenuError::EmptyItemId);
        }
        return Ok(clean_id.to_string());
    }
    if raw.contains('\n') || raw.contains('\r') {
        return Err(MenuError::InvalidPayload {
            kind: kind.to_string(),
            reason: "item id must not contain newlines".to_string(),
        });
    }
    Ok(trimmed.to_string())
}
