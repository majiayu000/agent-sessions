use agent_sessions::{Agent, Event, EventKinds, ReadOptions, read_from};
use serde_json::json;

#[test]
fn tool_output_text_and_original_content_stay_exact() {
    let cases = [
        (json!(""), ""),
        (json!("界🙂"), "界🙂"),
        (json!([]), ""),
        (
            json!([
                {"type":"text","text":""},
                {"type":"thinking","thinking":"fixture"},
                {"type":"input_text","text":"界"},
                {"type":"output_text","text":"🙂"},
                {"type":"fallback"},
                {"type":"text","text":"line\ninside"},
                {"type":"text","text":""}
            ]),
            "\n界\n🙂\nline\ninside\n",
        ),
    ];
    for (content, expected) in cases {
        let records = [
            (
                Agent::ClaudeCode,
                json!({"type":"user","message":{"content":[
                    {"type":"tool_result","tool_use_id":"fixture","content":content,"is_error":false}
                ]}}),
            ),
            (
                Agent::Codex,
                json!({"type":"response_item","payload":{"type":"function_call_output",
                    "call_id":"fixture","output":content,"is_error":false}}),
            ),
        ];
        for (agent, record) in records {
            for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
                let input = record.to_string();
                let mut reader = read_from(
                    agent,
                    input.as_bytes(),
                    &ReadOptions {
                        include,
                        ..Default::default()
                    },
                )
                .unwrap();
                let results: Vec<_> = reader.by_ref().collect::<Result<_, _>>().unwrap();
                let result = results
                    .iter()
                    .find_map(|event| match &event.value {
                        Event::ToolResult(result) => Some(result),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(result.call_id.as_deref(), Some("fixture"));
                assert_eq!(result.is_error, Some(false));
                assert_eq!(result.text, expected);
                assert_eq!(result.output.as_ref(), Some(&content));
            }
        }
    }
}

#[test]
fn malformed_tool_text_still_fails_native_validation() {
    for content in [json!(42), json!([{"type":"text","text":42}]), json!([{}])] {
        for (agent, row) in [
            (
                Agent::ClaudeCode,
                json!({"type":"user","message":{"content":[
                    {"type":"tool_result","tool_use_id":"fixture","content":content}
                ]}}),
            ),
            (
                Agent::Codex,
                json!({"type":"response_item","payload":{
                    "type":"function_call_output","call_id":"fixture","output":content
                }}),
            ),
        ] {
            let input = row.to_string();
            let mut reader = read_from(agent, input.as_bytes(), &ReadOptions::default()).unwrap();
            assert!(reader.any(|result| result.is_err()), "{agent:?}: {content}");
        }
    }
}
