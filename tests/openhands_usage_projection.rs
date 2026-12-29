//! Synthetic OpenHands directory snapshots exercising the public import projection.
use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_session};
use serde_json::{Value, json};

fn snapshot(prompt_tokens: Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("events")).unwrap();
    std::fs::write(
        dir.path().join("base_state.json"),
        json!({"id":"synthetic","stats":{"usage_to_metrics":{"agent":{"token_usages":[
            {"model":"example","prompt_tokens":prompt_tokens,"completion_tokens":0}
        ]}}}})
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("events/event-00000-00000000.json"),
        json!({"kind":"MessageEvent","id":"msg","llm_message":{
            "role":"user","content":[{"type":"text","text":"hello"}]
        }})
        .to_string(),
    )
    .unwrap();
    dir
}

fn options(include: EventKinds) -> ReadOptions {
    ReadOptions {
        include,
        ..Default::default()
    }
}

#[test]
fn message_projection_does_not_read_unsupported_usage_counts() {
    let dir = snapshot(json!("not-a-count"));
    let result = import_session(Agent::OpenHands, dir.path(), &options(EventKinds::MESSAGE))
        .expect("message projection must not validate unselected usage");
    assert!(result.summary.is_supported());
    let [event] = result.events.as_slice() else {
        panic!("expected one message");
    };
    assert_eq!(event.session_id.as_deref(), Some("synthetic"));
    assert!(matches!(&event.value, Event::Message(m) if m.text == "hello"));
}

#[test]
fn requested_usage_still_rejects_bad_counts_and_preserves_measured_zero() {
    let invalid = snapshot(json!("not-a-count"));
    for include in [EventKinds::ALL, EventKinds::USAGE] {
        let err = import_session(Agent::OpenHands, invalid.path(), &options(include)).unwrap_err();
        assert!(err.to_string().contains("prompt_tokens"));
    }

    let valid = snapshot(json!(7));
    let result =
        import_session(Agent::OpenHands, valid.path(), &options(EventKinds::USAGE)).unwrap();
    assert!(result.summary.is_supported());
    let [event] = result.events.as_slice() else {
        panic!("expected one usage event");
    };
    assert!(matches!(&event.value, Event::Usage(u)
        if u.counts.input == Some(7) && u.counts.output == Some(0)));
}

#[test]
fn unselected_cached_message_and_thought_leave_tool_and_usage_provenance_intact() {
    let dir = snapshot(json!(7));
    let content = json!([{"type":"text","text":"cached body","cache_prompt":true},
        {"type":"image","data":{"cache_prompt":true},"cache_prompt":false}]);
    let message = json!({"kind":"MessageEvent","id":"cached","llm_response_id":"m",
        "llm_message":{"role":"assistant","content":content},
        "extended_content":[{"type":"text","text":"native extension"}]});
    let action = json!({"kind":"ActionEvent","id":"action","llm_response_id":"a",
        "thought":content,"tool_call":{"id":"call","name":"mock","arguments":{"page":1}}});
    for (file, row) in [
        ("event-00001-00000001.json", &message),
        ("event-00002-00000002.json", &action),
    ] {
        std::fs::write(dir.path().join("events").join(file), row.to_string()).unwrap();
    }
    let all = import_session(Agent::OpenHands, dir.path(), &options(EventKinds::ALL)).unwrap();
    let selected = EventKinds::USAGE.union(EventKinds::TOOL_CALL);
    let narrow = import_session(Agent::OpenHands, dir.path(), &options(selected)).unwrap();
    let expected: Vec<_> = all
        .events
        .iter()
        .filter(|e| matches!(e.value, Event::Usage(_) | Event::ToolCall(_)))
        .cloned()
        .collect();
    assert_eq!(narrow.events, expected);
    assert_eq!(all.summary.bytes_read, narrow.summary.bytes_read);
    assert_eq!(all.summary.lines, narrow.summary.lines);
    assert!(narrow.summary.is_supported());

    let content_only =
        import_session(Agent::OpenHands, dir.path(), &options(EventKinds::CONTENT)).unwrap();
    let images: Vec<_> = content_only
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::Content(c) if c.kind == "image" => Some(&c.data),
            _ => None,
        })
        .collect();
    assert_eq!(
        images,
        vec![
            &json!({"type":"image","data":{"cache_prompt":true}}),
            &json!({"type":"image","data":{"cache_prompt":true}}),
        ]
    );
    assert!(
        content_only
            .events
            .iter()
            .any(|e| matches!(&e.value, Event::Content(c)
        if c.kind == "extended_content" && c.data == message))
    );
}

#[test]
fn unselected_cached_payload_does_not_validate_its_text_but_selected_projection_does() {
    for kind in ["MessageEvent", "ActionEvent"] {
        let dir = snapshot(json!(7));
        let body = json!([{"type":"text","text":5,"cache_prompt":false}]);
        let event = if kind == "MessageEvent" {
            json!({"kind":kind,"id":"bad","llm_message":{"role":"user","content":body}})
        } else {
            json!({"kind":kind,"id":"bad","thought":body,"tool_name":"mock"})
        };
        std::fs::write(
            dir.path().join("events/event-00001-00000001.json"),
            event.to_string(),
        )
        .unwrap();
        let result =
            import_session(Agent::OpenHands, dir.path(), &options(EventKinds::USAGE)).unwrap();
        assert_eq!(result.events.len(), 1);
        for include in [EventKinds::MESSAGE, EventKinds::CONTENT, EventKinds::ALL] {
            assert!(import_session(Agent::OpenHands, dir.path(), &options(include)).is_err());
        }
    }
}
