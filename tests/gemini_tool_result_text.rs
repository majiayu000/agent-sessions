use agent_sessions::{
    Agent, Event, EventKinds, ImportSource, ReadOptions, SessionImport, ToolResult,
    import_session_from,
};
use serde_json::{Value, json};
use std::io::Cursor;

fn import(rows: &[Value], include: EventKinds) -> SessionImport {
    let input: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let result = import_session_from(
        Agent::GeminiCli,
        Cursor::new(input),
        &ReadOptions {
            include,
            ..ReadOptions::default()
        },
    )
    .unwrap();
    assert!(result.summary.is_supported());
    result
}

fn message(result: &Value, status: &str) -> Value {
    json!({
        "id": "m", "type": "gemini", "timestamp": "2026-12-16T00:00:00Z",
        "content": [{"text": "summary"}],
        "toolCalls": [{
            "id": "t", "name": "read_file", "args": {"path":"example.txt"},
            "timestamp": "2026-12-16T00:00:00Z", "status": status, "result": result,
        }],
    })
}

fn result(import: &SessionImport) -> &ToolResult {
    let mut results = import.events.iter().filter_map(|e| match &e.value {
        Event::ToolResult(result) => Some(result),
        _ => None,
    });
    let entry = results.next().unwrap();
    assert!(results.next().is_none());
    assert_eq!(entry.call_id.as_deref(), Some("t"));
    entry
}

#[test]
fn gemini_function_response_keeps_projected_and_native_output() {
    let output = json!([{"functionResponse":{
        "id":"t", "name":"read_file",
        "response":{"output":"  plan\n第二行  ","count":2},
    }}]);
    let rows = [
        json!({"sessionId":"g","projectHash":"p"}),
        message(&output, "success"),
    ];
    let only_result = import(&rows, EventKinds::TOOL_RESULT);
    assert_eq!(only_result.events.len(), 1);
    let entry = result(&only_result);
    assert_eq!(entry.output.as_ref(), Some(&output));
    assert_eq!(entry.is_error, Some(false));
    assert_eq!(entry.text, "  plan\n第二行  ");
    assert!(
        import(&rows, EventKinds::ALL)
            .events
            .contains(&only_result.events[0])
    );
}

#[test]
fn gemini_function_response_error_can_be_read_as_text() {
    let output = json!([{"functionResponse":{
        "id":"t", "name":"read_file", "response":{"error":"No such example file"},
    }}]);
    let rows = [
        json!({"sessionId":"g","projectHash":"p"}),
        message(&output, "error"),
    ];
    let projected = import(&rows, EventKinds::TOOL_RESULT);
    let entry = result(&projected);
    assert_eq!(entry.output.as_ref(), Some(&output));
    assert_eq!(entry.is_error, Some(true));
    assert_eq!(entry.text, "No such example file");
}

#[test]
fn gemini_function_response_patch_keeps_result_text_and_provenance() {
    let output = json!([
        {"functionResponse":{
            "id":"t", "name":"read_file", "response":{"output":"updated report"},
        }},
        {"text":"supplement"},
    ]);
    let rows = [
        json!({"sessionId":"g","projectHash":"p"}),
        message(&Value::Null, "success"),
        json!({"$patch":{"id":"m","toolCalls":[{"id":"t","result":output}]}}),
    ];
    let projected = import(&rows, EventKinds::TOOL_RESULT);
    let entry = result(&projected);
    assert_eq!(entry.output.as_ref(), Some(&output));
    let [ImportSource::Record(original), ImportSource::Record(patch)] =
        projected.events[0].sources.as_slice()
    else {
        panic!("expected original and patch record sources");
    };
    assert_eq!((original.line_no, patch.line_no), (2, 3));
    assert_eq!(entry.text, "updated report\nsupplement");
}

#[test]
fn gemini_flat_and_non_text_outputs_keep_existing_projection() {
    for (output, text) in [
        (json!("legacy output"), "legacy output"),
        (json!([{"text":"first"},{"text":"second"}]), "first\nsecond"),
        (
            json!([{"functionResponse":{
                "id":"t", "name":"read_file", "response":{"output":{"count":2}},
            }}]),
            "",
        ),
    ] {
        let rows = [
            json!({"sessionId":"g","projectHash":"p"}),
            message(&output, "success"),
        ];
        let projected = import(&rows, EventKinds::TOOL_RESULT);
        let entry = result(&projected);
        assert_eq!(entry.text, text);
        assert_eq!(entry.output.as_ref(), Some(&output));
    }
}

#[test]
fn gemini_function_response_does_not_leak_into_message_text() {
    let rows = [
        json!({"sessionId":"g","projectHash":"p"}),
        message(
            &json!([{"functionResponse":{
                "id":"t", "name":"read_file", "response":{"output":"tool output"},
            }}]),
            "success",
        ),
    ];
    let projected = import(&rows, EventKinds::MESSAGE);
    assert_eq!(projected.events.len(), 1);
    assert!(matches!(&projected.events[0].value,Event::Message(m) if m.text=="summary"));
}
