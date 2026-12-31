//! OpenCode native tool state projection (shared by ZCode).
use super::*;

pub(super) fn project_tools<'a>(
    blocks: impl Iterator<Item = &'a Value>,
    p: &mut Parsed,
) -> Result<(), LineErrorKind> {
    // No selected tool events: avoid a second traversal of the native parts.
    if !p.wants(EventKinds::TOOL_CALL) && !p.wants(EventKinds::TOOL_RESULT) {
        return Ok(());
    }
    for (i, b) in blocks.enumerate() {
        if b.get("type").and_then(Value::as_str) != Some("tool") {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    #[test]
    fn usage_only_does_not_walk_unselected_tool_projection() {
        let blocks = vec![json!({"type":"text","text":"ordinary note"}); 4096];
        let visits = Cell::new(0);
        let mut p = Parsed {
            include: EventKinds::USAGE,
            ..Default::default()
        };
        project_tools(
            blocks.iter().inspect(|_| visits.set(visits.get() + 1)),
            &mut p,
        )
        .unwrap();
        assert!(p.events.is_empty());
        println!("unselected block visits={}", visits.get());
        assert_eq!(visits.get(), 0);
    }

    #[test]
    fn selected_tool_projection_keeps_native_slots() {
        let blocks = [
            json!({"type":"text","text":"ordinary note"}),
            json!({"type":"tool","tool":"example","callID":"abc","state":{"status":"completed","input":{},"output":"done"}}),
        ];
        let visits = Cell::new(0);
        let mut p = Parsed {
            include: EventKinds::ALL,
            ..Default::default()
        };
        project_tools(
            blocks.iter().inspect(|_| visits.set(visits.get() + 1)),
            &mut p,
        )
        .unwrap();
        assert_eq!(visits.get(), 2);
        assert_eq!(p.events.len(), 2);
        assert_eq!(p.events[0].0, 5);
        assert_eq!(p.events[1].0, 6);
        assert!(matches!(&p.events[0].1, Event::ToolCall(c) if c.id.as_deref()==Some("abc")));
        assert!(matches!(&p.events[1].1, Event::ToolResult(r) if r.text=="done"));
    }
}
