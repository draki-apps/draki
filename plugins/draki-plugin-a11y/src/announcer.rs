use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::error::A11yError;
use crate::tree::A11yLivePoliteness;

/// Default bounded capacity for live-region announcement history.
pub const DEFAULT_MAX_ANNOUNCEMENTS: usize = 64;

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
    pub fn new(max_entries: usize) -> Self {
        assert!(
            max_entries > 0,
            "live region announcer max_entries must be greater than 0"
        );
        Self {
            history: VecDeque::with_capacity(max_entries),
            max_entries,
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
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(A11yError::EmptyAnnouncement);
        }

        let record = AnnouncementRecord {
            sequence: self.next_sequence,
            message: trimmed.to_string(),
            politeness,
        };
        self.next_sequence += 1;

        if self.history.len() == self.max_entries {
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
