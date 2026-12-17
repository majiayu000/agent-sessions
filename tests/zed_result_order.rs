use agent_sessions::{Agent, Event, EventKinds, ImportSource, ReadOptions, import_session_from};
use serde_json::json;
use std::io::Cursor;

#[test]
fn zed_results_follow_the_message_blocks_not_the_output_length() {
    for content in [
        json!("ok"),
        json!({"Text":"ok"}),
        json!([{"Text":"ok"}]),
        json!(["o",{"Text":"k"},"",""]),
    ] {
        let result = json!({"content":content,"is_error":false});
        let row = json!({"messages":[{"Agent":{
            "id":"a",
            "content":[
                {"Text":"answer"},
                {"Thinking":{"text":"planning"}},
                {"ToolUse":{"id":"c","name":"lookup","input":{}}}
            ],
            "tool_results":{"c":result}
        }}]});
        for include in [
            EventKinds::ALL,
            EventKinds::TOOL_CALL.union(EventKinds::TOOL_RESULT),
            EventKinds::TOOL_RESULT,
        ] {
            let imported = import_session_from(
                Agent::Zed,
                Cursor::new(row.to_string()),
                &ReadOptions {
                    include,
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(imported.summary.is_supported());
            let events = &imported.events;
            let last = events.last().unwrap();
            assert_eq!(last.message_id.as_deref(), Some("a"));
            assert_eq!(
                last.sources,
                [ImportSource::JsonPointer("/messages/0".into())]
            );
            let Event::ToolResult(output) = &last.value else {
                panic!("result must follow the original call: {events:?}");
            };
            assert_eq!(output.call_id.as_deref(), Some("c"));
            assert_eq!(output.text, "ok");
            assert_eq!(output.output.as_ref(), Some(&result));
            if include.contains(EventKinds::TOOL_CALL) {
                assert!(
                    matches!(&events[events.len()-2].value,Event::ToolCall(c) if c.id.as_deref()==Some("c"))
                );
            } else {
                assert_eq!(events.len(), 1);
            }
        }
    }
}
