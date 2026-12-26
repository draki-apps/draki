//! Command payload decoders supporting both JSON and Draki's newline-delimited `pluginEffect` wire format.

use serde::Deserialize;

use crate::error::VirtualError;
use crate::options::{ScrollAlignment, ScrollBehavior, ScrollToOptions};

pub(crate) fn validate_id(raw: String) -> Result<String, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(VirtualError::EmptyId);
    }
    if trimmed.len() != raw.len()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(VirtualError::InvalidPayload {
            command: "id".to_string(),
            message: format!(
                "virtualizer id `{raw}` must contain only ASCII letters, digits, `_`, or `-`"
            ),
        });
    }
    Ok(trimmed.to_string())
}

pub(crate) enum VirtualCommand {
    ScrollToIndex {
        id: String,
        index: usize,
        options: ScrollToOptions,
    },
    ScrollToOffset {
        id: String,
        offset: f32,
        options: ScrollToOptions,
    },
    SetOffset {
        id: String,
        offset: f32,
        is_scrolling: Option<bool>,
    },
    SetViewport {
        id: String,
        size: f32,
    },
    SetCount {
        id: String,
        count: usize,
    },
    MeasureItem {
        id: String,
        index: usize,
        size: f32,
    },
    ResetMeasurements {
        id: String,
    },
}

/// Decodes a `virtual` plugin command if `kind` is a known inbound command; returns `None` for
/// outbound events (`range_changed`, `scroll_requested`, `item_measured`, `error`).
pub(crate) fn parse_command(kind: &str, raw: &str) -> Option<Result<VirtualCommand, VirtualError>> {
    match kind {
        "scroll_to_index" => Some(parse_scroll_to_index(raw)),
        "scroll_to_offset" => Some(parse_scroll_to_offset(raw)),
        "set_offset" => Some(parse_set_offset(raw)),
        "set_viewport" => Some(parse_set_viewport(raw)),
        "set_count" => Some(parse_set_count(raw)),
        "measure_item" => Some(parse_measure_item(raw)),
        "reset_measurements" => Some(parse_reset_measurements(raw)),
        _ => None,
    }
}

fn invalid_payload(command: &str, message: impl Into<String>) -> VirtualError {
    VirtualError::InvalidPayload {
        command: command.to_string(),
        message: message.into(),
    }
}

fn split_newline_fields<'a>(
    command: &str,
    raw: &'a str,
    min: usize,
    max: usize,
    usage: &str,
) -> Result<Vec<&'a str>, VirtualError> {
    let parts: Vec<&str> = raw.trim().lines().collect();
    if parts.len() < min || parts.len() > max {
        return Err(invalid_payload(
            command,
            format!("expected JSON or `{usage}`"),
        ));
    }
    Ok(parts)
}

fn parse_finite_f32(command: &str, field: &str, raw: &str) -> Result<f32, VirtualError> {
    let val = raw
        .trim()
        .parse::<f32>()
        .map_err(|err| invalid_payload(command, format!("invalid {field}: {err}")))?;
    if !val.is_finite() {
        return Err(invalid_payload(
            command,
            format!("invalid {field}: `{raw}` must be finite"),
        ));
    }
    Ok(val)
}

fn parse_optional_scroll_options(
    command: &str,
    align_part: Option<&str>,
    behavior_part: Option<&str>,
    default_align: ScrollAlignment,
) -> Result<ScrollToOptions, VirtualError> {
    let align = match align_part {
        Some(raw) if !raw.trim().is_empty() => ScrollAlignment::parse(raw)
            .ok_or_else(|| invalid_payload(command, format!("invalid align `{raw}`")))?,
        _ => default_align,
    };
    let behavior = match behavior_part {
        Some(raw) if !raw.trim().is_empty() => ScrollBehavior::parse(raw)
            .ok_or_else(|| invalid_payload(command, format!("invalid behavior `{raw}`")))?,
        _ => ScrollBehavior::Auto,
    };
    Ok(ScrollToOptions::new(align, behavior))
}

const fn default_start_alignment() -> ScrollAlignment {
    ScrollAlignment::Start
}

#[derive(Deserialize)]
struct ScrollToIndexJson {
    id: String,
    index: usize,
    #[serde(default)]
    align: ScrollAlignment,
    #[serde(default)]
    behavior: ScrollBehavior,
}

fn parse_scroll_to_index(raw: &str) -> Result<VirtualCommand, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: ScrollToIndexJson = serde_json::from_str(trimmed)
            .map_err(|err| invalid_payload("scroll_to_index", err.to_string()))?;
        return Ok(VirtualCommand::ScrollToIndex {
            id: validate_id(parsed.id)?,
            index: parsed.index,
            options: ScrollToOptions::new(parsed.align, parsed.behavior),
        });
    }

    let parts = split_newline_fields(
        "scroll_to_index",
        raw,
        2,
        4,
        "id\\nindex[\\nalign[\\nbehavior]]",
    )?;
    let id = validate_id(parts[0].to_string())?;
    let index = parts[1]
        .trim()
        .parse::<usize>()
        .map_err(|err| invalid_payload("scroll_to_index", format!("invalid index: {err}")))?;
    let options = parse_optional_scroll_options(
        "scroll_to_index",
        parts.get(2).copied(),
        parts.get(3).copied(),
        ScrollAlignment::Auto,
    )?;
    Ok(VirtualCommand::ScrollToIndex { id, index, options })
}

#[derive(Deserialize)]
struct ScrollToOffsetJson {
    id: String,
    offset: f32,
    #[serde(default = "default_start_alignment")]
    align: ScrollAlignment,
    #[serde(default)]
    behavior: ScrollBehavior,
}

fn parse_scroll_to_offset(raw: &str) -> Result<VirtualCommand, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: ScrollToOffsetJson = serde_json::from_str(trimmed)
            .map_err(|err| invalid_payload("scroll_to_offset", err.to_string()))?;
        if !parsed.offset.is_finite() {
            return Err(invalid_payload("scroll_to_offset", "offset must be finite"));
        }
        return Ok(VirtualCommand::ScrollToOffset {
            id: validate_id(parsed.id)?,
            offset: parsed.offset,
            options: ScrollToOptions::new(parsed.align, parsed.behavior),
        });
    }

    let parts = split_newline_fields(
        "scroll_to_offset",
        raw,
        2,
        4,
        "id\\noffset[\\nalign[\\nbehavior]]",
    )?;
    let id = validate_id(parts[0].to_string())?;
    let offset = parse_finite_f32("scroll_to_offset", "offset", parts[1])?;
    let options = parse_optional_scroll_options(
        "scroll_to_offset",
        parts.get(2).copied(),
        parts.get(3).copied(),
        ScrollAlignment::Start,
    )?;
    Ok(VirtualCommand::ScrollToOffset {
        id,
        offset,
        options,
    })
}

#[derive(Deserialize)]
struct SetOffsetJson {
    id: String,
    offset: f32,
    #[serde(default)]
    is_scrolling: Option<bool>,
}

fn parse_set_offset(raw: &str) -> Result<VirtualCommand, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: SetOffsetJson = serde_json::from_str(trimmed)
            .map_err(|err| invalid_payload("set_offset", err.to_string()))?;
        return Ok(VirtualCommand::SetOffset {
            id: validate_id(parsed.id)?,
            offset: parsed.offset,
            is_scrolling: parsed.is_scrolling,
        });
    }

    let parts = split_newline_fields("set_offset", raw, 2, 3, "id\\noffset[\\nis_scrolling]")?;
    let id = validate_id(parts[0].to_string())?;
    let offset = parts[1]
        .trim()
        .parse::<f32>()
        .map_err(|err| invalid_payload("set_offset", format!("invalid offset: {err}")))?;
    let is_scrolling = match parts.get(2).copied() {
        Some(raw_flag) if !raw_flag.trim().is_empty() => Some(
            raw_flag
                .trim()
                .parse::<bool>()
                .map_err(|err| invalid_payload("set_offset", format!("invalid bool: {err}")))?,
        ),
        _ => None,
    };
    Ok(VirtualCommand::SetOffset {
        id,
        offset,
        is_scrolling,
    })
}

#[derive(Deserialize)]
struct SetViewportJson {
    id: String,
    #[serde(alias = "viewport_size")]
    size: f32,
}

fn parse_set_viewport(raw: &str) -> Result<VirtualCommand, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: SetViewportJson = serde_json::from_str(trimmed)
            .map_err(|err| invalid_payload("set_viewport", err.to_string()))?;
        return Ok(VirtualCommand::SetViewport {
            id: validate_id(parsed.id)?,
            size: parsed.size,
        });
    }

    let parts = split_newline_fields("set_viewport", raw, 2, 2, "id\\nsize")?;
    let id = validate_id(parts[0].to_string())?;
    let size = parts[1]
        .trim()
        .parse::<f32>()
        .map_err(|err| invalid_payload("set_viewport", format!("invalid size: {err}")))?;
    Ok(VirtualCommand::SetViewport { id, size })
}

#[derive(Deserialize)]
struct SetCountJson {
    id: String,
    count: usize,
}

fn parse_set_count(raw: &str) -> Result<VirtualCommand, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: SetCountJson = serde_json::from_str(trimmed)
            .map_err(|err| invalid_payload("set_count", err.to_string()))?;
        return Ok(VirtualCommand::SetCount {
            id: validate_id(parsed.id)?,
            count: parsed.count,
        });
    }

    let parts = split_newline_fields("set_count", raw, 2, 2, "id\\ncount")?;
    let id = validate_id(parts[0].to_string())?;
    let count = parts[1]
        .trim()
        .parse::<usize>()
        .map_err(|err| invalid_payload("set_count", format!("invalid count: {err}")))?;
    Ok(VirtualCommand::SetCount { id, count })
}

#[derive(Deserialize)]
struct MeasureItemJson {
    id: String,
    index: usize,
    size: f32,
}

fn parse_measure_item(raw: &str) -> Result<VirtualCommand, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        let parsed: MeasureItemJson = serde_json::from_str(trimmed)
            .map_err(|err| invalid_payload("measure_item", err.to_string()))?;
        return Ok(VirtualCommand::MeasureItem {
            id: validate_id(parsed.id)?,
            index: parsed.index,
            size: parsed.size,
        });
    }

    let parts = split_newline_fields("measure_item", raw, 3, 3, "id\\nindex\\nsize")?;
    let id = validate_id(parts[0].to_string())?;
    let index = parts[1]
        .trim()
        .parse::<usize>()
        .map_err(|err| invalid_payload("measure_item", format!("invalid index: {err}")))?;
    let size = parts[2]
        .trim()
        .parse::<f32>()
        .map_err(|err| invalid_payload("measure_item", format!("invalid size: {err}")))?;
    Ok(VirtualCommand::MeasureItem { id, index, size })
}

#[derive(Deserialize)]
struct ResetMeasurementsJson {
    id: String,
}

fn parse_reset_measurements(raw: &str) -> Result<VirtualCommand, VirtualError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(VirtualError::EmptyId);
    }
    if trimmed.starts_with('{') {
        let parsed: ResetMeasurementsJson = serde_json::from_str(trimmed)
            .map_err(|err| invalid_payload("reset_measurements", err.to_string()))?;
        return Ok(VirtualCommand::ResetMeasurements {
            id: validate_id(parsed.id)?,
        });
    }
    let parts = split_newline_fields("reset_measurements", raw, 1, 1, "id")?;
    Ok(VirtualCommand::ResetMeasurements {
        id: validate_id(parts[0].to_string())?,
    })
}
