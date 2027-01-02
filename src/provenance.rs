//! Additive, raw-evidence provenance for message consumers.
use crate::Agent;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Explicit native message provenance, separate from role and visibility.
/// An unmarked message (including explicit false) is not proof of human authorship.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MessageProvenance {
    #[default]
    Unspecified,
    /// The top-level boolean `isCompactSummary` on a Claude user record.
    /// The value records the native flag, not a guess from message text.
    ClaudeCompactSummaryFlag(bool),
}

impl MessageProvenance {
    /// True only for explicitly marked Claude compaction summaries.
    pub fn is_compact_summary(self) -> bool {
        matches!(self, Self::ClaudeCompactSummaryFlag(true))
    }
}

/// Pair a legacy typed event or projection with explicit message provenance.
/// All original event fields, including role, meta, sidechain and location,
/// remain unchanged. Non-message events always have unspecified provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WithMessageProvenance<T> {
    pub item: T,
    pub message_provenance: MessageProvenance,
}

impl<T> WithMessageProvenance<T> {
    /// Convenience predicate for retaining/excluding explicitly marked summaries.
    pub fn is_compact_summary(&self) -> bool {
        self.message_provenance.is_compact_summary()
    }
}

pub(crate) fn classify(agent: Agent, value: &Value) -> MessageProvenance {
    if agent == Agent::ClaudeCode
        && value.get("type").and_then(Value::as_str) == Some("user")
        && let Some(flag) = value.get("isCompactSummary").and_then(Value::as_bool)
    {
        return MessageProvenance::ClaudeCompactSummaryFlag(flag);
    }
    MessageProvenance::Unspecified
}
