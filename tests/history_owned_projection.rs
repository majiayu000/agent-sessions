use agent_sessions::*;
use serde_json::{Value, json};
use std::io::Cursor;

#[test]
fn history_reader_matches_borrowed_entry_for_string_and_field_variants() {
    let vals = [
        Value::Null,
        json!(""),
        json!("α\\/\n文字"),
        json!(false),
        json!(42),
        json!({"nested":"text"}),
        json!(["row"]),
    ];
    for (agent, id, text, time) in [
        (Agent::ClaudeCode, "sessionId", "display", "timestamp"),
        (Agent::Codex, "session_id", "text", "ts"),
    ] {
        for strict_fields in [false, true] {
            let options = HistoryOptions {
                strict_fields,
                ..Default::default()
            };
            let mut controls = vec![json!({}), Value::Null, json!(["row"])];
            for a in &vals {
                for b in &vals {
                    for c in &vals {
                        controls.push(json!({id:a,text:b,"project":c,time:1}));
                    }
                }
            }
            for ts in [
                json!(null),
                json!(i64::MAX),
                json!(i64::MIN),
                json!(-1),
                json!(1.5),
                json!("1"),
            ] {
                controls.push(json!({id:"s",text:"t","project":"p",time:ts}));
            }
            for value in controls {
                let baseline = history_entry(agent, &value, strict_fields);
                let encoded = value.to_string();
                let mut reader = read_history_from(agent, Cursor::new(encoded), &options).unwrap();
                let row = reader.next().unwrap();
                match (baseline, row) {
                    (Ok(expected), Ok(actual)) => {
                        assert_eq!(actual.session_id, expected.session_id);
                        assert_eq!(actual.at, expected.at);
                        assert_eq!(actual.value, expected);
                    }
                    (Err(expected), Err(StreamError::Line { kind, .. })) => {
                        assert_eq!(kind, expected)
                    }
                    other => panic!("unexpected outcome: {other:?}"),
                }
                assert!(reader.next().is_none());
            }
        }
    }
}
