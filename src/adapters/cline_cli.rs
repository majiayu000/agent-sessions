//! Cline CLI snapshots can mix internal result rows and ordinary API blocks.
use super::{ToolResult, Value, string};

// Project a single block in place so later results keep their native slots.
pub(super) fn structured_result(block: &Value) -> Option<ToolResult> {
    let output = block.get("content")?;
    let rows = output.as_array()?;
    if rows.is_empty() {
        return None;
    }
    let mut bytes = 0;
    let mut strings: usize = 0;
    let mut any_failed = false;
    for row in rows {
        let success = row.get("success")?.as_bool()?;
        any_failed |= !success;
        if let Some(text) = row.get("result")?.as_str() {
            bytes += text.len();
            strings += 1;
        }
    }
    // Size the final text once without collecting references to every row.
    let mut text = String::with_capacity(bytes + strings.saturating_sub(1));
    let mut strings = rows
        .iter()
        .filter_map(|row| row.get("result").and_then(Value::as_str));
    if let Some(first) = strings.next() {
        text.push_str(first);
        for next in strings {
            text.push('\n');
            text.push_str(next);
        }
    }
    Some(ToolResult {
        call_id: string(block, "tool_use_id"),
        is_error: block
            .get("is_error")
            .and_then(Value::as_bool)
            .or(Some(any_failed)),
        text,
        output: Some(output.clone()),
    })
}
