use crate::{Agent, CodexUsageMode, Event, EventKinds, LineErrorKind, TokenCounts};
use jiff::Timestamp;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeMap;

/// Serde's derived structs also accept positional arrays. Native envelopes and
/// counters require JSON objects, just like the canonical Value decoder.
pub(crate) struct Object<T>(pub T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }
        deserializer.deserialize_map(Visitor(std::marker::PhantomData))
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    pub model: Option<String>,
    pub session_id: Option<String>,
    pub previous: Option<TokenCounts>,
    pub broken_usage: bool,
    pub sidechain: bool,
    pub codex_content: crate::CodexContentMode,
    pub codex_paginated: bool,
}
impl State {
    /// Only a transition between known session IDs invalidates an inherited model.
    /// Call before applying any explicit model on the new record.
    pub fn replace_session_id(&mut self, id: Option<String>) {
        if let (Some(previous), Some(next)) = (&self.session_id, &id)
            && previous != next
        {
            self.model = None;
        }
        self.session_id = id;
    }

    pub fn codex_completed(&self) -> bool {
        match self.codex_content {
            crate::CodexContentMode::Auto => self.codex_paginated,
            crate::CodexContentMode::ResponseItems => false,
            crate::CodexContentMode::CompletedItems => true,
        }
    }
}
#[derive(Default)]
pub(crate) struct Parsed {
    pub accounting: crate::AccountingPolicy,
    pub timestamp_text: Option<String>,
    pub record_id: Option<String>,
    pub record_type: Option<String>,
    pub events: Vec<(usize, Event)>,
    pub include: EventKinds,
    pub unknown: Vec<String>,
    pub ignored: Vec<String>,
    pub at: Option<Timestamp>,
    pub message_id: Option<String>,
}
impl Parsed {
    pub fn wants(&self, kind: EventKinds) -> bool {
        self.include.contains(kind)
    }
    pub fn emit(&mut self, slot: usize, event: Event) {
        if self.include.includes(&event) {
            if self.events.capacity() == 0 {
                self.events.reserve_exact(1);
            }
            self.events.push((slot, event));
        }
    }
}
pub(crate) fn flag(v: Option<&Value>, key: &'static str) -> Result<bool, LineErrorKind> {
    match v {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(LineErrorKind::InvalidField(key.into())),
    }
}
pub(crate) fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}
pub(crate) fn required<'a>(v: &'a Value, key: &'static str) -> Result<&'a str, LineErrorKind> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or(LineErrorKind::MissingField(key))
}
pub(crate) fn timestamp_value(v: &Value) -> Option<&Value> {
    v.get("timestamp")
        .or_else(|| v.get("created_at"))
        .or_else(|| v.get("createdAt"))
        .or_else(|| v.pointer("/payload/timestamp"))
        .or_else(|| v.pointer("/data/message/timestamp"))
}
pub(crate) fn timestamp(v: &Value) -> Result<Option<Timestamp>, LineErrorKind> {
    let t = timestamp_value(v);
    let Some(t) = t.filter(|t| !t.is_null()) else {
        return Ok(None);
    };
    timestamp_parts(t.as_i64(), t.as_str())
        .map(Some)
        .ok_or(LineErrorKind::InvalidField("timestamp".into()))
}

/// Shared conversion for Value and borrowed statistical headers.
pub(crate) fn timestamp_parts(integer: Option<i64>, text: Option<&str>) -> Option<Timestamp> {
    integer
        .or_else(|| text?.trim().parse().ok())
        .and_then(|s| Timestamp::from_second(s).ok())
        .or_else(|| text?.trim().parse::<Timestamp>().ok())
}
pub(crate) fn text(v: &Value, parsed: &mut Parsed) -> Result<String, LineErrorKind> {
    text_projection(v, parsed, None).map(|(text, _)| text)
}
pub(crate) fn text_projection(
    v: &Value,
    parsed: &mut Parsed,
    role: Option<crate::Role>,
) -> Result<(String, Vec<std::ops::Range<usize>>), LineErrorKind> {
    if let Some(s) = v.as_str() {
        let segments = if role.is_some() {
            std::iter::once(0..s.len()).collect()
        } else {
            Vec::new()
        };
        return Ok((s.to_owned(), segments));
    }
    let blocks = v
        .as_array()
        .ok_or(LineErrorKind::InvalidField("content".into()))?;
    let mut parts = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        match required(b, "type")? {
            kind @ ("text" | "input_text" | "output_text") => {
                // The final join owns the assembled message; keep native text borrowed.
                parts.push(required(b, "text")?);
                if role.is_some()
                    && b.as_object().is_some_and(|fields| {
                        fields
                            .keys()
                            .any(|key| !matches!(key.as_str(), "type" | "text"))
                    })
                {
                    crate::adapters::native_content(role, kind, b, 3 + i, parsed);
                }
            }
            "tool_use" | "tool_result" | "server_tool_use" => {}
            // Anthropic server tool results, projected by the tool parser.
            kind if kind.ends_with("_tool_result") => {}
            kind @ ("thinking" | "redacted_thinking" | "reasoning" | "image" | "input_image"
            | "output_image" | "document" | "tool_reference" | "input_audio"
            | "output_audio" | "audio" | "video" | "file" | "fallback") => {
                if role.is_some() {
                    crate::adapters::native_content(role, kind, b, 3 + i, parsed);
                }
            }
            other => parsed.unknown.push(format!("content:{other}")),
        }
    }
    // The role-less tool-output path only consumes the text. Message
    // projections retain byte ranges, exactly one per selected text part.
    let mut segments = Vec::new();
    if role.is_some() {
        segments.reserve_exact(parts.len());
        let mut offset = 0;
        for part in &parts {
            segments.push(offset..offset + part.len());
            offset += part.len() + 1;
        }
    }
    Ok((parts.join("\n"), segments))
}
pub(crate) fn parse(
    agent: Agent,
    v: &Value,
    state: &mut State,
    mode: CodexUsageMode,
    include: EventKinds,
    accounting: crate::AccountingPolicy,
) -> Result<Parsed, LineErrorKind> {
    if include.contains(EventKinds::USAGE) {
        crate::usage_fields::validate(agent, v)?;
    }
    let mut candidate = state.clone();
    let mut parsed = Parsed {
        at: if agent == Agent::WorkBuddy
            || (agent == Agent::CodeBuddy && v.get("timestamp").is_some_and(Value::is_number))
            || (agent == Agent::Qoder && v.get("timestamp").is_some_and(Value::is_number))
        {
            crate::adapters::millis(v.get("timestamp"))?
        } else if agent == Agent::KimiCli && v.get("timestamp").is_some_and(Value::is_f64) {
            crate::adapters::seconds(v.get("timestamp"))?
        } else {
            timestamp(v)?
        },
        timestamp_text: timestamp_value(v)
            .and_then(Value::as_str)
            .map(str::to_owned),
        record_id: string(v, "uuid"),
        record_type: string(v, "type"),
        accounting,
        include,
        ..Parsed::default()
    };
    let result = match agent {
        Agent::ClaudeCode => crate::claude::parse(v, &mut candidate, &mut parsed),
        Agent::Codex => crate::codex::parse(v, &mut candidate, &mut parsed, mode),
        _ => crate::adapters::parse(agent, v, &mut candidate, &mut parsed),
    };
    if let Err(kind) = result {
        if matches!(
            kind,
            LineErrorKind::CounterRegression | LineErrorKind::LostUsageBaseline
        ) {
            // Valid cumulative sample restores the baseline but emits no guessed usage.
            *state = candidate;
        }
        return Err(kind);
    }
    *state = candidate;
    parsed.events.sort_by_key(|(slot, _)| *slot);
    Ok(parsed)
}
pub(crate) fn tally(map: &mut BTreeMap<String, u64>, key: &str) {
    if let Some(count) = map.get_mut(key) {
        *count = count.saturating_add(1);
        return;
    }
    // Avoid retaining arbitrarily many or arbitrarily long attacker-controlled labels.
    let bounded = if key.len() > 96 {
        key.char_indices()
            .nth(96)
            .map_or(key, |(end, _)| &key[..end])
    } else {
        key
    };
    if bounded.len() != key.len()
        && let Some(count) = map.get_mut(bounded)
    {
        *count = count.saturating_add(1);
        return;
    }
    // We already looked up the exact key and any shorter prefix. At capacity,
    // increment the overflow bucket without allocating a discarded label.
    let key = if map.len() >= 128 {
        if let Some(count) = map.get_mut("<other>") {
            *count = count.saturating_add(1);
            return;
        }
        "<other>"
    } else {
        bounded
    };
    let count = map.entry(key.to_owned()).or_default();
    *count = count.saturating_add(1);
}

#[cfg(test)]
mod text_range_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_only_projection_does_not_allocate_discarded_ranges() {
        let parts: Vec<_> = (0..1025)
            .map(|i| ["", "a", "界🙂", "line\ninside"][i % 4])
            .collect();
        let blocks: Vec<_> = parts
            .iter()
            .flat_map(|part| {
                [
                    json!({"type":"text","text":part}),
                    json!({"type":"thinking","thinking":"fixture"}),
                ]
            })
            .collect();
        let mut capacities = Vec::new();
        for (content, expected) in [
            (json!("界🙂"), "界🙂".to_owned()),
            (json!(blocks), parts.join("\n")),
        ] {
            let mut parsed = Parsed::default();
            let (body, ranges) = text_projection(&content, &mut parsed, None).unwrap();
            assert_eq!(body, expected);
            capacities.push(ranges.capacity());
            assert!(parsed.events.is_empty());
            assert!(parsed.unknown.is_empty());
        }
        eprintln!("text-only discarded range capacity: {capacities:?}");
        assert_eq!(capacities, [0, 0]);
    }

    #[test]
    fn message_projection_retains_exact_utf8_ranges() {
        for (content, parts) in [
            (json!(""), vec![""]),
            (json!("界🙂"), vec!["界🙂"]),
            (json!([]), vec![]),
            (
                json!([
                    {"type":"text","text":""},
                    {"type":"thinking","thinking":"fixture"},
                    {"type":"input_text","text":"界"},
                    {"type":"output_text","text":"🙂"},
                    {"type":"text","text":"line\ninside"},
                    {"type":"text","text":""},
                ]),
                vec!["", "界", "🙂", "line\ninside", ""],
            ),
        ] {
            let mut parsed = Parsed::default();
            let (body, ranges) =
                text_projection(&content, &mut parsed, Some(crate::Role::User)).unwrap();
            assert_eq!(body, parts.join("\n"));
            assert_eq!(ranges.len(), parts.len());
            let mut offset = 0;
            for (range, part) in ranges.into_iter().zip(parts) {
                assert_eq!(range, offset..offset + part.len());
                assert_eq!(&body[range], part);
                offset += part.len() + 1;
            }
        }
    }
}
