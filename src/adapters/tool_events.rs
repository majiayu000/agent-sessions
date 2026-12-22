//! Shared projection of native tool calls and results into typed events.
use super::{PartText, project_parts};
use crate::parser::Parsed;
use crate::*;
use serde_json::Value;

pub(crate) fn call(
    id: Option<String>,
    name: &str,
    args: Option<&Value>,
    slot: usize,
    p: &mut Parsed,
) {
    if p.wants(EventKinds::TOOL_CALL) {
        p.emit(
            slot,
            Event::ToolCall(ToolCall {
                kind: ToolCallKind::Function,
                id,
                name: name.into(),
                arguments: match args {
                    None | Some(Value::Null) => ToolArgs::Missing,
                    Some(Value::String(s)) => ToolArgs::RawString(s.clone()),
                    Some(v) => ToolArgs::Json(v.clone()),
                },
            }),
        );
    }
}
pub(crate) fn result(
    id: Option<String>,
    output: &Value,
    error: Option<bool>,
    slot: usize,
    p: &mut Parsed,
) -> Result<(), LineErrorKind> {
    project_result(id, output, error, slot, p, None)
}

pub(super) fn project_result(
    id: Option<String>,
    output: &Value,
    error: Option<bool>,
    slot: usize,
    p: &mut Parsed,
    additional_text: Option<PartText>,
) -> Result<(), LineErrorKind> {
    if !p.wants(EventKinds::TOOL_RESULT) {
        return Ok(());
    }
    let text = if output.is_string() || output.is_array() || output.is_null() {
        project_parts(output, p, None, additional_text)?.0
    } else {
        output
            .get("text")
            .filter(|v| !v.is_null())
            .or_else(|| output.get("content"))
            .filter(|v| v.is_string() || v.is_array())
            .map(|v| project_parts(v, p, None, additional_text))
            .transpose()?
            .map(|v| v.0)
            .unwrap_or_default()
    };
    p.emit(
        slot,
        Event::ToolResult(ToolResult {
            call_id: id,
            is_error: error,
            text,
            output: Some(output.clone()),
        }),
    );
    Ok(())
}
