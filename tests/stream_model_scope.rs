use agent_sessions::{Agent, Event, EventKinds, Located, ReadOptions, read_from};

fn read(agent: Agent, rows: &str, include: EventKinds) -> Vec<Located<Event>> {
    let opts = ReadOptions {
        include,
        ..Default::default()
    };
    let mut reader = read_from(agent, rows.as_bytes(), &opts).unwrap();
    let events = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
    assert!(reader.finish().is_supported());
    events
}

fn check_usage(agent: Agent, rows: &str, expected: &[(&str, Option<&str>, u64)]) {
    let full: Vec<_> = read(agent, rows, EventKinds::ALL)
        .into_iter()
        .filter(|e| matches!(e.value, Event::Usage(_)))
        .collect();
    let selected = read(agent, rows, EventKinds::USAGE);
    assert_eq!(selected, full);
    let observed: Vec<_> = selected
        .iter()
        .map(|e| {
            let Event::Usage(u) = &e.value else {
                unreachable!()
            };
            (
                e.session_id.as_deref().unwrap(),
                u.model.as_deref(),
                u.counts.input.unwrap(),
            )
        })
        .collect();
    assert_eq!(observed, expected);
}

#[test]
fn qwen_system_boundary_scopes_metadata_and_usage() {
    let rows = r#"{"type":"system","model":"first"}
{"type":"assistant","sessionId":"a","message":{"parts":[]},"usageMetadata":{"promptTokenCount":1}}
{"type":"system","sessionId":"a"}
{"type":"assistant","message":{"parts":[]},"usageMetadata":{"promptTokenCount":2}}
{"type":"system","sessionId":"b"}
{"type":"assistant","message":{"parts":[]},"usageMetadata":{"promptTokenCount":3}}
{"type":"assistant","sessionId":"c","model":"next","message":{"parts":[]},"usageMetadata":{"promptTokenCount":4}}
"#;
    check_usage(
        Agent::QwenCode,
        rows,
        &[
            ("a", Some("first"), 1),
            ("a", Some("first"), 2),
            ("b", None, 3),
            ("c", Some("next"), 4),
        ],
    );
    let events = read(Agent::QwenCode, rows, EventKinds::META);
    assert_eq!(events.len(), 7);
    for e in &events[4..6] {
        assert!(
            matches!(&e.value, Event::Meta(m) if m.session_id.as_deref() == Some("b") && m.model.is_none())
        );
    }
}

#[test]
fn pi_session_header_scopes_inherited_usage() {
    let rows = r#"{"type":"session","id":"a"}
{"type":"model_change","modelId":"first"}
{"type":"session","id":"a"}
{"type":"message","message":{"role":"assistant","content":"ok","usage":{"input":1}}}
{"type":"session","id":"b"}
{"type":"compaction","summary":"note","usage":{"input":2}}
{"type":"message","message":{"role":"assistant","content":"ok","usage":{"input":3}}}
{"type":"message","message":{"role":"assistant","model":"explicit","content":"ok","usage":{"input":4}}}
"#;
    check_usage(
        Agent::Pi,
        rows,
        &[
            ("a", Some("first"), 1),
            ("b", None, 2),
            ("b", None, 3),
            ("b", Some("explicit"), 4),
        ],
    );
}

#[test]
fn copilot_switch_without_selected_model_drops_previous_metadata() {
    let rows = r#"{"type":"session.start","data":{"sessionId":"a","selectedModel":"first"}}
{"type":"session.resume","data":{"sessionId":"a"}}
{"type":"session.context_changed","data":{"sessionId":"b"}}
{"type":"session.resume","data":{}}
{"type":"session.start","data":{"sessionId":"c","model":"next"}}
"#;
    let events = read(Agent::CopilotCli, rows, EventKinds::META);
    let models: Vec<_> = events
        .iter()
        .map(|e| {
            let Event::Meta(m) = &e.value else {
                unreachable!()
            };
            (m.session_id.as_deref().unwrap(), m.model.as_deref())
        })
        .collect();
    assert_eq!(
        models,
        [
            ("a", Some("first")),
            ("a", Some("first")),
            ("b", None),
            ("b", None),
            ("c", Some("next")),
        ]
    );
}
