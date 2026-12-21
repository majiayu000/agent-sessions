use agent_sessions::{Agent, Event, EventKinds, ReadOptions, read_from};
use serde_json::json;
use std::io::Cursor;

#[test]
fn workbuddy_message_projection_preserves_event_identity() {
    let id = "s".repeat(128 * 1024);
    let m = "m".repeat(128 * 1024);
    let data = [
        json!({"type":"message","role":"user","content":"one","sessionId":id,"providerData":{"model":m}}).to_string(),
        json!({"type":"message","role":"assistant","content":"two"}).to_string(),
        json!({"type":"message","role":"user","content":"three"}).to_string(),
    ].join("\n");
    let read = |include| {
        let opts = ReadOptions {
            include,
            ..Default::default()
        };
        let mut reader = read_from(Agent::WorkBuddy, Cursor::new(data.as_bytes()), &opts).unwrap();
        let events = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
        assert!(reader.finish().is_supported());
        events
    };
    let messages = read(EventKinds::MESSAGE);
    let all = read(EventKinds::META.union(EventKinds::MESSAGE));
    let mut metas = 0;
    let expected = all
        .into_iter()
        .filter(|e| {
            if let Event::Meta(meta) = &e.value {
                assert_eq!(meta.session_id.as_deref(), Some(id.as_str()));
                assert_eq!(meta.model.as_deref(), Some(m.as_str()));
                metas += 1;
                false
            } else {
                true
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(metas, 3);
    assert_eq!(messages, expected);
    assert_eq!(messages.len(), 3);
}

#[test]
fn workbuddy_blank_model_does_not_replace_known_model() {
    let data = [
        json!({"type":"message","role":"user","content":"one","providerData":{"model":"known"}}),
        json!({"type":"message","role":"assistant","content":"two","providerData":{"model":" \t "}}),
        json!({"type":"message","role":"user","content":"three","providerData":{"model":"replacement"}}),
    ].map(|event| event.to_string()).join("\n");
    let reader = read_from(
        Agent::WorkBuddy,
        Cursor::new(data.as_bytes()),
        &ReadOptions::default(),
    )
    .unwrap();
    let models = reader
        .filter_map(|event| match event.unwrap().value {
            Event::Meta(meta) => meta.model,
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(models, ["known", "known", "replacement"]);
}
