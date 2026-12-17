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
        dir.path().join("events/event-00000-msg.json"),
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
