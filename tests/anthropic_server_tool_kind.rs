use agent_sessions::{Agent, Event, EventKinds, ReadOptions, ToolArgs, ToolCallKind, read_from};
use serde_json::json;

#[test]
fn native_server_calls_keep_their_kind_across_stream_adapters() {
    let row = json!({"type":"assistant","message":{"role":"assistant","content":[
        {"type":"server_tool_use","id":"s","name":"search","input":{"n":1}},
        {"type":"tool_use","id":"f","name":"lookup","input":{"n":2}}
    ]}})
    .to_string();
    for agent in [
        Agent::ClaudeCode,
        Agent::CodeBuddy,
        Agent::IFlow,
        Agent::Qoder,
    ] {
        for include in [EventKinds::ALL, EventKinds::TOOL_CALL] {
            let opts = ReadOptions {
                include,
                ..Default::default()
            };
            let mut reader = read_from(agent, row.as_bytes(), &opts).unwrap();
            let calls: Vec<_> = reader
                .by_ref()
                .map(Result::unwrap)
                .filter_map(|e| match e.value {
                    Event::ToolCall(c) => Some((e.location.event_index, c)),
                    _ => None,
                })
                .collect();
            assert!(reader.finish().is_complete());
            assert_eq!(calls.len(), 2, "{agent:?}");
            for ((slot, call), (index, kind, id, name, n)) in calls.iter().zip([
                (3, ToolCallKind::Server, "s", "search", 1),
                (4, ToolCallKind::Function, "f", "lookup", 2),
            ]) {
                assert_eq!(*slot, index);
                assert_eq!(call.kind, kind, "{agent:?}");
                assert_eq!(call.id.as_deref(), Some(id));
                assert_eq!(call.name, name);
                assert_eq!(call.arguments, ToolArgs::Json(json!({"n": n})));
            }
        }
    }
}
