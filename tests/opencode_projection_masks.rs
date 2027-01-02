#[cfg(feature = "native-database")]
use agent_sessions::import_database;
use agent_sessions::{
    Agent, Event, EventKinds, ImportError, ImportedEvent, LineErrorKind, ReadError, ReadOptions,
    SessionImport, import_session_from,
};
use serde_json::{Value, json};

fn options(include: EventKinds) -> ReadOptions {
    ReadOptions {
        include,
        ..Default::default()
    }
}

fn part(status: &str, output: bool) -> Value {
    let mut block = json!({
        "type":"tool", "callID":format!("id-{status}"), "tool":"read",
        "state":{"status":status,"input":{"path":"synthetic"}}
    });
    if output && status == "completed" {
        block["state"]["output"] = json!("result");
    }
    if output && status == "error" {
        block["state"]["error"] = json!("diagnostic");
    }
    block
}

fn export(parts: &[Value], include: EventKinds) -> Result<SessionImport, ImportError> {
    let journal = json!({"info":{"id":"s"},"messages":[
        {"info":{"id":"a","sessionID":"s","role":"assistant","time":{"created":1700000000000_i64}},
         "parts":parts}
    ]});
    import_session_from(
        Agent::OpenCode,
        journal.to_string().as_bytes(),
        &options(include),
    )
}

fn calls(import: SessionImport) -> Vec<ImportedEvent> {
    assert!(import.summary.is_supported());
    import
        .events
        .into_iter()
        .filter(|e| matches!(e.value, Event::ToolCall(_)))
        .collect()
}

fn expect_missing_output(result: Result<SessionImport, ImportError>) {
    assert!(matches!(
        result,
        Err(ImportError::Read(ReadError::Format(
            LineErrorKind::MissingField("tool.output")
        )))
    ));
}

#[test]
fn call_only_export_does_not_validate_unselected_result_payload() {
    let complete =
        ["pending", "running", "completed", "error", "future-status"].map(|s| part(s, true));
    let missing =
        ["pending", "running", "completed", "error", "future-status"].map(|s| part(s, false));
    let expected = calls(export(&complete, EventKinds::ALL).unwrap());
    assert_eq!(expected.len(), 5);
    assert_eq!(
        calls(export(&complete, EventKinds::TOOL_CALL).unwrap()),
        expected
    );
    assert_eq!(
        calls(export(&missing, EventKinds::TOOL_CALL).unwrap()),
        expected
    );

    let terminal_results = export(&complete, EventKinds::TOOL_RESULT).unwrap();
    assert_eq!(terminal_results.events.len(), 2);
    assert!(
        matches!(&terminal_results.events[0].value,Event::ToolResult(r)
        if r.text=="result" && r.is_error==Some(false))
    );
    assert!(
        matches!(&terminal_results.events[1].value,Event::ToolResult(r)
        if r.text=="diagnostic" && r.is_error==Some(true))
    );

    for status in ["completed", "error"] {
        let missing = [part(status, false)];
        expect_missing_output(export(&missing, EventKinds::ALL));
        expect_missing_output(export(&missing, EventKinds::TOOL_RESULT));
        assert!(
            export(&missing, EventKinds::MESSAGE)
                .unwrap()
                .summary
                .is_supported()
        );
    }
}

#[test]
fn selected_call_and_common_state_remain_validated() {
    let mut valid_result = part("completed", true);
    valid_result.as_object_mut().unwrap().remove("tool");
    assert!(matches!(
        export(&[valid_result.clone()], EventKinds::TOOL_CALL),
        Err(ImportError::Read(ReadError::Format(
            LineErrorKind::MissingField("tool")
        )))
    ));
    let result = export(&[valid_result], EventKinds::TOOL_RESULT).unwrap();
    assert!(matches!(&result.events[0].value,Event::ToolResult(r)
        if r.text=="result" && r.is_error==Some(false)));

    let mut missing_state = part("completed", true);
    missing_state.as_object_mut().unwrap().remove("state");
    for include in [
        EventKinds::TOOL_CALL,
        EventKinds::TOOL_RESULT,
        EventKinds::ALL,
    ] {
        assert!(matches!(
            export(&[missing_state.clone()], include),
            Err(ImportError::Read(ReadError::Format(
                LineErrorKind::MissingField("tool.state")
            )))
        ));
    }
}

#[test]
fn malformed_common_tool_state_is_rejected_only_when_tools_are_selected() {
    for state in [
        json!(null),
        json!(false),
        json!(3),
        json!("pending"),
        json!([]),
    ] {
        let mut malformed = part("completed", true);
        malformed["state"] = state;
        let parts = [malformed];
        for include in [
            EventKinds::TOOL_CALL,
            EventKinds::TOOL_RESULT,
            EventKinds::ALL,
        ] {
            assert!(matches!(
                export(&parts, include),
                Err(ImportError::Read(ReadError::Format(LineErrorKind::InvalidField(field))))
                    if field == "tool.state"
            ));
        }
        for include in [EventKinds::MESSAGE, EventKinds::USAGE] {
            assert!(export(&parts, include).unwrap().summary.is_supported());
        }
    }
}

#[test]
fn malformed_selected_result_parts_remain_strict_but_scalar_outputs_are_retained() {
    let mut result = part("completed", true);
    let expected = calls(export(&[result.clone()], EventKinds::ALL).unwrap());
    result["state"]["output"] = json!([{"type":"text","text":7}]);
    assert_eq!(
        calls(export(&[result.clone()], EventKinds::TOOL_CALL).unwrap()),
        expected
    );
    for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
        assert!(matches!(
            export(&[result.clone()], include),
            Err(ImportError::Read(ReadError::Format(
                LineErrorKind::MissingField("text")
            )))
        ));
    }
    for output in [json!(null), json!(false), json!(7)] {
        result["state"]["output"] = output.clone();
        assert_eq!(
            calls(export(&[result.clone()], EventKinds::TOOL_CALL).unwrap()),
            expected
        );
        let import = export(&[result.clone()], EventKinds::TOOL_RESULT).unwrap();
        assert!(import.summary.is_supported());
        assert!(matches!(&import.events[0].value, Event::ToolResult(r)
            if r.output.as_ref()==Some(&output) && r.text.is_empty()));
    }
}

#[test]
#[cfg(feature = "native-database")]
fn zcode_database_call_only_keeps_identity_even_with_missing_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE session(id TEXT,directory TEXT,parent_id TEXT,title TEXT,time_created INTEGER);
        CREATE TABLE message(id TEXT,session_id TEXT,sequence INTEGER,data TEXT);
        CREATE TABLE part(id TEXT,message_id TEXT,session_id TEXT,sequence INTEGER,data TEXT);
        INSERT INTO session VALUES('s','fixture',NULL,'test',0);
        INSERT INTO message VALUES('a','s',1,'{\"role\":\"assistant\"}');").unwrap();
    for (i, status) in ["pending", "completed", "error", "future-status"]
        .into_iter()
        .enumerate()
    {
        db.execute(
            "INSERT INTO part VALUES(?1,'a','s',?2,?3)",
            rusqlite::params![status, i, part(status, true).to_string()],
        )
        .unwrap();
    }
    let read = |include| import_database(Agent::ZCode, &path, "s", &options(include));
    let expected = calls(read(EventKinds::ALL).unwrap());
    assert_eq!(expected.len(), 4);
    let results = read(EventKinds::TOOL_RESULT).unwrap();
    assert_eq!(results.events.len(), 2);
    assert!(matches!(&results.events[0].value,Event::ToolResult(r)
        if r.text=="result" && r.is_error==Some(false)));
    assert!(matches!(&results.events[1].value,Event::ToolResult(r)
        if r.text=="diagnostic" && r.is_error==Some(true)));
    for status in ["completed", "error"] {
        db.execute(
            "UPDATE part SET data=?1 WHERE id=?2",
            rusqlite::params![part(status, false).to_string(), status],
        )
        .unwrap();
    }
    assert_eq!(calls(read(EventKinds::TOOL_CALL).unwrap()), expected);
    expect_missing_output(read(EventKinds::TOOL_RESULT));
    expect_missing_output(read(EventKinds::ALL));
}
