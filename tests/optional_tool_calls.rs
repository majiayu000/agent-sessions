#[cfg(feature = "native-database")]
use agent_sessions::import_database;
use agent_sessions::{
    Agent, Event, EventKinds, ImportError, LineErrorKind, ReadError, ReadOptions, SessionImport,
    ToolArgs, import_session_from,
};
use serde_json::{Value, json};
use std::io::Cursor;

fn export(row: Value, include: EventKinds) -> Result<SessionImport, ImportError> {
    let data = json!({"session_id":"s", "messages":[row]});
    import_session_from(
        Agent::Hermes,
        Cursor::new(data.to_string()),
        &ReadOptions {
            include,
            ..Default::default()
        },
    )
}

#[test]
fn null_lists_are_absent_not_invalid_or_phantom_calls() {
    let message = json!({"role":"assistant","content":"hello","reasoning_content":"note"});
    for include in [EventKinds::ALL, EventKinds::TOOL_CALL, EventKinds::MESSAGE] {
        let expected = export(message.clone(), include).unwrap();
        for key in ["tool_calls", "toolCalls"] {
            let mut row = message.clone();
            row[key] = Value::Null;
            let snapshot = export(row, include).unwrap();
            assert!(snapshot.summary.is_supported());
            assert_eq!(snapshot.events, expected.events);
        }
    }
}

fn call(id: &str) -> Value {
    json!({"id":id,"function":{"name":"lookup","arguments":"{}"}})
}

#[test]
fn first_non_null_list_wins_without_merging_aliases() {
    for (primary, expected) in [(Value::Null, "camel"), (json!([call("snake")]), "snake")] {
        let row = json!({"role":"assistant","content":null,"tool_calls":primary,
            "toolCalls":[call("camel")],"reasoning":"note"});
        let snapshot = export(row, EventKinds::ALL).unwrap();
        let calls = snapshot
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::ToolCall(c) => Some(c),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id.as_deref(), Some(expected));
        assert_eq!(calls[0].arguments, ToolArgs::RawString("{}".into()));
        assert!(
            matches!(&snapshot.events.last().unwrap().value,Event::Content(c) if c.kind=="reasoning")
        );
    }
}

#[test]
fn non_null_wrong_shapes_still_fail_only_when_selected() {
    for value in [json!({}), json!(""), json!(false)] {
        let row = json!({"role":"assistant","content":"text","tool_calls":value,
            "toolCalls":[call("fallback")]});
        assert!(matches!(export(row.clone(), EventKinds::TOOL_CALL),
            Err(ImportError::Read(ReadError::Format(LineErrorKind::InvalidField(field)))) if field=="tool_calls"));
        let message = export(row, EventKinds::MESSAGE).unwrap();
        assert!(matches!(&message.events[0].value,Event::Message(m) if m.text=="text"));
    }
}

#[test]
#[cfg(feature = "native-database")]
fn hermes_exports_match_sqlite_nulls() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        r#"
        CREATE TABLE sessions(id TEXT,model TEXT,cwd TEXT,parent_session_id TEXT);
        CREATE TABLE messages(id INTEGER,session_id TEXT,role TEXT,content TEXT,
            tool_call_id TEXT,tool_calls TEXT,timestamp REAL);
        INSERT INTO sessions VALUES('s',NULL,NULL,NULL);
        INSERT INTO messages VALUES(1,'s','assistant','answer',NULL,'null',NULL);
    "#,
    )
    .unwrap();
    drop(db);
    let sqlite = import_database(Agent::Hermes, &path, "s", &ReadOptions::default()).unwrap();
    assert!(sqlite.summary.is_supported());
    let document = export(
        json!({"role":"assistant","content":"answer","tool_calls":null}),
        EventKinds::ALL,
    )
    .unwrap();
    let events = |s: SessionImport| s.events.into_iter().map(|e| e.value).collect::<Vec<_>>();
    assert_eq!(events(document), events(sqlite));
}

#[test]
fn empty_primary_list_is_not_a_missing_list() {
    let row = json!({"role":"assistant","content":"reply","tool_calls":[],
        "toolCalls":[call("not-selected")]});
    let snapshot = export(row, EventKinds::TOOL_CALL).unwrap();
    assert!(snapshot.summary.is_supported());
    assert!(snapshot.events.is_empty());
}
