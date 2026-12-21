use agent_sessions::{Agent, Event, ReadOptions, import_session_from};

#[test]
fn copilot_null_context_uses_legacy_top_level_fields() {
    let log = r#"{"type":"session.start","data":{"sessionId":"synthetic","context":null,"cwd":"/demo","branch":"main"}}
{"type":"session.context_changed","data":{"context":{"cwd":"/new","branch":"topic"},"cwd":"/stale","branch":"stale"}}
{"type":"session.resume","data":{"cwd":"/resume","branch":"resume"}}
"#;
    let result =
        import_session_from(Agent::CopilotCli, log.as_bytes(), &ReadOptions::default()).unwrap();
    let metadata: Vec<_> = result
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::Meta(m) => Some((m.cwd.as_deref(), m.git_branch.as_deref())),
            _ => None,
        })
        .collect();
    assert_eq!(
        metadata,
        [
            (Some("/demo"), Some("main")),
            (Some("/new"), Some("topic")),
            (Some("/resume"), Some("resume")),
        ]
    );
}
