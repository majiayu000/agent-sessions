use agent_sessions::{
    Agent, Event, EventKinds, ImportError, LineErrorKind, ReadError, ReadOptions,
    import_session_from,
};
use serde_json::json;
use std::io::Cursor;

#[test]
fn absent_and_null_metrics_do_not_create_usage_rows() {
    let snapshot = json!({"messages":[
        {"role":"user","content":"question"},
        {"role":"assistant","content":"partial","metrics":null},
        {"role":"assistant","id":"final","content":"answer","metrics":{"inputTokens":0,"outputTokens":3}}
    ]});
    for include in [EventKinds::ALL, EventKinds::USAGE] {
        let imported = import_session_from(
            Agent::ClineCli,
            Cursor::new(snapshot.to_string()),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        let usage: Vec<_> = imported
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::Usage(u) => Some(u),
                _ => None,
            })
            .collect();
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].dedup_key.as_deref(), Some("final"));
        assert_eq!(usage[0].counts.input, Some(0));
        assert_eq!(usage[0].counts.output, Some(3));
    }
}

#[test]
fn invalid_metrics_are_rejected_only_when_selected() {
    for metrics in [json!("unknown"), json!(false), json!([]), json!(1)] {
        let snapshot =
            json!({"messages":[{"role":"assistant","content":"answer","metrics":metrics}]});
        let read = |include| {
            import_session_from(
                Agent::ClineCli,
                Cursor::new(snapshot.to_string()),
                &ReadOptions {
                    include,
                    ..Default::default()
                },
            )
        };
        assert!(
            matches!(read(EventKinds::USAGE), Err(ImportError::Read(ReadError::Format(LineErrorKind::InvalidField(field)))) if field == "metrics")
        );
        let messages = read(EventKinds::MESSAGE).unwrap();
        assert!(
            matches!(&messages.events[..], [e] if matches!(&e.value, Event::Message(m) if m.text == "answer"))
        );
    }
}
