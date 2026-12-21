use agent_sessions::*;
use serde_json::{Value, json};
use std::io::Cursor;

fn lines(agent: Agent, rows: &[Value], opts: &ReadOptions) -> SessionImport {
    let text = rows
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    import_session_from(agent, Cursor::new(text), opts).unwrap()
}
#[test]
fn copilot_null_result_content_does_not_hide_failure_message() {
    let parsed = lines(
        Agent::CopilotCli,
        &[
            json!({"id":"fail","type":"tool.execution_complete","data":{"toolCallId":"t","success":false,"result":{"content":null},"error":{"message":"not found"}}}),
            json!({"id":"ok","type":"tool.execution_complete","data":{"toolCallId":"u","success":true,"result":{"content":"retained"}}}),
            json!({"id":"empty","type":"tool.execution_complete","data":{"toolCallId":"v","success":true,"result":{"content":""}}}),
        ],
        &ReadOptions::default(),
    );
    let rows: Vec<_> = parsed
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::ToolResult(r) => Some((r.is_error, r.text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        rows,
        [
            (Some(true), "not found"),
            (Some(false), "retained"),
            (Some(false), "")
        ]
    );
}
