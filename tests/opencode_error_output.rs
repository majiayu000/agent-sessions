use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_session_from};
use serde_json::json;

#[test]
fn opencode_error_with_null_output_retains_error() {
    for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
        let cases = [
            (
                json!({"status":"error","output":null,"error":" file missing "}),
                json!(" file missing "),
                " file missing ",
                true,
            ),
            (
                json!({"status":"error","error":"legacy error"}),
                json!("legacy error"),
                "legacy error",
                true,
            ),
            (
                json!({"status":"error","output":"explicit","error":"other"}),
                json!("explicit"),
                "explicit",
                true,
            ),
            (
                json!({"status":"completed","output":"","error":"stale"}),
                json!(""),
                "",
                false,
            ),
            (
                json!({"status":"completed","output":null}),
                json!(null),
                "",
                false,
            ),
        ];
        let parts: Vec<_> = cases.iter().enumerate().map(|(i,(state,_,_,_))|
            json!({"type":"tool","callID":format!("call-{i}"),"tool":"read","state":state})).collect();
        let journal = json!({"info":{"id":"s"},"messages":[{"info":{"id":"a","role":"assistant"},"parts":parts}]});
        let result = import_session_from(
            Agent::OpenCode,
            journal.to_string().as_bytes(),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.summary.is_supported());
        let actual: Vec<_> = result
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::ToolResult(r) => Some(r),
                _ => None,
            })
            .collect();
        assert_eq!(actual.len(), cases.len());
        for (i, (r, (_, output, text, error))) in actual.iter().zip(cases.iter()).enumerate() {
            assert_eq!(r.call_id.as_deref(), Some(format!("call-{i}").as_str()));
            assert_eq!(r.output.as_ref(), Some(output));
            assert_eq!(r.text, *text);
            assert_eq!(r.is_error, Some(*error));
        }
    }
}
