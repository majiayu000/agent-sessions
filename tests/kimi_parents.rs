use agent_sessions::*;
use serde_json::{Value, json};
use std::io::Cursor;

#[test]
fn nested_wire_events_keep_their_immediate_parent_or_none() {
    let text = |s: &str| json!({"type":"ContentPart","payload":{"type":"text","text":s}});
    let child = |event: Value| {
        json!({"type":"SubagentEvent","payload":{
            "agent_id":"child","parent_tool_call_id":"outer","event":event
        }})
    };
    let nested = |event: Value| {
        json!({"type":"SubagentEvent","payload":{
            "agent_id":"nested","task_tool_call_id":"inner","event":event
        }})
    };
    let unknown = json!({"type":"SubagentEvent","payload":{
        "agent_id":"other","event":text("unknown")
    }});
    let input = [
        text("root"),
        child(text("child")),
        child(nested(text("中文"))),
        child(nested(text("!"))),
        child(unknown),
    ]
    .map(|message| json!({"timestamp":123.25,"message":message}).to_string())
    .join("\n");
    for include in [EventKinds::ALL, EventKinds::MESSAGE] {
        let opts = ReadOptions {
            include,
            ..Default::default()
        };
        let result = import_session_from(Agent::KimiCli, Cursor::new(&input), &opts).unwrap();
        assert!(result.summary.is_supported());
        let messages: Vec<_> = result
            .events
            .iter()
            .filter_map(|e| {
                let Event::Message(m) = &e.value else {
                    return None;
                };
                let lines = e
                    .sources
                    .iter()
                    .map(|s| match s {
                        ImportSource::Record(l) => l.line_no,
                        _ => panic!("expected a wire record"),
                    })
                    .collect::<Vec<_>>();
                Some((
                    m.text.as_str(),
                    m.is_sidechain,
                    m.parent_id.as_deref(),
                    lines,
                ))
            })
            .collect();
        assert_eq!(
            messages,
            [
                ("root", false, None, vec![1]),
                ("child", true, Some("outer"), vec![2]),
                ("中文!", true, Some("inner"), vec![3, 4]),
                ("unknown", true, None, vec![5]),
            ]
        );
    }
}
