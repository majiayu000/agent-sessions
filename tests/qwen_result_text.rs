use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_session_from, read_from};
use serde_json::{Value, json};

#[test]
fn native_function_response_text_keeps_raw_output_and_projection_identity() {
    let cases = [
        (
            json!({"output":"  plan\n第二行  ","count":2}),
            "  plan\n第二行  ",
        ),
        (json!({"output":""}), ""),
        (json!({"text":"legacy","output":"other"}), "legacy"),
        (json!({"content":"legacy","output":"other"}), "legacy"),
        (json!({"text":"","output":"other"}), ""),
        (json!({"output":{"count":2}}), ""),
        (json!("plain text"), "plain text"),
    ];
    assert_cases(&cases);
}

#[test]
fn native_function_response_preserves_error_diagnostics() {
    let cases = [
        (json!({"error":" file missing "}), " file missing "),
        (json!({"output":null,"error":"fallback"}), "fallback"),
        (json!({"output":"explicit","error":"stale"}), "explicit"),
        (json!({"output":"","error":"stale"}), ""),
        (json!({"error":{"message":"structured"}}), ""),
        (
            json!({"text":null,"content":null,"error":"fallback"}),
            "fallback",
        ),
        (json!({"text":"legacy","error":"other"}), "legacy"),
        (json!({"text":17,"error":"other"}), ""),
    ];
    assert_cases(&cases);
}

fn assert_cases(cases: &[(Value, &str)]) {
    let parts: Vec<Value> = cases
        .iter()
        .enumerate()
        .map(|(i, (response, _))| {
            json!({
                "functionResponse":{"id":format!("call-{i}"),"name":"read_file","response":response}
            })
        })
        .collect();
    let row = json!({"type":"tool_result","sessionId":"q","uuid":"r","message":{"role":"user","parts":parts}});
    let data = row.to_string();
    let all = read_from(Agent::QwenCode, data.as_bytes(), &ReadOptions::default())
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let expected: Vec<_> = all
        .into_iter()
        .filter(|e| matches!(e.value, Event::ToolResult(_)))
        .collect();
    let options = ReadOptions {
        include: EventKinds::TOOL_RESULT,
        ..Default::default()
    };
    let mut reader = read_from(Agent::QwenCode, data.as_bytes(), &options).unwrap();
    let projected = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
    assert!(reader.finish().is_complete());
    assert_eq!(projected, expected);
    assert_eq!(projected.len(), cases.len());
    let imported = import_session_from(Agent::QwenCode, data.as_bytes(), &options).unwrap();
    assert!(imported.summary.is_supported());
    assert_eq!(imported.events.len(), cases.len());
    for (i, ((event, imported), (response, text))) in projected
        .iter()
        .zip(&imported.events)
        .zip(cases)
        .enumerate()
    {
        let Event::ToolResult(result) = &event.value else {
            panic!("expected tool result")
        };
        assert_eq!(
            result.call_id.as_deref(),
            Some(format!("call-{i}").as_str())
        );
        assert_eq!(&result.text, text, "response {response}");
        assert_eq!(result.output.as_ref(), Some(response));
        assert_eq!(result.is_error, None);
        assert_eq!(event.location.event_index, 3 + i);
        assert_eq!(event.session_id.as_deref(), Some("q"));
        assert_eq!(event.message_id.as_deref(), Some("r"));
        assert_eq!(event.value, imported.value);
    }
}
