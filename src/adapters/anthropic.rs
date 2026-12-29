//! Shared parser for Anthropic-style client session envelopes.
use super::*;

pub(super) fn observe_session(v: &Value, state: &mut State) {
    if let Some(id) = string(v, "sessionId").or_else(|| string(v, "session_id")) {
        if matches!(&state.session_id, Some(previous) if previous != &id) {
            state.model = None;
        }
        state.session_id = Some(id);
    }
}

pub(super) fn anthropic_session(
    v: &Value,
    state: &mut State,
    p: &mut Parsed,
) -> Result<(), LineErrorKind> {
    let kind = required(v, "type")?;
    observe_session(v, state);
    let role = match kind {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        _ => return crate::claude::parse(v, state, p),
    };
    anthropic_message(v, role, state, p)
}

pub(super) fn anthropic_message(
    v: &Value,
    role: Role,
    state: &mut State,
    p: &mut Parsed,
) -> Result<(), LineErrorKind> {
    let m = v
        .get("message")
        .ok_or(LineErrorKind::MissingField("message"))?;
    if let Some(model) = string(m, "model") {
        state.model = Some(model);
    }
    p.record_id = string(v, "uuid");
    p.message_id = string(m, "id");
    p.emit(
        0,
        Event::Meta(MetaUpdate {
            session_id: state.session_id.clone(),
            model: state.model.clone(),
            cwd: string(v, "cwd"),
            git_branch: string(v, "gitBranch"),
            agent_version: string(v, "version"),
            ..Default::default()
        }),
    );
    if p.wants(EventKinds::MESSAGE)
        || p.wants(EventKinds::CONTENT)
        || p.wants(EventKinds::TOOL_CALL)
        || p.wants(EventKinds::TOOL_RESULT)
    {
        let content = m
            .get("content")
            .ok_or(LineErrorKind::MissingField("content"))?;
        message(role, content, v, p)?;
        api_tools(content, p, ApiFormat::Standard)?;
    }
    if p.wants(EventKinds::USAGE)
        && let Some(u) = m.get("usage").filter(|v| !v.is_null())
    {
        usage(
            crate::tokens::parse_counts(u, true, false)?,
            TokenSemantics::ClaudeExclusive,
            state.model.clone(),
            p.message_id.clone(),
            p,
        );
        if let Some((_, Event::Usage(u))) = p
            .events
            .iter_mut()
            .find(|(_, e)| matches!(e, Event::Usage(_)))
        {
            u.stop_reason = string(m, "stop_reason");
        }
    }
    Ok(())
}
