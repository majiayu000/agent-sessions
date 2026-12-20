//! Old and current Qoder envelopes use the same Anthropic-style content.
use agent_sessions::{Agent, Event, EventKinds, ReadOptions, Role, import_session_from};

const JOURNAL: &str = r#"{"role":"user","uuid":"old","sessionId":"synthetic","message":{"content":" Old 记录 "}}
{"type":"assistant","role":"user","parentUuid":"old","uuid":"new","sessionId":"synthetic","message":{"id":"response","model":"mock","content":[{"type":"text","text":" new "},{"type":"tool_use","id":"lookup","name":"lookup","input":{"key":"v"}}],"usage":{"input_tokens":11,"output_tokens":0}}}
"#;

#[test]
fn qoder_projects_roles_without_needing_nested_role_fields() {
    for include in [EventKinds::ALL, EventKinds::MESSAGE, EventKinds::USAGE] {
        let result = import_session_from(
            Agent::Qoder,
            JOURNAL.as_bytes(),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.summary.is_supported());
        assert!(result.events.iter().all(|event| {
            event.session_id.as_deref() == Some("synthetic") && event.sources.len() == 1
        }));
        if include.contains(EventKinds::MESSAGE) {
            let messages: Vec<_> = result
                .events
                .iter()
                .filter_map(|e| match &e.value {
                    Event::Message(m) => Some((m.role, m.text.as_str(), m.parent_id.as_deref())),
                    _ => None,
                })
                .collect();
            assert_eq!(
                messages,
                [
                    (Role::User, " Old 记录 ", None),
                    (Role::Assistant, " new ", Some("old"))
                ]
            );
        }
        if include.contains(EventKinds::TOOL_CALL) {
            assert!(result.events.iter().any(
                |e| matches!(&e.value, Event::ToolCall(v) if v.id.as_deref()==Some("lookup"))
            ));
        }
        if include.contains(EventKinds::USAGE) {
            assert!(result.events.iter().any(|e| matches!(&e.value, Event::Usage(u) if u.counts.input==Some(11) && u.counts.output==Some(0))));
        }
    }
}

#[test]
fn qoder_still_rejects_nonobject_messages() {
    for line in [
        r#"{"role":"user","message":null}"#,
        r#"{"type":"assistant","message":"not an object"}"#,
        r#"{"role":"user"}"#,
    ] {
        let error = import_session_from(Agent::Qoder, line.as_bytes(), &ReadOptions::default())
            .unwrap_err();
        assert!(
            error.to_string().contains("InvalidField(\"message\")"),
            "{error}"
        );
    }
}

#[test]
fn qoder_null_type_uses_the_legacy_role() {
    let line = r#"{"type":null,"role":"user","message":{"content":"hello"}}"#;
    let result =
        import_session_from(Agent::Qoder, line.as_bytes(), &ReadOptions::default()).unwrap();
    assert!(result.events.iter().any(
        |event| matches!(&event.value, Event::Message(m) if m.role == Role::User && m.text == "hello")
    ));
    let malformed = r#"{"type":17,"role":"user","message":{"content":"hello"}}"#;
    let error = import_session_from(Agent::Qoder, malformed.as_bytes(), &ReadOptions::default())
        .unwrap_err();
    assert!(error.to_string().contains("MissingField(\"type or role\")"));
}
