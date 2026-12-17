//! Cline CLI snapshots can mix internal result rows and ordinary API blocks.
use super::{ToolResult, Value, string};

// Project a single block in place so later results keep their native slots.
pub(super) fn structured_result(block: &Value) -> Option<ToolResult> {
    let output = block.get("content")?;
    let rows = output.as_array()?;
    if rows.is_empty()
        || !rows
            .iter()
            .all(|r| r.get("success").is_some_and(Value::is_boolean) && r.get("result").is_some())
    {
        return None;
    }
    let text = rows
        .iter()
        .filter_map(|r| r.get("result").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    Some(ToolResult {
        call_id: string(block, "tool_use_id"),
        is_error: block.get("is_error").and_then(Value::as_bool),
        text,
        output: Some(output.clone()),
    })
}
