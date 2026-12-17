use agent_sessions::{Agent, Event, EventKinds, ImportSource, ReadOptions, import_session_from};
use serde_json::{Value, json};
use std::io::Cursor;

fn check_result(mut step: Value, expected: Option<bool>) {
    let call = json!({"id":"c","name":"lookup","argumentsJson":"{}"});
    let output = step.clone();
    step["metadata"] = json!({"toolCall":call});
    let snapshot = json!({"trajectory":{"cascadeId":"s","steps":[
        {"plannerResponse":{"toolCalls":[call]}},step
    ]}});
    for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
        let imported = import_session_from(
            Agent::Antigravity,
            Cursor::new(snapshot.to_string()),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(imported.summary.is_supported());
        let mut events = imported.events.iter();
        if include.contains(EventKinds::TOOL_CALL) {
            assert!(
                matches!(&events.next().unwrap().value, Event::ToolCall(c) if c.id.as_deref()==Some("c"))
            );
        }
        if let Some(is_error) = expected {
            let event = events.next().unwrap();
            assert_eq!(event.session_id.as_deref(), Some("s"));
            assert_eq!(
                event.sources,
                [ImportSource::JsonPointer("/trajectory/steps/1".into())]
            );
            let Event::ToolResult(result) = &event.value else {
                panic!("expected a tool result");
            };
            assert_eq!(result.call_id.as_deref(), Some("c"));
            assert_eq!(result.output.as_ref(), Some(&output));
            assert_eq!(result.is_error, Some(is_error), "{output}");
        }
        assert!(events.next().is_none());
    }
}

#[test]
fn error_status_does_not_need_an_error_payload() {
    check_result(json!({"status":"CORTEX_STEP_STATUS_ERROR"}), Some(true));
}

#[test]
fn null_error_does_not_turn_a_completed_step_into_a_failure() {
    check_result(
        json!({"status":"CORTEX_STEP_STATUS_DONE","error":null}),
        Some(false),
    );
}

#[test]
fn preserve_explicit_errors_success_and_pending_steps() {
    check_result(
        json!({"status":"CORTEX_STEP_STATUS_DONE","error":{"message":"not found"}}),
        Some(true),
    );
    check_result(
        json!({"status":"CORTEX_STEP_STATUS_DONE","viewFile":{"content":"ok"}}),
        Some(false),
    );
    check_result(json!({"status":"CORTEX_STEP_STATUS_PENDING"}), None);
}
