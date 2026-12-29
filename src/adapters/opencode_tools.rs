//! OpenCode native tool state projection (shared by ZCode).
use super::*;

pub(super) fn project_tools<'a>(
    blocks: impl Iterator<Item = &'a Value>,
    p: &mut Parsed,
) -> Result<(), LineErrorKind> {
    let want_tools = p.wants(EventKinds::TOOL_CALL) || p.wants(EventKinds::TOOL_RESULT);
    for (i, b) in blocks.enumerate() {
        if !want_tools || b.get("type").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        let s = b
            .get("state")
            .ok_or(LineErrorKind::MissingField("tool.state"))?;
        if !s.is_object() {
            return Err(LineErrorKind::InvalidField("tool.state".into()));
        }
        if p.wants(EventKinds::TOOL_CALL) {
            call(
                string(b, "callID"),
                required(b, "tool")?,
                s.get("input"),
                3 + 2 * i,
                p,
            );
        }
        if p.wants(EventKinds::TOOL_RESULT)
            && matches!(
                s.get("status").and_then(Value::as_str),
                Some("completed" | "error")
            )
        {
            let failed = s["status"] == "error";
            let output = s.get("output");
            // A failed tool may retain a null output placeholder alongside
            // its actual diagnostic. Preserve explicit non-null outputs.
            let output = if failed && output.is_some_and(Value::is_null) {
                s.get("error").filter(|error| !error.is_null()).or(output)
            } else {
                output.or_else(|| s.get("error"))
            };
            result(
                string(b, "callID"),
                output.ok_or(LineErrorKind::MissingField("tool.output"))?,
                Some(failed),
                4 + 2 * i,
                p,
            )?;
        }
    }
    Ok(())
}
