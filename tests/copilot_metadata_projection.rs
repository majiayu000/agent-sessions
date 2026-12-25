use agent_sessions::{Agent, Event, EventKinds, ReadOptions, read_from};

#[test]
fn excluding_copilot_meta_keeps_message_provenance_and_other_events() {
    let rows = r#"{"type":"session.start","data":{"sessionId":"one","selectedModel":"first","context":{"cwd":"/demo","branch":"main"},"copilotVersion":"demo"}}
{"type":"user.message","id":"user","data":{"content":"hello"}}
{"type":"session.context_changed","data":{"sessionId":"two","model":"second","context":null,"cwd":"/next","branch":"topic"}}
{"type":"session.model_change","data":{"newModel":"third"}}
{"type":"assistant.message","id":"reply","data":{"content":"answer"}}
{"type":"session.resume","data":{"selectedModel":"","context":{"cwd":"/resume"}}}
{"type":"session.model_change","data":{"newModel":null}}
{"type":"user.message","id":"last","data":{"content":"done"}}
"#;
    let read = |include| {
        let opts = ReadOptions {
            include,
            ..Default::default()
        };
        let mut reader = read_from(Agent::CopilotCli, rows.as_bytes(), &opts).unwrap();
        let events = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
        assert!(reader.finish().is_supported());
        events
    };
    let all = read(EventKinds::META.union(EventKinds::MESSAGE));
    let filtered = all
        .iter()
        .filter(|event| matches!(event.value, Event::Message(_)))
        .cloned()
        .collect::<Vec<_>>();
    let messages = read(EventKinds::MESSAGE);
    assert_eq!(messages, filtered);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].session_id.as_deref(), Some("one"));
    assert_eq!(messages[1].session_id.as_deref(), Some("two"));
    assert_eq!(messages[2].session_id.as_deref(), Some("two"));
    let meta = all
        .iter()
        .filter_map(|event| match &event.value {
            Event::Meta(meta) => Some(meta.model.as_deref()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        meta,
        [Some("first"), Some("second"), Some("third"), Some(""), None]
    );
}
