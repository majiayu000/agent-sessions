use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_session_from};
use serde_json::{Value, json};

#[test]
fn malformed_kimi_usage_is_only_rejected_when_selected() {
    for payload in [
        Value::Null,
        json!(false),
        json!(12),
        json!("bad"),
        json!([]),
    ] {
        let row = json!({"type":"usage.record","usage":payload}).to_string();
        for include in [EventKinds::ALL, EventKinds::USAGE] {
            let err = import_session_from(
                Agent::KimiCli,
                row.as_bytes(),
                &ReadOptions {
                    include,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(err.to_string().contains("InvalidField(\"usage\")"), "{err}");
        }
        let ignored = import_session_from(
            Agent::KimiCli,
            row.as_bytes(),
            &ReadOptions {
                include: EventKinds::MESSAGE,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(ignored.summary.is_supported());
        assert!(ignored.events.is_empty());
        assert_eq!(
            ignored.summary.ignored_types.get("kimi:v2:usage.record"),
            Some(&1)
        );
    }
}

#[test]
fn partial_kimi_usage_preserves_zero_and_unknown_counters() {
    let row = br#"{"type":"usage.record","usage":{"output":0}}"#;
    let imported = import_session_from(Agent::KimiCli, &row[..], &ReadOptions::default()).unwrap();
    assert!(imported.summary.is_supported());
    assert_eq!(imported.events.len(), 1);
    let Event::Usage(usage) = &imported.events[0].value else {
        panic!("expected one usage event");
    };
    assert_eq!(usage.counts.input, None);
    assert_eq!(usage.counts.output, Some(0));
}
