use agent_sessions::{
    Agent, CodexContentMode, Event, EventKinds, LineErrorKind, ReadOptions, StreamError, read_from,
};
use serde_json::{Value, json};
use std::io::Cursor;

fn item(value: Value) -> String {
    json!({"type":"event_msg","payload":{"type":"item_completed","item":value}}).to_string()
}

fn options(include: EventKinds) -> ReadOptions {
    ReadOptions {
        include,
        codex_content: CodexContentMode::CompletedItems,
        ..Default::default()
    }
}

#[test]
fn unselected_tool_fields_do_not_interrupt_a_message_read() {
    let rows = [
        item(json!({"type":"FunctionCallOutput","id":"f"})),
        item(json!({"type":"CollabAgentToolCall","id":"c","status":"failed"})),
        item(json!({"type":"AgentMessage","id":"a","content":[{"type":"Text","text":"keep"}]})),
    ]
    .join("\n");
    let mut reader = read_from(
        Agent::Codex,
        Cursor::new(&rows),
        &options(EventKinds::MESSAGE),
    )
    .unwrap();
    let event = reader.next().unwrap().unwrap();
    assert_eq!(event.location.line_no, 3);
    assert!(matches!(event.value,Event::Message(m) if m.text=="keep"));
    assert!(reader.next().is_none());
    let summary = reader.finish();
    assert!(summary.is_supported());
    assert_eq!(summary.last_complete_byte, rows.len() as u64);
}

#[test]
fn result_only_keeps_the_native_collaboration_result_without_a_call_name() {
    let native = json!({"type":"CollabAgentToolCall","id":"c","status":"failed"});
    let mut reader = read_from(
        Agent::Codex,
        Cursor::new(item(native.clone())),
        &options(EventKinds::TOOL_RESULT),
    )
    .unwrap();
    let event = reader.next().unwrap().unwrap();
    assert_eq!(event.location.event_index, 4);
    let Event::ToolResult(result) = event.value else {
        panic!("expected a result")
    };
    assert_eq!(result.call_id.as_deref(), Some("c"));
    assert_eq!(result.output, Some(native));
    assert_eq!(result.is_error, Some(true));
    assert!(reader.next().is_none());
    assert!(reader.finish().is_supported());
}

#[test]
fn selected_fields_remain_required() {
    for (kind, selection, field) in [
        ("FunctionCallOutput", EventKinds::TOOL_RESULT, "output"),
        ("CollabAgentToolCall", EventKinds::TOOL_CALL, "tool"),
    ] {
        for include in [selection, EventKinds::ALL] {
            let data = item(json!({"type":kind,"id":"example"}));
            let mut reader = read_from(Agent::Codex, Cursor::new(data), &options(include)).unwrap();
            assert!(
                matches!(reader.next(),Some(Err(StreamError::Line{line_no:1,kind:LineErrorKind::MissingField(name),..})) if name==field)
            );
            assert!(reader.next().is_none());
            assert_eq!(reader.finish().line_errors, 1);
        }
    }
}

#[test]
fn null_history_mode_uses_legacy_content() {
    for mode in [Value::Null, json!("legacy")] {
        let rows = [
            json!({"type":"session_meta","payload":{"id":"example","history_mode":mode}}).to_string(),
            json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":"legacy message"}}).to_string(),
            item(json!({"type":"AgentMessage","content":[{"type":"Text","text":"completed message"}]})),
        ]
        .join("\n");
        let selection = ReadOptions {
            include: EventKinds::MESSAGE,
            ..Default::default()
        };
        let mut reader = read_from(Agent::Codex, Cursor::new(rows), &selection).unwrap();
        let event = reader.next().unwrap().unwrap();
        assert!(matches!(event.value, Event::Message(m) if m.text == "legacy message"));
        assert!(reader.next().is_none());
    }

    let malformed = json!({"type":"session_meta","payload":{"history_mode":false}}).to_string();
    let mut reader = read_from(
        Agent::Codex,
        Cursor::new(malformed),
        &ReadOptions::default(),
    )
    .unwrap();
    assert!(
        matches!(reader.next(), Some(Err(StreamError::Line{kind:LineErrorKind::InvalidField(name), ..})) if name == "history_mode")
    );
}

#[test]
fn file_change_joins_only_present_string_streams_in_order() {
    for (out, err, expected) in [
        (json!("完成"), json!("警告"), "完成\n警告"),
        (json!(""), json!("warning"), "\nwarning"),
        (json!("ok"), json!(""), "ok\n"),
        (json!(""), json!(""), "\n"),
        (json!("out"), Value::Null, "out"),
        (json!(false), json!("err"), "err"),
        (Value::Null, Value::Null, ""),
    ] {
        let mut native = json!({"type":"FileChange","id":"patch","status":"failed"});
        if !out.is_null() {
            native["stdout"] = out;
        }
        if !err.is_null() {
            native["stderr"] = err;
        }
        let mut reader = read_from(
            Agent::Codex,
            Cursor::new(item(native.clone())),
            &options(EventKinds::TOOL_RESULT),
        )
        .unwrap();
        let event = reader.next().unwrap().unwrap();
        assert_eq!(event.location.event_index, 4);
        let Event::ToolResult(result) = event.value else {
            panic!()
        };
        assert_eq!(result.text, expected);
        assert_eq!(result.output, Some(native));
        assert_eq!(result.is_error, Some(true));
        assert!(reader.next().is_none());
        assert!(reader.finish().is_supported());
    }
}
