use agent_sessions::{Agent, Event, EventKinds, ReadOptions, read_from};
use serde_json::{Value, json};

fn check(agent: Agent, rows: &[Value], expected: &[Option<&str>]) {
    let source = rows
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let opts = ReadOptions {
        include: EventKinds::META.union(EventKinds::USAGE),
        ..Default::default()
    };
    let mut reader = read_from(agent, source.as_bytes(), &opts).unwrap();
    let mut meta = Vec::new();
    let mut usage = Vec::new();
    for event in reader.by_ref() {
        let event = event.unwrap();
        // Only message envelopes have a native message ID in these fixtures.
        if event.message_id.is_some() {
            match event.value {
                Event::Meta(m) => meta.push(m.model),
                Event::Usage(u) => usage.push(u.model),
                _ => {}
            }
        }
    }
    assert!(reader.finish().is_supported());
    let expected: Vec<_> = expected.iter().map(|m| m.map(str::to_owned)).collect();
    assert_eq!(meta, expected, "{agent:?} metadata");
    assert_eq!(usage, expected, "{agent:?} usage");
}

fn sample(id: &str, session: Option<(&str, &str)>, model: Option<&str>) -> Value {
    let mut row = json!({
        "type": "assistant",
        "message": {"id": id, "content": "ok", "usage": {"input_tokens": 2}}
    });
    if let Some((key, value)) = session {
        row[key] = json!(value);
    }
    if let Some(model) = model {
        row["message"]["model"] = json!(model);
    }
    row
}

#[test]
fn model_context_ends_on_a_known_session_change() {
    for agent in [Agent::IFlow, Agent::CodeBuddy, Agent::Qoder] {
        let rows = [
            sample("1", None, Some("first")),
            sample("2", Some(("sessionId", "a")), None),
            sample("3", Some(("session_id", "a")), None),
            sample("4", Some(("sessionId", "b")), None),
            sample("5", None, None),
            sample("6", None, Some("second")),
            sample("7", Some(("session_id", "c")), Some("third")),
        ];
        check(
            agent,
            &rows,
            &[
                Some("first"),
                Some("first"),
                Some("first"),
                None,
                None,
                Some("second"),
                Some("third"),
            ],
        );
    }
}

#[test]
fn metadata_only_session_switch_cannot_relabel_later_usage() {
    for agent in [Agent::IFlow, Agent::CodeBuddy, Agent::Qoder] {
        let rows = [
            sample("1", Some(("sessionId", "a")), Some("first")),
            json!({"type":"system","sessionId":"b"}),
            sample("2", None, None),
        ];
        check(agent, &rows, &[Some("first"), None]);
    }
}
