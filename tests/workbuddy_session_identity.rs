use agent_sessions::{Agent, Event, ReadOptions, import_session_from};

#[test]
fn workbuddy_blank_session_id_does_not_erase_known_identity() {
    let log = r#"{"type":"message","role":"user","content":"one","sessionId":"first"}
{"type":"message","role":"assistant","content":"two","sessionId":" \t "}
{"type":"message","role":"user","content":"three"}
{"type":"message","role":"assistant","content":"four","sessionId":"next"}
"#;
    let imported =
        import_session_from(Agent::WorkBuddy, log.as_bytes(), &ReadOptions::default()).unwrap();
    let ids = imported
        .events
        .iter()
        .filter_map(|event| match &event.value {
            Event::Meta(meta) => meta.session_id.as_deref(),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(ids, ["first", "first", "first", "next"]);
}

#[test]
fn workbuddy_model_is_scoped_to_the_known_session() {
    let log = r#"{"type":"ai-title","providerData":{"model":"model-a"}}
{"type":"ai-title","sessionId":"a"}
{"type":"ai-title","sessionId":"a"}
{"type":"ai-title","sessionId":" "}
{"type":"ai-title","sessionId":"b"}
{"type":"ai-title","providerData":{"model":" "}}
{"type":"ai-title","providerData":{"model":"model-b"}}
{"type":"ai-title","sessionId":"c","providerData":{"model":"model-c"}}
"#;
    let imported =
        import_session_from(Agent::WorkBuddy, log.as_bytes(), &ReadOptions::default()).unwrap();
    let actual = imported
        .events
        .iter()
        .filter_map(|event| match &event.value {
            Event::Meta(meta) => Some((meta.session_id.as_deref(), meta.model.as_deref())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        [
            (None, Some("model-a")),
            (Some("a"), Some("model-a")),
            (Some("a"), Some("model-a")),
            (Some("a"), Some("model-a")),
            (Some("b"), None),
            (Some("b"), None),
            (Some("b"), Some("model-b")),
            (Some("c"), Some("model-c")),
        ]
    );
}
