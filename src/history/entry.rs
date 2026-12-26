use crate::{Agent, LineErrorKind};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub session_id: Option<String>,
    pub text: Option<String>,
    pub at: Option<Timestamp>,
    /// Native integer timestamp: milliseconds for Claude, seconds for Codex.
    /// Retained even when outside the representable datetime range.
    pub timestamp: Option<i64>,
    pub project: Option<String>,
    pub invalid_fields: Vec<String>,
}
pub fn history_entry(agent: Agent, v: &Value, strict: bool) -> Result<HistoryEntry, LineErrorKind> {
    history_entry_inner(agent, HistoryValue::Borrowed(v), strict)
}

pub(super) fn history_entry_owned(
    agent: Agent,
    v: Value,
    strict: bool,
) -> Result<HistoryEntry, LineErrorKind> {
    history_entry_inner(agent, HistoryValue::Owned(v), strict)
}

enum HistoryValue<'a> {
    Borrowed(&'a Value),
    Owned(Value),
}

impl HistoryValue<'_> {
    fn value(&self) -> &Value {
        match self {
            Self::Borrowed(v) => v,
            Self::Owned(v) => v,
        }
    }

    fn string_field(&mut self, key: &str) -> Result<Option<String>, ()> {
        match self {
            Self::Borrowed(v) => match v.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                _ => Err(()),
            },
            Self::Owned(v) => match v.as_object_mut().and_then(|map| map.get_mut(key)) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(std::mem::take(s))),
                _ => Err(()),
            },
        }
    }
}

fn history_entry_inner(
    agent: Agent,
    mut v: HistoryValue<'_>,
    strict: bool,
) -> Result<HistoryEntry, LineErrorKind> {
    let mut invalid_fields: Vec<String> = Vec::new();
    if !v.value().is_object() {
        invalid_fields.push("record".into());
    }
    let (id_key, text_key, time_key) = match agent {
        Agent::ClaudeCode => ("sessionId", "display", "timestamp"),
        Agent::Codex => ("session_id", "text", "ts"),
        _ => {
            return Err(LineErrorKind::InvalidField(
                "unsupported history format".into(),
            ));
        }
    };
    let mut field = |key: &str| match v.string_field(key) {
        Ok(value) => value,
        Err(()) => {
            invalid_fields.push(key.into());
            None
        }
    };
    let session_id = field(id_key);
    let text = field(text_key);
    let project = field("project");
    let at = match v.value().get(time_key) {
        None | Some(Value::Null) => None,
        Some(t) => {
            let at = t.as_i64().and_then(|n| match agent {
                Agent::ClaudeCode => Timestamp::from_millisecond(n).ok(),
                Agent::Codex => Timestamp::from_second(n).ok(),
                _ => None,
            });
            if at.is_none() {
                invalid_fields.push(time_key.into());
            }
            at
        }
    };
    if strict && let Some(key) = invalid_fields.first() {
        return Err(LineErrorKind::InvalidField(key.clone()));
    }
    Ok(HistoryEntry {
        session_id,
        text,
        at,
        timestamp: v.value().get(time_key).and_then(Value::as_i64),
        project,
        invalid_fields,
    })
}
