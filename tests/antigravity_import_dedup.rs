use agent_sessions::*;
use serde_json::json;
use std::io::Cursor;

#[test]
fn antigravity_dedup_preserves_first_events_and_tail_order() {
    let steps = json!([
        {"type":"CORTEX_STEP_TYPE_PLANNER_RESPONSE","plannerResponse":{
            "response":"first", "messageId":"m1",
            "toolCalls":[{"id":"shared","name":"first_call"},{"id":"shared","name":"duplicate_same_row"},{"name":"anonymous_a"}]},
         "metadata":{"createdAt":"2026-10-07T00:00:00+01:00","modelUsage":{"responseId":"shared","inputTokens":1}}},
        {"type":"CORTEX_STEP_TYPE_VIEW_FILE","status":"CORTEX_STEP_STATUS_DONE",
         "metadata":{"toolCall":{"id":"shared","name":"duplicate_later"},"modelUsage":{"responseId":"shared","inputTokens":999}},
         "viewFile":{"content":"界🙂"}},
        {"type":"CORTEX_STEP_TYPE_CHECKPOINT","checkpoint":{},"metadata":{"modelUsage":{"responseId":"shared","inputTokens":999}}},
        {"type":"CORTEX_STEP_TYPE_PLANNER_RESPONSE","plannerResponse":{
            "response":"second", "messageId":"m2",
            "toolCalls":[{"id":"shared","name":"duplicate_again"},{"id":"new","name":"new_call"},{"name":"anonymous_b"}]},
         "metadata":{"modelUsage":{"inputTokens":2}}},
        {"type":"CORTEX_STEP_TYPE_CHECKPOINT","checkpoint":{},"metadata":{"modelUsage":{"inputTokens":3}}},
        {"type":"CORTEX_STEP_TYPE_FUTURE_OPTION"}
    ]);
    let native = json!({"numTotalSteps":6,"trajectory":{"cascadeId":"s","steps":steps}});
    let bytes = serde_json::to_vec(&native).unwrap();
    let all = import_session_from(
        Agent::Antigravity,
        Cursor::new(&bytes),
        &ReadOptions::default(),
    )
    .unwrap();
    let actual: Vec<_> = all
        .events
        .iter()
        .map(|e| {
            let ImportSource::JsonPointer(ptr) = &e.sources[0] else {
                panic!("expected JSON Pointer");
            };
            let label = match &e.value {
                Event::Message(m) => format!("message:{}", m.text),
                Event::Usage(u) => format!("usage:{}", u.counts.input.unwrap()),
                Event::ToolCall(c) => format!("call:{}", c.name),
                Event::ToolResult(r) => format!("result:{}", r.call_id.as_deref().unwrap()),
                Event::Content(c) => format!("content:{}", c.kind),
                other => panic!("unexpected event {other:?}"),
            };
            (ptr.as_str(), label)
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("/trajectory/steps/0", "message:first".to_owned()),
            ("/trajectory/steps/0", "usage:1".to_owned()),
            ("/trajectory/steps/0", "call:first_call".to_owned()),
            ("/trajectory/steps/0", "call:anonymous_a".to_owned()),
            ("/trajectory/steps/1", "result:shared".to_owned()),
            (
                "/trajectory/steps/2",
                "content:CORTEX_STEP_TYPE_CHECKPOINT".to_owned()
            ),
            ("/trajectory/steps/3", "message:second".to_owned()),
            ("/trajectory/steps/3", "usage:2".to_owned()),
            ("/trajectory/steps/3", "call:new_call".to_owned()),
            ("/trajectory/steps/3", "call:anonymous_b".to_owned()),
            (
                "/trajectory/steps/4",
                "content:CORTEX_STEP_TYPE_CHECKPOINT".to_owned()
            ),
            ("/trajectory/steps/4", "usage:3".to_owned()),
        ]
    );
    assert_eq!(
        all.events[2].timestamp_text.as_deref(),
        Some("2026-10-07T00:00:00+01:00")
    );
    assert_eq!(all.events[2].message_id.as_deref(), Some("m1"));
    assert!(
        all.events
            .iter()
            .all(|e| e.session_id.as_deref() == Some("s"))
    );
    assert_eq!(
        all.summary.unknown_types["antigravity:CORTEX_STEP_TYPE_FUTURE_OPTION"],
        1
    );
    assert!(all.summary.is_complete());
    // Some input steps have no selected events, while others contain only
    // a discarded duplicate or several retained events in mixed order.
    for include in [
        EventKinds::TOOL_CALL,
        EventKinds::USAGE,
        EventKinds::TOOL_RESULT,
        EventKinds::TOOL_CALL.union(EventKinds::USAGE),
        EventKinds::META,
    ] {
        let projected = import_session_from(
            Agent::Antigravity,
            Cursor::new(&bytes),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        let expected: Vec<_> = all
            .events
            .iter()
            .filter(|e| match &e.value {
                Event::ToolCall(_) => include.contains(EventKinds::TOOL_CALL),
                Event::Usage(_) => include.contains(EventKinds::USAGE),
                Event::ToolResult(_) => include.contains(EventKinds::TOOL_RESULT),
                _ => false,
            })
            .collect();
        assert_eq!(projected.events.iter().collect::<Vec<_>>(), expected);
    }
}
