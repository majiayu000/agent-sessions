use agent_sessions::*;
use serde_json::{Value, json};

#[test]
fn explicit_null_raw_output_does_not_hide_acp_content() {
    let content = json!([
        {"type":"content","content":{"type":"text","text":" 标准错误\n"}},
        {"type":"content","content":{"type":"text","text":"细节 "}}
    ]);
    let raw = json!({"output_for_prompt":"raw preferred"});
    let fixtures = [
        (
            json!({"rawOutput":null,"content":content}),
            " 标准错误\n\n细节 ",
            content.clone(),
        ),
        (
            json!({"content":content}),
            " 标准错误\n\n细节 ",
            content.clone(),
        ),
        (
            json!({"rawOutput":raw,"content":content}),
            "raw preferred",
            raw,
        ),
        (json!({"rawOutput":null}), "", Value::Null),
        (json!({"rawOutput":"","content":content}), "", json!("")),
    ];
    for (fields, text, output) in fixtures {
        let mut update =
            json!({"sessionUpdate":"tool_call_update","toolCallId":"call","status":"failed"});
        update
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let rows = [
            json!({"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"tool_call","toolCallId":"call","_meta":{"x.ai/tool":{"name":"test"}}}}}),
            json!({"method":"session/update","params":{"sessionId":"s","update":update}}),
        ];
        let stream = rows
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
            let result = import_session_from(
                Agent::Grok,
                stream.as_bytes(),
                &ReadOptions {
                    include,
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(result.summary.is_supported(), "{:?}", result.summary);
            let found: Vec<_> = result
                .events
                .iter()
                .filter_map(|e| match &e.value {
                    Event::ToolResult(r) => Some(r),
                    _ => None,
                })
                .collect();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].call_id.as_deref(), Some("call"));
            assert_eq!(found[0].is_error, Some(true));
            assert_eq!(found[0].text, text, "{fields}");
            assert_eq!(found[0].output.as_ref(), Some(&output));
        }
    }
}
