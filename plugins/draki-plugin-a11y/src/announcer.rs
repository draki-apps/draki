use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::error::A11yError;
use crate::tree::A11yLivePoliteness;

/// Default bounded capacity for live-region announcement history.
pub const DEFAULT_MAX_ANNOUNCEMENTS: usize = 64;

/// Hard upper bound on configurable live-region announcement queue capacity.
pub const MAX_ANNOUNCEMENTS_CAPACITY: usize = 4096;

/// Maximum permitted byte length for a single live-region announcement message.
pub const MAX_ANNOUNCEMENT_BYTES: usize = 4096;

#[inline]
pub(crate) const fn is_bidi_override(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Validates and sanitizes a live-region announcement string.
///
/// Rejects embedded NUL bytes and oversized payloads, normalizes line breaks and tabs to single
/// ASCII spaces, strips remaining C0/C1 control characters and Unicode bidi overrides, trims
/// outer whitespace, and rejects empty messages.
pub fn sanitize_a11y_announcement(raw: &str) -> Result<String, A11yError> {
    if raw.contains('\0') {
        return Err(A11yError::InvalidPayload(
            "live region announcement must not contain NUL bytes".to_string(),
        ));
    }
    if raw.len() > MAX_ANNOUNCEMENT_BYTES {
        return Err(A11yError::InvalidPayload(format!(
            "live region announcement exceeds maximum length ({} > {MAX_ANNOUNCEMENT_BYTES} bytes)",
            raw.len()
        )));
    }

    let mut cleaned = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                cleaned.push(' ');
            }
            '\n' | '\t' | '\u{2028}' | '\u{2029}' => cleaned.push(' '),
            c if c.is_control() || is_bidi_override(c) => {}
            c => cleaned.push(c),
        }
    }

    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err(A11yError::EmptyAnnouncement);
    }
    Ok(trimmed.to_string())
}

/// Recorded live-region announcement delivered to assistive technologies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnouncementRecord {
    pub sequence: u64,
    pub message: String,
    pub politeness: A11yLivePoliteness,
}

/// Bounded live-region announcer preventing unbounded memory growth from frequent updates.
#[derive(Debug, Clone)]
pub struct LiveRegionAnnouncer {
    history: VecDeque<AnnouncementRecord>,
    max_entries: usize,
    next_sequence: u64,
}

impl LiveRegionAnnouncer {
    /// Creates a bounded announcer, clamping `max_entries` into `1..=MAX_ANNOUNCEMENTS_CAPACITY`.
    pub fn new(max_entries: usize) -> Self {
        let clamped = max_entries.clamp(1, MAX_ANNOUNCEMENTS_CAPACITY);
        Self {
            history: VecDeque::with_capacity(clamped.min(DEFAULT_MAX_ANNOUNCEMENTS)),
            max_entries: clamped,
            next_sequence: 1,
        }
    }

    pub fn announce(
        &mut self,
        message: impl Into<String>,
        politeness: A11yLivePoliteness,
    ) -> Result<AnnouncementRecord, A11yError> {
        if politeness == A11yLivePoliteness::Off {
            return Err(A11yError::AnnouncementPolitenessOff);
        }
        let raw = message.into();
        let sanitized = sanitize_a11y_announcement(&raw)?;

        let record = AnnouncementRecord {
            sequence: self.next_sequence,
            message: sanitized,
            politeness,
        };
        self.next_sequence = self.next_sequence.saturating_add(1);

        while self.history.len() >= self.max_entries {
            self.history.pop_front();
        }
        self.history.push_back(record.clone());
        Ok(record)
    }

    pub fn history(&self) -> &VecDeque<AnnouncementRecord> {
        &self.history
    }

    pub fn latest(&self) -> Option<&AnnouncementRecord> {
        self.history.back()
    }

    pub fn capacity(&self) -> usize {
        self.max_entries
    }

    pub fn clear(&mut self) {
        self.history.clear();
    }
}

impl Default for LiveRegionAnnouncer {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_ANNOUNCEMENTS)
    }
}

/// Host accessibility preferences observed by Draki UI components and motion systems.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct A11yPreferences {
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub screen_reader_active: bool,
}
