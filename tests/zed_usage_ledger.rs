use agent_sessions::{Agent, Event, EventKinds, ImportSource, ReadOptions, import_session_from};
use serde_json::{Value, json};

fn read(
    row: &Value,
    include: EventKinds,
) -> Result<agent_sessions::SessionImport, agent_sessions::ImportError> {
    let input = row.to_string();
    import_session_from(
        Agent::Zed,
        input.as_bytes(),
        &ReadOptions {
            include,
            ..Default::default()
        },
    )
}

#[test]
fn malformed_zed_ledgers_fail_only_when_usage_is_selected() {
    for bad in [json!(false), json!(7), json!("usage"), json!([{}])] {
        let rows = [
            json!({"messages":[],"request_token_usage":bad}),
            json!({"messages":[],"request_token_usage":{"r":bad}}),
        ];
        for row in rows {
            for include in [EventKinds::USAGE, EventKinds::ALL] {
                let err = read(&row, include).unwrap_err();
                assert!(err.to_string().contains("request_token_usage"));
            }
            assert!(
                read(&row, EventKinds::MESSAGE)
                    .unwrap()
                    .summary
                    .is_supported()
            );
        }
    }
    let null_entry = json!({"messages":[],"request_token_usage":{"r":null}});
    assert!(read(&null_entry, EventKinds::USAGE).is_err());
}

#[test]
fn zed_absent_empty_and_valid_ledgers_keep_their_meaning() {
    for row in [
        json!({"messages":[]}),
        json!({"messages":[],"request_token_usage":null}),
        json!({"messages":[],"request_token_usage":{}}),
    ] {
        let result = read(&row, EventKinds::USAGE).unwrap();
        assert!(result.summary.is_supported());
        assert!(result.events.is_empty());
    }
    let row = json!({
        "messages":[],
        "request_token_usage":{"r/~":{"input_tokens":0,"output_tokens":3}},
        "cumulative_token_usage":{"input_tokens":90}
    });
    let result = read(&row, EventKinds::USAGE).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(result.events.len(), 1);
    let event = &result.events[0];
    assert_eq!(
        event.sources,
        [ImportSource::JsonPointer(
            "/request_token_usage/r~1~0".into()
        )]
    );
    let Event::Usage(usage) = &event.value else {
        panic!("usage")
    };
    assert_eq!(usage.dedup_key.as_deref(), Some("r/~"));
    assert_eq!(usage.counts.input, Some(0));
    assert_eq!(usage.counts.output, Some(3));
}
