//! Projection of current OpenCode assistant records, isolated from v1/ZCode.
use super::*;
use crate::adapters::{call, counter};
use crate::parser::{required, string, tally};
use std::collections::HashMap;

struct Context<'a> {
    key: &'a str,
    at: Timestamp,
    opts: &'a ReadOptions,
    state: &'a State,
}
impl Context<'_> {
    fn parsed(&self) -> Parsed {
        Parsed {
            include: self.opts.include,
            at: Some(self.at),
            message_id: Some(self.key.into()),
            ..Default::default()
        }
    }
    fn emit(&self, p: Parsed, sources: Vec<ImportSource>, out: &mut SessionImport) {
        append(p, self.state, sources, out);
    }
    fn sources(&self, part: Option<&parts::Part>) -> Vec<ImportSource> {
        let mut sources = vec![source("session_message", self.key)];
        if let Some(part) = part {
            sources.push(part.source(self.key));
        }
        sources
    }
}

pub(super) fn wants_parts(opts: &ReadOptions) -> bool {
    [
        EventKinds::MESSAGE,
        EventKinds::CONTENT,
        EventKinds::TOOL_CALL,
        EventKinds::TOOL_RESULT,
    ]
    .into_iter()
    .any(|kind| opts.include.contains(kind))
}

pub(super) fn project(
    row: &rusqlite::Row<'_>,
    key: &str,
    seq: i64,
    split: &parts::PartRows,
    opts: &ReadOptions,
    state: &State,
    out: &mut SessionImport,
) -> Result<(), ImportError> {
    let selected_parts = wants_parts(opts);
    if !selected_parts && !opts.include.contains(EventKinds::USAGE) {
        tally(
            &mut out.summary.ignored_types,
            "opencode:assistant:unselected",
        );
        return Ok(());
    }
    let (at, data) = decode(row)?;
    let ctx = Context {
        key,
        at,
        opts,
        state,
    };
    let mut envelope = ctx.parsed();
    if !envelope.wants(EventKinds::CONTENT) {
        envelope
            .ignored
            .push("content:opencode:session_message".into());
    }
    let inline = match data.get("content") {
        None => &[][..],
        Some(Value::Array(a)) => a,
        Some(_) => {
            envelope.unknown.push("opencode:assistant:content".into());
            &[]
        }
    };
    // Both representations may coexist during migration. Only exact equality
    // proves that they describe the same ordered parts. Do not concatenate.
    let present = split.present;
    let split = &split.rows;
    let dual = !inline.is_empty() && present;
    let conflict = selected_parts
        && dual
        && (inline.len() != split.len()
            || inline
                .iter()
                .zip(split)
                .any(|(a, b)| a != &b.data || !b.valid));
    if conflict {
        envelope
            .unknown
            .push("opencode:assistant:conflicting_content".into());
    }
    if inline.is_empty() && !present {
        envelope.unknown.push("opencode:assistant".into());
    }
    if envelope.wants(EventKinds::USAGE) {
        project_usage(&data, key, &mut envelope)?;
    }
    // Keep the native envelope, including failed-step details and timestamps.
    if envelope.wants(EventKinds::CONTENT) {
        envelope.emit(
            1,
            Event::Content(Content {
                role: Some(Role::Assistant),
                kind: "opencode:session_message".into(),
                data: json!({"type":"assistant","seq":seq,"data":data}),
            }),
        );
    }
    ctx.emit(envelope, ctx.sources(None), out);

    if !selected_parts {
        return Ok(());
    }
    if !split.is_empty() && (!dual || conflict) {
        for part in split {
            let mut p = ctx.parsed();
            if p.wants(EventKinds::CONTENT) {
                p.emit(
                    0,
                    Event::Content(Content {
                        role: Some(Role::Assistant),
                        kind: "opencode:session_part".into(),
                        data: json!({"ordinal":part.ordinal,"data":part.data}),
                    }),
                );
            }
            ctx.emit(p, ctx.sources(Some(part)), out);
        }
    }
    if conflict {
        return Ok(());
    }
    // The projector needs repeated borrowed traversal, not an owned table
    // of references for each message. Preserve native part order/filtering.
    if split.is_empty() {
        project_blocks(&ctx, inline.iter().map(|v| (v, None)), out)
    } else {
        project_blocks(
            &ctx,
            split.iter().filter(|p| p.valid).map(|p| (&p.data, Some(p))),
            out,
        )
    }
}

fn project_usage(data: &Value, key: &str, p: &mut Parsed) -> Result<(), LineErrorKind> {
    let Some(tokens) = data.get("tokens").filter(|v| !v.is_null()) else {
        return Ok(());
    };
    if !tokens.is_object()
        || tokens
            .get("cache")
            .is_some_and(|v| !v.is_null() && !v.is_object())
    {
        return Err(LineErrorKind::InvalidField("tokens".into()));
    }
    let cache = tokens.get("cache").unwrap_or(&Value::Null);
    let counts = TokenCounts {
        input: counter(tokens, "input")?,
        output: counter(tokens, "output")?,
        reasoning: counter(tokens, "reasoning")?,
        cache_read: counter(cache, "read")?,
        cache_write: counter(cache, "write")?,
        reported_total: counter(tokens, "total")?,
        ..Default::default()
    };
    if counts.is_missing() {
        p.unknown.push("opencode:assistant:empty_tokens".into());
        return Ok(());
    }
    p.emit(
        0,
        Event::Usage(Usage {
            adjustments: Vec::new(),
            dedup_key: Some(key.into()),
            model: data
                .pointer("/model/id")
                .and_then(Value::as_str)
                .map(str::to_owned),
            counts,
            cumulative: None,
            // Same conservative overlap semantics as the existing v1 adapter.
            semantics: TokenSemantics::Unknown,
            basis: UsageBasis::Message,
            // A retried/running step can still carry accounting from an earlier
            // attempt. Keep recorded counters, but don't manufacture a terminal
            // usage marker when the current message hasn't completed.
            stop_reason: data
                .pointer("/time/completed")
                .and_then(Value::as_i64)
                .and_then(|ms| Timestamp::from_millisecond(ms).ok())
                .and_then(|_| string(data, "finish"))
                .filter(|finish| {
                    !finish.is_empty()
                        && (data.get("error").is_none_or(Value::is_null) || finish == "error")
                }),
            endpoint: Endpoint::Unknown,
            inference_geo: None,
        }),
    );
    Ok(())
}

fn project_blocks<'a>(
    ctx: &Context<'_>,
    blocks: impl Iterator<Item = (&'a Value, Option<&'a parts::Part>)> + Clone,
    out: &mut SessionImport,
) -> Result<(), ImportError> {
    let mut text = String::new();
    let mut segments = Vec::new();
    let mut sources = ctx.sources(None);
    let mut message = ctx.parsed();
    for (b, part) in blocks.clone() {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                if message.wants(EventKinds::MESSAGE) {
                    let s = required(b, "text")?;
                    if !segments.is_empty() {
                        text.push('\n');
                    }
                    let start = text.len();
                    text.push_str(s);
                    segments.push(start..text.len());
                    if let Some(part) = part {
                        sources.push(part.source(ctx.key));
                    }
                }
            }
            Some("reasoning") => {} // native content retains this separately
            Some("tool") => {}
            other => tally(
                &mut out.summary.unknown_types,
                &format!("opencode:part:{}", other.unwrap_or("untyped")),
            ),
        }
    }
    if !segments.is_empty() {
        message.emit(
            0,
            Event::Message(Message {
                role: Role::Assistant,
                text,
                text_segments: segments,
                is_meta: false,
                is_sidechain: false,
                parent_id: None,
            }),
        );
    }
    ctx.emit(message, sources, out);
    if !ctx.opts.include.contains(EventKinds::TOOL_CALL)
        && !ctx.opts.include.contains(EventKinds::TOOL_RESULT)
    {
        return Ok(());
    }
    let mut counts = HashMap::new();
    for (b, _) in blocks.clone() {
        if b.get("type").and_then(Value::as_str) == Some("tool")
            && let Some(id) = b.get("id").and_then(Value::as_str)
        {
            *counts.entry(id).or_insert(0_u32) += 1;
        }
    }
    for (b, part) in blocks {
        if b.get("type").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        let mut p = ctx.parsed();
        if let Some(id) = b
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            && counts.get(id) == Some(&1)
        {
            project_tool(b, id, &mut p)?;
        } else {
            p.unknown.push("opencode:tool:ambiguous_id".into());
        }
        // The native message timestamp is the provenance fallback. When the
        // tool itself recorded the event time, use that instead.
        let events = std::mem::take(&mut p.events);
        ctx.emit(p, ctx.sources(part), out);
        for (slot, event) in events {
            let mut projection = ctx.parsed();
            let field = if matches!(event, Event::ToolCall(_)) {
                "/time/created"
            } else {
                "/time/completed"
            };
            if let Some(time) = b
                .pointer(field)
                .and_then(Value::as_i64)
                .and_then(|ms| Timestamp::from_millisecond(ms).ok())
            {
                projection.at = Some(time);
            }
            projection.emit(slot, event);
            ctx.emit(projection, ctx.sources(part), out);
        }
    }
    Ok(())
}

fn project_tool(b: &Value, id: &str, p: &mut Parsed) -> Result<(), LineErrorKind> {
    let state = b
        .get("state")
        .ok_or(LineErrorKind::MissingField("tool.state"))?;
    let status = required(state, "status")?;
    match status {
        "streaming" | "running" | "completed" | "error" => {}
        _ => {
            p.unknown.push(format!("opencode:tool:{status}"));
            return Ok(());
        }
    }
    if p.wants(EventKinds::TOOL_CALL) {
        call(
            Some(id.into()),
            required(b, "name")?,
            state.get("input"),
            0,
            p,
        );
    }
    if p.wants(EventKinds::TOOL_RESULT) && matches!(status, "completed" | "error") {
        let content = state.get("content").filter(|v| !v.is_null());
        let error = state.get("error").filter(|v| !v.is_null());
        let failed = status == "error";
        if !failed && error.is_some() {
            p.unknown.push("opencode:tool:conflicting_result".into());
            return Ok(());
        }
        if content.is_some_and(|v| !v.is_string() && !v.is_array()) {
            p.unknown.push("opencode:tool:invalid_result".into());
            return Ok(());
        }
        if (failed && error.is_none()) || (!failed && content.is_none()) {
            p.unknown.push("opencode:tool:missing_result".into());
        }
        if failed && error.is_none() && content.is_none() || !failed && content.is_none() {
            return Ok(());
        }
        // An error may coexist with partial content. Preserve both in the typed
        // result rather than choosing one and losing the other.
        if let Some(items) = content.and_then(Value::as_array) {
            for item in items {
                match item.get("type").and_then(Value::as_str) {
                    Some("text") if item.get("text").is_some_and(Value::is_string) => {}
                    Some("file") => {} // raw reference only, never dereferenced
                    _ => p.unknown.push("opencode:tool:unknown_result_part".into()),
                }
            }
        }
        let text = content
            .map(result_text)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                error.and_then(|e| {
                    e.get("message")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .or_else(|| e.as_str().map(str::to_owned))
                })
            })
            .unwrap_or_default();
        let output = if failed {
            let mut native = serde_json::Map::new();
            if let Some(content) = content {
                native.insert("content".into(), content.clone());
            }
            if let Some(error) = error {
                native.insert("error".into(), error.clone());
            }
            Value::Object(native)
        } else {
            content.unwrap().clone()
        };
        p.emit(
            1,
            Event::ToolResult(ToolResult {
                call_id: Some(id.into()),
                is_error: Some(failed),
                text,
                output: Some(output),
            }),
        );
    }
    Ok(())
}

fn result_text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.into();
    }
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}
