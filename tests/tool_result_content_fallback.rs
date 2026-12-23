use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_session_from};
use serde_json::json;

#[test]
fn null_result_text_preserves_explicit_content() {
    for (output, expected) in [
        (json!({"text":null,"content":" preserved "}), " preserved "),
        (json!({"content":"legacy"}), "legacy"),
        (json!({"text":"primary","content":"other"}), "primary"),
        (json!({"text":"","content":"other"}), ""),
        (json!({"text":null}), ""),
        (json!({"text":17,"content":"other"}), ""),
    ] {
        let row = json!({"id":"r","type":"function_call_result","callId":"c",
                         "status":"completed","output":output});
        for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
            let imported = import_session_from(
                Agent::WorkBuddy,
                row.to_string().as_bytes(),
                &ReadOptions {
                    include,
                    ..Default::default()
                },
            )
            .unwrap();
            let result = imported
                .events
                .iter()
                .find_map(|event| match &event.value {
                    Event::ToolResult(v) => Some(v),
                    _ => None,
                })
                .unwrap();
            assert_eq!(result.text, expected, "{output}");
            assert_eq!(result.output.as_ref(), Some(&output));
            assert_eq!(result.call_id.as_deref(), Some("c"));
            assert_eq!(result.is_error, Some(false));
        }
    }
}
