//! Verify a completed native Codex session against independently known test data.
//! The reply/output files must be expectations, not derived from parsed events.
use agent_sessions::{Agent, Event, ReadOptions, Role, SessionImport, import_session};
use std::{collections::HashSet, error::Error, path::PathBuf};

fn expected_content(result: &SessionImport, reply: &str, output: &str) -> (bool, bool) {
    let mut calls = HashSet::new();
    let mut output_matches = false;
    let mut final_reply = None::<String>;
    for e in &result.events {
        match &e.value {
            Event::ToolCall(c) => {
                calls.extend(c.id.as_deref());
            }
            Event::ToolResult(r) => {
                final_reply = None;
                output_matches |= r.call_id.as_deref().is_some_and(|id| calls.contains(id))
                    && r.text.contains(output);
            }
            Event::Message(m) if m.role == Role::Assistant => {
                final_reply.get_or_insert_default().push_str(&m.text);
            }
            _ => {}
        }
    }
    (
        final_reply.is_some_and(|text| text.trim() == reply.trim()),
        output_matches,
    )
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let session = PathBuf::from(args.next().ok_or("native session path required")?);
    let reply = PathBuf::from(args.next().ok_or("expected reply file required")?);
    let output = PathBuf::from(args.next().ok_or("expected tool output file required")?);
    if args.next().is_some() {
        return Err("too many arguments".into());
    }
    let reply = std::fs::read_to_string(reply)?;
    let output = std::fs::read_to_string(output)?;
    if reply.is_empty() || output.is_empty() {
        return Err("test expectations must be nonempty".into());
    }
    let result = import_session(Agent::Codex, &session, &ReadOptions::default())?;
    let (reply_matches, output_matches) = expected_content(&result, &reply, &output);
    let has_usage = result.events.iter().any(|e| {
        matches!(&e.value, Event::Usage(u) if u.counts.input.is_some() && u.counts.output.is_some())
    });
    let supported = result.summary.is_supported();
    println!(
        "reply_matches={reply_matches} matched_tool_output={output_matches} has_usage={has_usage} supported={supported}"
    );
    if !(reply_matches && output_matches && has_usage && supported) {
        return Err("native session failed the expected-content check".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_sessions::import_session_from;
    use std::io::Cursor;

    #[test]
    fn acceptance_uses_preceding_calls_and_final_reply() {
        let call = r#"{"type":"response_item","payload":{"type":"function_call","name":"read","call_id":"demo","arguments":"{}"}}"#;
        let result = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"demo","output":"fixture"}}"#;
        let reply = r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}}"#;
        let wrong = reply.replace("answer", "wrong");
        let head = reply.replace("answer", "ans");
        let tail = reply.replace("answer", "wer");
        for (rows, expected) in [
            (vec![call, result, reply], (true, true)),
            (vec![result, call, reply], (true, false)),
            (vec![reply, call, result, &wrong], (false, true)),
            (vec![call, result, &head, &tail], (true, true)),
            (vec![reply, call, result], (false, true)),
        ] {
            let imported = import_session_from(
                Agent::Codex,
                Cursor::new(rows.join("\n")),
                &ReadOptions::default(),
            )
            .unwrap();
            assert!(imported.summary.is_supported());
            assert_eq!(expected_content(&imported, "answer", "fixture"), expected);
        }
    }
}
