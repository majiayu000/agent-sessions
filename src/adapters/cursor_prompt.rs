//! Cursor CLI checkpoint prompt messages using AI SDK ModelMessage parts.
use super::*;

// AI SDK messages stored by Cursor's checkpoint compactor. Tool bodies must be
// removed from prose before projection; the original argument/result stays intact.
pub(crate) fn cursor_cli_prompt(mut native: Value, p: &mut Parsed) -> Result<(), LineErrorKind> {
    let Some(blocks) = native.get_mut("content").and_then(Value::as_array_mut) else {
        return api_message(&native, p);
    };
    // The importer owns this decoded prompt. Move its prose blocks instead
    // of cloning the full prompt and then cloning prose a second time.
    let blocks = std::mem::take(blocks);
    let block_count = blocks.len();
    let mut prose = Vec::new();
    let mut prose_indices = Vec::new();
    for (slot, block) in blocks.into_iter().enumerate() {
        match block.get("type").and_then(Value::as_str) {
            Some("tool-call") if p.wants(EventKinds::TOOL_CALL) => call(
                string(&block, "toolCallId"),
                required(&block, "toolName")?,
                block.get("args").or_else(|| block.get("input")),
                slot + 3,
                p,
            ),
            Some("tool-result") if p.wants(EventKinds::TOOL_RESULT) => {
                prompt_tool_result(&block, slot + 3, p)?;
            }
            Some("tool-call" | "tool-result") => {}
            _ => {
                prose_indices.push(slot);
                prose.push(block);
            }
        }
    }
    if !prose.is_empty() {
        native["content"] = Value::Array(prose);
        let start = p.events.len();
        api_message(&native, p)?;
        // api_message sees compacted prose, but its block slots must still
        // refer to the original mixed prompt. Trailing metadata/tool arrays
        // also start after the full native block array.
        for (slot, _) in &mut p.events[start..] {
            if *slot >= 3 {
                let index = *slot - 3;
                *slot = 3 + prose_indices
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| block_count + index - prose_indices.len());
            }
        }
    }
    Ok(())
}

// Typed ModelMessage output wraps text in value, rather than text.
// Keep the entire native wrapper in ToolResult.output, and only recognize
// documented types on the modern output field (not legacy result).
fn prompt_tool_result(block: &Value, slot: usize, p: &mut Parsed) -> Result<(), LineErrorKind> {
    let id = string(block, "toolCallId");
    let error = block.get("isError").and_then(Value::as_bool);
    if let Some(output) = block.get("result") {
        return result(id, output, error, slot, p);
    }
    let output = block
        .get("output")
        .ok_or(LineErrorKind::MissingField("tool result"))?;
    if let (Some(kind), Some(value)) = (
        output.get("type").and_then(Value::as_str),
        output.get("value"),
    ) {
        let typed = match kind {
            "text" | "error-text" => value.as_str().map(|text| (text, kind == "error-text")),
            "json" | "error-json" => Some(("", kind == "error-json")),
            _ => None,
        };
        if let Some((text, failed)) = typed {
            if !p.wants(EventKinds::TOOL_RESULT) {
                return Ok(());
            }
            p.emit(
                slot,
                Event::ToolResult(ToolResult {
                    call_id: id,
                    is_error: error.or(Some(failed)),
                    text: text.to_owned(),
                    output: Some(output.clone()),
                }),
            );
            return Ok(());
        }
    }
    result(id, output, error, slot, p)
}
