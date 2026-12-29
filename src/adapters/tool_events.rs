//! Shared projection of native tool calls and results into typed events.
use super::{ApiFormat, PartText, project_parts, string};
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
    call_with_kind(ToolCallKind::Function, id, name, args, slot, p);
}

pub(super) fn call_with_kind(
    kind: ToolCallKind,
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
                kind,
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

// Qwen's native function response stores model-facing text in output or error.
// Explicit generic text/content still wins; retain the full response object.
pub(super) fn native_api_result(
    format: ApiFormat,
    function_response: &Value,
    slot: usize,
    p: &mut Parsed,
) -> Result<(), LineErrorKind> {
    let id = string(function_response, "id");
    let response = function_response
        .get("response")
        .ok_or(LineErrorKind::MissingField("functionResponse.response"))?;
    if matches!(format, ApiFormat::Qwen)
        && response.get("text").is_none_or(Value::is_null)
        && response.get("content").is_none_or(Value::is_null)
        && let Some(text) = response
            .get("output")
            .and_then(Value::as_str)
            .or_else(|| response.get("error").and_then(Value::as_str))
    {
        p.emit(
            slot,
            Event::ToolResult(ToolResult {
                call_id: id,
                is_error: None,
                text: text.to_owned(),
                output: Some(response.clone()),
            }),
        );
        Ok(())
    } else {
        result(id, response, None, slot, p)
    }
}
