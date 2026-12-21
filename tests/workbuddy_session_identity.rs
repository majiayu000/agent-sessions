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
