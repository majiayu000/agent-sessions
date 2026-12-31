//! GitHub Copilot CLI session events.
use super::*;

pub(super) fn copilot(v: &Value, state: &mut State, p: &mut Parsed) -> Result<(), LineErrorKind> {
    let kind = required(v, "type")?;
    let d = v.get("data").ok_or(LineErrorKind::MissingField("data"))?;
    p.record_id = string(v, "id");
    p.message_id = string(d, "messageId").or_else(|| string(v, "id"));
    match kind {
        "session.start" | "session.resume" | "session.context_changed" => {
            if let Some(id) = string(d, "sessionId") {
                state.replace_session_id(Some(id));
            }
            if let Some(model) = string(d, "selectedModel").or_else(|| string(d, "model")) {
                state.model = Some(model);
            }
            if p.wants(EventKinds::META) {
                let context = d
                    .get("context")
                    .filter(|context| !context.is_null())
                    .unwrap_or(d);
                p.emit(
                    0,
                    Event::Meta(MetaUpdate {
                        session_id: state.session_id.clone(),
                        model: state.model.clone(),
                        cwd: string(context, "cwd"),
                        git_branch: string(context, "branch"),
                        agent_version: string(d, "copilotVersion"),
                        ..Default::default()
                    }),
                );
            }
        }
        "user.message" | "assistant.message" | "system.message" => {
            let role = if p.wants(EventKinds::MESSAGE) || p.wants(EventKinds::CONTENT) {
                let role = match kind {
                    "user.message" => Role::User,
                    "assistant.message" => Role::Assistant,
                    _ => Role::parse(required(d, "role")?)
                        .ok_or_else(|| LineErrorKind::InvalidField("role".into()))?,
                };
                message(
                    role,
                    d.get("content")
                        .ok_or(LineErrorKind::MissingField("content"))?,
                    v,
                    p,
                )?;
                if let Some((_, Event::Message(m))) = p
                    .events
                    .iter_mut()
                    .find(|(_, e)| matches!(e, Event::Message(_)))
                {
                    m.is_sidechain = v.get("agentId").is_some_and(|v| !v.is_null());
                }
                Some(role)
            } else {
                None
            };
            for key in ["attachments", "toolRequests"] {
                if let Some(data) = d.get(key) {
                    let slot = p
                        .events
                        .iter()
                        .map(|(slot, _)| *slot)
                        .max()
                        .unwrap_or(2)
                        .max(2)
                        + 1;
                    native_content(role, key, data, slot, p);
                }
            }
            // Tool requests are intent; execution_start is the canonical call record.
        }
        "tool.execution_start" if p.wants(EventKinds::TOOL_CALL) => call(
            string(d, "toolCallId"),
            required(d, "toolName")?,
            d.get("arguments"),
            3,
            p,
        ),
        "tool.execution_complete" if p.wants(EventKinds::TOOL_RESULT) => {
            let success = d
                .get("success")
                .and_then(Value::as_bool)
                .ok_or_else(|| LineErrorKind::InvalidField("success".into()))?;
            let output = d
                .pointer("/result/content")
                .filter(|content| !content.is_null())
                .or_else(|| d.pointer("/error/message"))
                .unwrap_or(&Value::Null);
            result(string(d, "toolCallId"), output, Some(!success), 3, p)?;
        }
        "assistant.usage" if p.wants(EventKinds::USAGE) => usage(
            TokenCounts {
                input: counter(d, "inputTokens")?,
                output: counter(d, "outputTokens")?,
                cache_read: counter(d, "cacheReadTokens")?,
                cache_write: counter(d, "cacheWriteTokens")?,
                reasoning: counter(d, "reasoningTokens")?,
                ..Default::default()
            },
            TokenSemantics::Unknown,
            string(d, "model"),
            p.record_id.clone(),
            p,
        ),
        "session.compaction_complete" => {
            if let Some(c) = d.get("summaryContent") {
                message(Role::System, c, v, p)?;
            }
            p.ignored.push(kind.into());
        }
        "session.model_change" => {
            state.model = string(d, "newModel");
            if p.wants(EventKinds::META) {
                p.emit(
                    0,
                    Event::Meta(MetaUpdate {
                        model: state.model.clone(),
                        ..Default::default()
                    }),
                );
            }
        }
        "assistant.reasoning" | "assistant.reasoning_delta" => {
            native_content(Some(Role::Assistant), kind, d, 1, p)
        }
        "tool.execution_start"
        | "tool.execution_complete"
        | "assistant.usage"
        | "assistant.turn_start"
        | "assistant.turn_end"
        | "assistant.message_delta"
        | "assistant.intent"
        | "assistant.streaming_delta"
        | "tool.execution_partial_result"
        | "tool.execution_progress"
        | "tool.user_requested"
        | "session.idle"
        | "session.error"
        | "session.shutdown"
        | "session.task_complete"
        | "session.compaction_start"
        | "session.title_changed"
        | "session.usage_info"
        | "session.usage_checkpoint"
        | "session.session_limits_changed"
        | "permission.requested"
        | "permission.completed"
        | "subagent.started"
        | "subagent.completed"
        | "subagent.failed"
        | "subagent.selected"
        | "skill.invoked"
        | "abort" => p.ignored.push(kind.into()),
        other => p.unknown.push(other.into()),
    }
    Ok(())
}
