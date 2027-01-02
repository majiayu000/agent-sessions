use agent_sessions::{
    Agent, Event, EventKinds, ImportSource, ReadOptions, Role, ToolArgs, import_database,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const SCHEMA: &str = "
CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, directory TEXT, parent_id TEXT,time_created INTEGER);
CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT NOT NULL REFERENCES session_v2(id),type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
CREATE TABLE session_part(message_id TEXT NOT NULL REFERENCES session_message(id),session_id TEXT NOT NULL REFERENCES session_v2(id),ordinal INTEGER NOT NULL,type TEXT NOT NULL,call_id TEXT,data TEXT,PRIMARY KEY(message_id,ordinal));
INSERT INTO session_v2 VALUES('a','fixture','/a',NULL,1),('b','foreign','/b',NULL,1);
";
fn source(table: &str, key: &str) -> ImportSource {
    ImportSource::DatabaseRow {
        table: table.into(),
        key: key.into(),
    }
}
fn fixture(parts: &[Value], inline: &[Value], extra: &str, tokens: bool) -> tempfile::TempPath {
    let path = tempfile::NamedTempFile::new().unwrap().into_temp_path();
    let c = Connection::open(&path).unwrap();
    c.execute_batch(SCHEMA).unwrap();
    let mut data = json!({"model":{"id":"fixture"},"content":inline,"time":{"completed":2}});
    if tokens {
        data["tokens"] =
            json!({"input":100,"output":20,"reasoning":3,"cache":{"read":5,"write":2}});
    }
    c.execute(
        "INSERT INTO session_message VALUES('m','a','assistant',0,1,?1)",
        [data.to_string()],
    )
    .unwrap();
    for (i, p) in parts.iter().enumerate().rev() {
        c.execute(
            "INSERT INTO session_part VALUES('m','a',?1,?2,?3,?4)",
            params![
                i as i64,
                p["type"].as_str(),
                p["id"].as_str(),
                p.to_string()
            ],
        )
        .unwrap();
    }
    c.execute_batch(extra).unwrap();
    path
}
fn blocks(status: &str) -> Vec<Value> {
    let state = match status {
        "streaming" => json!({"status":status,"input":"partial input"}),
        "running" => json!({"status":status,"input":{"path":"fixture-only"}}),
        _ => json!({"status":status,"input":{},"content":[{"type":"text","text":"result"}],
            "error": (status=="error").then(||json!({"type":"Fixture","message":"error evidence"}))}),
    };
    vec![
        json!({"type":"text","text":"one"}),
        json!({"type":"reasoning","text":"private thought"}),
        json!({"type":"text","text":"二"}),
        json!({"type":"tool","id":"call","name":"fixture","state":state}),
    ]
}

#[test]
fn split_inline_and_identical_dual_project_once_with_mask_and_provenance() {
    let parts = blocks("completed");
    for (split, inline) in [
        (parts.as_slice(), &[][..]),
        (&[][..], parts.as_slice()),
        (parts.as_slice(), parts.as_slice()),
    ] {
        let path = fixture(split, inline, "", true);
        let before = std::fs::read(&path).unwrap();
        let full = import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).unwrap();
        assert!(
            full.summary.is_supported(),
            "{:?}",
            full.summary.unknown_types
        );
        let messages: Vec<_> = full
            .events
            .iter()
            .filter(|e| matches!(e.value, Event::Message(_)))
            .collect();
        assert_eq!(messages.len(), 1);
        let Event::Message(m) = &messages[0].value else {
            unreachable!()
        };
        assert_eq!(m.role, Role::Assistant);
        assert_eq!(m.text, "one\n二");
        assert_eq!(m.text_segments, [0..3, 4..7]);
        assert_eq!(m.parent_id, None);
        assert_eq!(messages[0].message_id.as_deref(), Some("m"));
        assert!(
            messages[0]
                .sources
                .contains(&source("session_message", "m"))
        );
        if !split.is_empty() {
            assert!(
                messages[0]
                    .sources
                    .contains(&source("session_part", "[\"m\",0]"))
            );
            assert!(
                messages[0]
                    .sources
                    .contains(&source("session_part", "[\"m\",2]"))
            );
        }
        let calls: Vec<_> = full
            .events
            .iter()
            .filter(|e| matches!(e.value, Event::ToolCall(_)))
            .collect();
        let results: Vec<_> = full
            .events
            .iter()
            .filter(|e| matches!(e.value, Event::ToolResult(_)))
            .collect();
        let usage: Vec<_> = full
            .events
            .iter()
            .filter(|e| matches!(e.value, Event::Usage(_)))
            .collect();
        assert_eq!((calls.len(), results.len(), usage.len()), (1, 1, 1));
        assert!(
            matches!(&calls[0].value,Event::ToolCall(c) if c.id.as_deref()==Some("call")&&c.name=="fixture")
        );
        assert!(
            matches!(&results[0].value,Event::ToolResult(r) if r.call_id.as_deref()==Some("call")&&r.is_error==Some(false)&&r.text=="result")
        );
        assert!(
            matches!(&usage[0].value,Event::Usage(u) if u.counts.input==Some(100)&&u.counts.output==Some(20)&&u.counts.reasoning==Some(3)&&u.counts.cache_read==Some(5)&&u.counts.cache_write==Some(2))
        );
        assert_eq!(usage[0].sources, [source("session_message", "m")]);
        for (mask, tag) in [
            (EventKinds::MESSAGE, "Message"),
            (EventKinds::TOOL_CALL, "ToolCall"),
            (EventKinds::TOOL_RESULT, "ToolResult"),
            (EventKinds::USAGE, "Usage"),
            (EventKinds::CONTENT, "Content"),
        ] {
            let view = import_database(
                Agent::OpenCode,
                &path,
                "a",
                &ReadOptions {
                    include: mask,
                    ..Default::default()
                },
            )
            .unwrap();
            let expected: Vec<_> = full
                .events
                .iter()
                .filter(|e| serde_json::to_value(&e.value).unwrap().get(tag).is_some())
                .cloned()
                .collect();
            assert_eq!(view.events, expected, "{tag}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn errors_running_and_streaming_never_invent_results_or_usage() {
    for status in ["error", "running", "streaming"] {
        let parts = blocks(status);
        let path = fixture(&parts, &[], "", false);
        let full = import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).unwrap();
        assert!(full.summary.is_supported());
        assert!(
            !full
                .events
                .iter()
                .any(|e| matches!(e.value, Event::Usage(_)))
        );
        let results: Vec<_> = full
            .events
            .iter()
            .filter_map(|e| {
                if let Event::ToolResult(r) = &e.value {
                    Some(r)
                } else {
                    None
                }
            })
            .collect();
        if status == "error" {
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].is_error, Some(true));
            assert!(
                results[0]
                    .output
                    .as_ref()
                    .unwrap()
                    .to_string()
                    .contains("error evidence")
            );
            assert!(
                results[0]
                    .output
                    .as_ref()
                    .unwrap()
                    .to_string()
                    .contains("result")
            );
        } else {
            assert!(results.is_empty());
        }
        if status == "streaming" {
            assert!(full.events.iter().any(|e|matches!(&e.value,Event::ToolCall(c) if c.arguments==ToolArgs::RawString("partial input".into()))));
        }
    }
}

#[test]
fn mismatched_and_conflicting_parts_are_never_silent() {
    let parts = blocks("completed");
    let path = fixture(
        &parts,
        &[],
        "INSERT INTO session_part VALUES('m','b',9,'text',NULL,'{\"type\":\"text\",\"text\":\"FOREIGN\"}');",
        true,
    );
    let out = import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).unwrap();
    assert!(!out.summary.is_supported());
    assert!(
        !serde_json::to_string(&out.events)
            .unwrap()
            .contains("FOREIGN")
    );
    let path = fixture(
        &parts,
        &[json!({"type":"text","text":"other answer"})],
        "",
        true,
    );
    let out = import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).unwrap();
    assert!(!out.summary.is_supported());
    assert!(!out.events.iter().any(|e| matches!(
        e.value,
        Event::Message(_) | Event::ToolCall(_) | Event::ToolResult(_)
    )));
    assert_eq!(
        out.events
            .iter()
            .filter(|e| matches!(e.value, Event::Usage(_)))
            .count(),
        1
    );
}

#[test]
fn unselected_part_payloads_and_selected_row_budgets_are_independent() {
    let path = fixture(
        &blocks("completed"),
        &[],
        "UPDATE session_part SET data='not-json' WHERE ordinal=3;",
        true,
    );
    let usage = ReadOptions {
        include: EventKinds::USAGE,
        ..Default::default()
    };
    let out = import_database(Agent::OpenCode, &path, "a", &usage).unwrap();
    assert_eq!(out.events.len(), 1);
    assert!(matches!(out.events[0].value, Event::Usage(_)));
    let meta = ReadOptions {
        include: EventKinds::META,
        ..Default::default()
    };
    assert!(import_database(Agent::OpenCode, &path, "a", &meta).is_ok());
    assert!(import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).is_err());
    Connection::open(&path).unwrap().execute(
        "UPDATE session_part SET data=?1 WHERE ordinal=3",
        [json!({"type":"tool","id":"call","name":"fixture","state":{"status":"running","input":"x".repeat(2048)}}).to_string()],
    ).unwrap();
    let tight = ReadOptions {
        max_line_bytes: Some(1024),
        ..usage
    };
    assert!(import_database(Agent::OpenCode, &path, "a", &tight).is_err());
}

#[test]
fn tool_terminal_state_must_not_be_inferred_from_timestamp_or_executed() {
    for (state, expected) in [
        (json!({"status":"running","input":{}}), None),
        (json!({"status":"unknown","input":{}}), None),
        (
            json!({"status":"completed","input":{},"error":{"message":"conflict"},"content":[]}),
            None,
        ),
        (
            json!({"status":"completed","input":{},"content":false}),
            None,
        ),
        (
            json!({"status":"completed","input":{},"content":[]}),
            Some(false),
        ),
        (
            json!({"status":"error","input":{},"error":{"message":"failed"}}),
            Some(true),
        ),
    ] {
        let parts = [
            json!({"type":"text","text":"known"}),
            json!({
                "type":"tool","id":"call","name":"fixture","executed":false,
                "time":{"created":3,"completed":4},"state":state,
            }),
        ];
        let path = fixture(&parts, &[], "", false);
        let out = import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).unwrap();
        let typed: Vec<_> = out
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::Message(_) => Some("message"),
                Event::ToolCall(_) => Some("call"),
                Event::ToolResult(_) => Some("result"),
                _ => None,
            })
            .collect();
        assert_eq!(typed.first().copied(), Some("message"));
        let results: Vec<_> = out
            .events
            .iter()
            .filter(|e| matches!(e.value, Event::ToolResult(_)))
            .collect();
        match expected {
            None => {
                assert!(results.is_empty());
                if state["status"] != "running" {
                    assert!(!out.summary.is_supported());
                }
            }
            Some(error) => {
                assert_eq!(typed, ["message", "call", "result"]);
                assert_eq!(results.len(), 1);
                assert_eq!(results[0].at.unwrap().as_millisecond(), 4);
                assert!(
                    matches!(&results[0].value,Event::ToolResult(r) if r.is_error==Some(error))
                );
            }
        }
    }
}

#[test]
fn recorded_partial_usage_does_not_attest_step_completion() {
    let path = fixture(&blocks("running"), &[], "", true);
    let connection = Connection::open(&path).unwrap();
    connection.execute(
        "UPDATE session_message SET data=json_set(json_remove(data,'$.time.completed'),'$.finish','stop')",
        [],
    ).unwrap();
    let all = import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).unwrap();
    assert!(all.events.iter().any(
        |e| matches!(&e.value,Event::Usage(u) if u.counts.input==Some(100)&&u.stop_reason.is_none())
    ));
    assert!(
        !all.events
            .iter()
            .any(|e| matches!(e.value, Event::ToolResult(_)))
    );
}

#[test]
fn repeated_borrowed_traversals_preserve_text_order_tool_identity_and_masks() {
    let mut parts = Vec::new();
    for i in 0..128 {
        parts.push(json!({"type":"text","text":format!("part{i}")}));
        parts.push(json!({"type":"reasoning","text":"not message text"}));
        parts.push(json!({"type":"tool","id":format!("id{i}"),"name":"fixture",
            "state":{"status":"completed","input":{"i":i},"content":[{"type":"text","text":format!("result{i}")}]}}));
    }
    // A later duplicate invalidates both typed tool records, not the text
    // segments or the order of the other tools.
    parts.push(parts[2].clone());
    for (split, inline) in [
        (parts.as_slice(), &[][..]),
        (&[][..], parts.as_slice()),
        (parts.as_slice(), parts.as_slice()),
    ] {
        let path = fixture(split, inline, "", true);
        let before = std::fs::read(&path).unwrap();
        let full = import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).unwrap();
        let text = (0..128)
            .map(|i| format!("part{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let messages: Vec<_> = full
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::Message(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text, text);
        assert_eq!(messages[0].text_segments.len(), 128);
        for (i, range) in messages[0].text_segments.iter().enumerate() {
            assert_eq!(&text[range.clone()], format!("part{i}"));
        }
        let calls: Vec<_> = full
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::ToolCall(c) => c.id.as_deref(),
                _ => None,
            })
            .collect();
        let results: Vec<_> = full
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::ToolResult(r) => r.call_id.as_deref(),
                _ => None,
            })
            .collect();
        let expected: Vec<_> = (1..128).map(|i| format!("id{i}")).collect();
        assert_eq!(calls, expected);
        assert_eq!(results, expected);
        assert_eq!(
            full.summary.unknown_types.get("opencode:tool:ambiguous_id"),
            Some(&2)
        );
        for (mask, tag) in [
            (EventKinds::MESSAGE, "Message"),
            (EventKinds::TOOL_CALL, "ToolCall"),
            (EventKinds::TOOL_RESULT, "ToolResult"),
            (EventKinds::USAGE, "Usage"),
            (EventKinds::CONTENT, "Content"),
        ] {
            let view = import_database(
                Agent::OpenCode,
                &path,
                "a",
                &ReadOptions {
                    include: mask,
                    ..Default::default()
                },
            )
            .unwrap();
            let expected: Vec<_> = full
                .events
                .iter()
                .filter(|e| serde_json::to_value(&e.value).unwrap().get(tag).is_some())
                .cloned()
                .collect();
            assert_eq!(view.events, expected, "{tag}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
