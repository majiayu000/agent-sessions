//! Native database fixture tests for this integration suite.
use super::*;

#[test]
fn sqlite_opencode_read_only_snapshot_and_native_row_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("opencode.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE session(id TEXT,title TEXT,directory TEXT,parent_id TEXT,time_created INTEGER); CREATE TABLE message(id TEXT,session_id TEXT,time_created INTEGER,data TEXT); CREATE TABLE part(id TEXT,message_id TEXT,session_id TEXT,time_created INTEGER,data TEXT);").unwrap();
    conn.execute(
        "INSERT INTO session VALUES('s','test','/synthetic',NULL,1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES('m','s',1,?1)",
        [json!({"role":"user","time":{"created":1700000000123_i64}}).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES('p','m','s',1,?1)",
        [json!({"type":"text","text":"request"}).to_string()],
    )
    .unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    let opts = ReadOptions::default();
    assert_eq!(
        list_database_sessions(Agent::OpenCode, &path, &opts).unwrap()[0].id,
        "s"
    );
    let result = import_database(Agent::OpenCode, &path, "s", &opts).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(texts(&result), vec![(Role::User, "request")]);
    let message = result
        .events
        .iter()
        .find(|e| matches!(e.value, Event::Message(_)))
        .unwrap();
    assert_eq!(message.sources.len(), 2);
    assert_eq!(before, std::fs::read(&path).unwrap());
    assert!(import_database(Agent::OpenCode, &path, "missing", &opts).is_err());
    let absent = dir.path().join("missing.db");
    assert!(import_database(Agent::OpenCode, &absent, "s", &opts).is_err());
    assert!(!absent.exists());
    assert!(
        import_database(
            Agent::OpenCode,
            &path,
            "s",
            &ReadOptions {
                max_line_bytes: Some(2),
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn sqlite_cursor_respects_header_order_and_flags_unparsed_tools() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.vscdb");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE cursorDiskKV(key TEXT PRIMARY KEY,value BLOB)")
        .unwrap();
    for (key, value) in [
        (
            "composerData:c",
            json!({"fullConversationHeadersOnly":[{"bubbleId":"u","type":1},{"bubbleId":"a","type":2}]}),
        ),
        (
            "bubbleId:c:u",
            json!({"bubbleId":"u","type":1,"text":"request","createdAt":1700000000123_i64}),
        ),
        (
            "bubbleId:c:a",
            json!({"bubbleId":"a","type":2,"text":"answer","thinking":{"text":"Cursor 思考","signature":"native"},"toolFormerData":{"synthetic":true}}),
        ),
    ] {
        c.execute(
            "INSERT INTO cursorDiskKV VALUES(?1,?2)",
            rusqlite::params![key, value.to_string()],
        )
        .unwrap();
    }
    drop(c);
    let result = import_database(Agent::Cursor, &path, "c", &ReadOptions::default()).unwrap();
    assert_eq!(
        texts(&result),
        vec![(Role::User, "request"), (Role::Assistant, "answer")]
    );
    assert!(!result.summary.is_supported());
    assert_eq!(result.summary.unknown_types["cursor:tool-payload"], 1);
    assert!(result.events.iter().any(|e|matches!(&e.value,Event::Content(c) if c.kind=="thinking" && c.data["signature"]=="native")));
}

#[test]
fn sqlite_goose_native_schema_and_optional_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE sessions(id TEXT,name TEXT,working_dir TEXT,created_at TEXT);CREATE TABLE messages(id INTEGER,message_id TEXT,session_id TEXT,role TEXT,created_timestamp INTEGER,content_json TEXT,metadata_json TEXT);INSERT INTO sessions VALUES('s','test','/synthetic','2026-01-01');").unwrap();
    c.execute(
        "INSERT INTO messages VALUES(1,'m','s','user',1700000000,?1,NULL)",
        [json!([{"type":"text","text":"request"}]).to_string()],
    )
    .unwrap();
    drop(c);
    let result = import_database(Agent::Goose, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(texts(&result), vec![(Role::User, "request")]);
}

#[test]
fn cursor_observed_iso_timestamp_and_tool_former_payload() {
    // The public native shape was observed locally; all values here are synthetic.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.vscdb");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE cursorDiskKV(key TEXT PRIMARY KEY,value BLOB)")
        .unwrap();
    for (key, value) in [
        (
            "composerData:c",
            json!({"fullConversationHeadersOnly":[{"bubbleId":"a","type":2}]}),
        ),
        (
            "bubbleId:c:a",
            json!({"bubbleId":"a","type":2,"text":"answer","timestamp":"2026-01-01T00:00:00.999Z","created_at":null,"createdAt":"2026-01-01T00:00:00.123Z","toolFormerData":{"toolCallId":"t","status":"completed","name":"read_file","rawArgs":"{\"path\":\"demo\"}","result":"done"}}),
        ),
    ] {
        c.execute(
            "INSERT INTO cursorDiskKV VALUES(?1,?2)",
            rusqlite::params![key, value.to_string()],
        )
        .unwrap();
    }
    drop(c);
    let result = import_database(Agent::Cursor, &path, "c", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(tools(&result), vec!["read_file"]);
    assert_eq!(
        result
            .events
            .iter()
            .find(|e| matches!(e.value, Event::Message(_)))
            .unwrap()
            .at
            .unwrap()
            .subsec_millisecond(),
        123
    );
}

#[test]
fn hermes_sqlite_structured_sentinel_and_budget_are_respected() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE sessions(id TEXT,title TEXT,cwd TEXT,model TEXT,parent_session_id TEXT,started_at REAL);CREATE TABLE messages(id INTEGER,session_id TEXT,role TEXT,content TEXT,tool_call_id TEXT,tool_calls TEXT,timestamp REAL);INSERT INTO sessions VALUES('s','test','/tmp','m',NULL,1700000000);").unwrap();
    c.execute("INSERT INTO messages VALUES(1,'s','user',?1,NULL,NULL,1700000000.25)",["\0json:[{\"type\":\"text\",\"text\":\"中文\"},{\"type\":\"image_url\",\"image_url\":{\"url\":\"example\"}}]"]).unwrap();
    c.execute("INSERT INTO messages VALUES(2,'s','assistant',NULL,NULL,?1,1700000001)",["[{\"id\":\"c\",\"type\":\"function\",\"function\":{\"name\":\"read\",\"arguments\":\"{}\"}}]"]).unwrap();
    drop(c);
    let result = import_database(Agent::Hermes, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(texts(&result)[0].1, "中文");
    assert_eq!(tools(&result), vec!["read"]);
    assert_eq!(
        result
            .events
            .iter()
            .find(|e| matches!(e.value, Event::Message(_)))
            .unwrap()
            .at
            .unwrap()
            .as_millisecond(),
        1700000000250
    );
    assert_eq!(
        list_database_sessions(Agent::Hermes, &path, &ReadOptions::default())
            .unwrap()
            .len(),
        1
    );
    assert!(
        import_database(
            Agent::Hermes,
            &path,
            "s",
            &ReadOptions {
                max_line_bytes: Some(8),
                ..Default::default()
            }
        )
        .is_err()
    );
}

fn pb_varint(mut n: u64) -> Vec<u8> {
    let mut v = Vec::new();
    while n >= 128 {
        v.push((n as u8) | 128);
        n >>= 7;
    }
    v.push(n as u8);
    v
}

fn pb_bytes(tag: u64, data: &[u8]) -> Vec<u8> {
    let mut v = pb_varint(tag << 3 | 2);
    v.extend(pb_varint(data.len() as u64));
    v.extend(data);
    v
}

fn pb_join(fields: &[(u64, Vec<u8>)]) -> Vec<u8> {
    fields.iter().flat_map(|(n, v)| pb_bytes(*n, v)).collect()
}

#[test]
fn cursor_cli_checkpoint_uses_references_not_blob_order_and_keeps_native_tools() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE blobs(id TEXT PRIMARY KEY,data BLOB);CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT);").unwrap();
    let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let meta = json!({"agentId":"s","latestRootBlobId":"00","blobEncryptionKey":"synthetic-secret","lastUsedModel":"test"});
    let encoded = hex(meta.to_string().as_bytes());
    db.execute("INSERT INTO meta VALUES('0',?1)", [encoded])
        .unwrap();
    let read = pb_join(&[
        (1, pb_bytes(1, b"p")),
        (2, pb_bytes(1, &pb_bytes(10, &[6]))),
    ]);
    let tool = pb_join(&[(8, read)]); // no native tool ID: do not invent one
    let root = pb_join(&[(1, vec![5]), (8, vec![1])]);
    let turn = pb_bytes(
        1,
        &pb_join(&[(1, vec![2]), (2, vec![3]), (2, vec![4]), (2, vec![7])]),
    );
    let rows = [
        (9, pb_bytes(1, b"unreachable")),
        (7, pb_bytes(3, &pb_bytes(1, "Cursor CLI 思考".as_bytes()))),
        (6, " 中文\n ".as_bytes().to_vec()),
        (4, pb_bytes(2, &tool)),
        (3, pb_bytes(1, &pb_bytes(1, "答".as_bytes()))),
        (2, pb_bytes(1, "问".as_bytes())),
        (1, turn),
        (0, root),
        (
            5,
            serde_json::to_vec(&json!({"role":"system","content":"context"})).unwrap(),
        ),
    ];
    for (id, data) in rows {
        db.execute(
            "INSERT INTO blobs VALUES(?1,?2)",
            rusqlite::params![hex(&[id]), data],
        )
        .unwrap();
    }
    drop(db);
    let result = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(
        texts(&result),
        vec![
            (Role::System, "context"),
            (Role::User, "问"),
            (Role::Assistant, "答")
        ]
    );
    assert_eq!(tools(&result), vec!["readToolCall"]);
    assert!(result.events.iter().any(|e|matches!(&e.value,Event::Content(c) if c.kind=="thinkingMessage" && c.data["text"]=="Cursor CLI 思考")));
    assert!(result.events.iter().any(|e|matches!(&e.value,Event::ToolResult(r) if r.text==" 中文\n "&&r.output==Some(json!({"success":{"contentBlobId":"Bg=="}})))),"{:?}",result.events.iter().filter(|e|matches!(e.value,Event::ToolResult(_))).collect::<Vec<_>>());
    assert!(
        !serde_json::to_string(&result)
            .unwrap()
            .contains("synthetic-secret")
    );
    assert!(import_database(Agent::CursorCli, &path, "wrong", &ReadOptions::default()).is_err());
    let db = rusqlite::Connection::open(&path).unwrap();
    let mut root: Vec<u8> = db
        .query_row("SELECT data FROM blobs WHERE id='00'", [], |r| r.get(0))
        .unwrap();
    root.extend(pb_bytes(99, b"future variant"));
    db.execute("UPDATE blobs SET data=?1 WHERE id='00'", [root])
        .unwrap();
    drop(db);
    let future = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    assert!(!future.summary.is_supported());
    assert_eq!(texts(&future), texts(&result));
    assert_eq!(
        future.summary.unknown_types["protobuf:agent.v1.ConversationStateStructure:99"],
        1
    );

    assert!(
        import_database(
            Agent::CursorCli,
            &path,
            "s",
            &ReadOptions {
                max_line_bytes: Some(1),
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn warp_native_tasks_keep_all_message_kinds_and_error_contract() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("warp.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE agent_conversations(id INTEGER,conversation_id TEXT,summary TEXT,last_modified_at INTEGER);CREATE TABLE agent_tasks(id INTEGER,conversation_id TEXT,task BLOB);INSERT INTO agent_conversations VALUES(1,'s','test',0);").unwrap();
    let user = pb_join(&[(1, b"u".to_vec()), (2, pb_bytes(1, " 问\n ".as_bytes()))]);
    let call = pb_join(&[(1, b"c".to_vec()), (2, pb_bytes(1, b"echo test"))]);
    let tool = pb_join(&[(1, b"t".to_vec()), (4, call)]);
    let output = pb_join(&[
        (1, b"r".to_vec()),
        (
            5,
            pb_join(&[(1, b"c".to_vec()), (4, pb_bytes(1, b"result"))]),
        ),
    ]);
    let answer = pb_join(&[(1, b"a".to_vec()), (3, pb_bytes(1, "答".as_bytes()))]);
    let shell_result = |id: &str, outcome| {
        let shell = pb_bytes(outcome, &[]);
        let result = pb_join(&[(1, id.as_bytes().to_vec()), (2, shell)]);
        pb_join(&[(1, id.as_bytes().to_vec()), (5, result)])
    };
    let task = pb_join(&[
        (1, b"task".to_vec()),
        (5, user),
        (5, tool),
        (5, output),
        (5, answer),
        (5, shell_result("denied", 6)),
        (5, shell_result("busy", 7)),
        (5, shell_result("finished", 5)),
        (
            5,
            pb_join(&[
                (1, b"think".to_vec()),
                (15, pb_bytes(1, "Warp 思考".as_bytes())),
            ]),
        ),
    ]);
    db.execute("INSERT INTO agent_tasks VALUES(1,'s',?1)", [task])
        .unwrap();
    drop(db);
    let result = import_database(Agent::Warp, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(
        texts(&result),
        vec![(Role::User, " 问\n "), (Role::Assistant, "答")]
    );
    assert_eq!(tools(&result), vec!["runShellCommand"]);
    assert!(result.events.iter().any(|e|matches!(&e.value,Event::Content(c) if c.kind=="agentReasoning" && c.data["reasoning"]=="Warp 思考")));
    assert!(result.events.iter().any(|e|matches!(&e.value,Event::ToolResult(r) if r.call_id.as_deref()==Some("c")&&r.output.as_ref().unwrap()["server"]["serializedResult"]=="result")));
    for (id, field, failed) in [
        ("denied", "permissionDenied", true),
        ("busy", "terminalBusy", true),
        ("finished", "commandFinished", false),
    ] {
        let tool = result.events.iter().find_map(|e| match &e.value {
            Event::ToolResult(r) if r.call_id.as_deref() == Some(id) => Some(r),
            _ => None,
        });
        let tool = tool.unwrap();
        assert_eq!(tool.is_error, Some(failed));
        assert_eq!(
            tool.output.as_ref().unwrap()["runShellCommand"][field],
            json!({})
        );
    }
    assert!(import_database(Agent::Warp, &path, "missing", &ReadOptions::default()).is_err());
    assert!(
        import_database(
            Agent::Warp,
            &path,
            "s",
            &ReadOptions {
                max_line_bytes: Some(1),
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn zed_compressed_database_bounds_decompressed_bytes_and_uses_row_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("threads.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE threads(id TEXT,summary TEXT,updated_at INTEGER,parent_id TEXT,data_type TEXT,data BLOB);").unwrap();
    let native = json!({"messages":[{"User":{"id":"u","content":[{"Text":"中文"}]}},{"Agent":{"content":[{"Text":"x".repeat(5000)}],"tool_results":{}}}]});
    let data = zstd::stream::encode_all(native.to_string().as_bytes(), 3).unwrap();
    assert!(data.len() < 256);
    db.execute(
        "INSERT INTO threads VALUES('s','test',0,'parent','zstd',?1)",
        [data],
    )
    .unwrap();
    drop(db);
    let result = import_database(Agent::Zed, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(texts(&result)[0], (Role::User, "中文"));
    assert!(result.events.iter().all(|e|e.session_id.as_deref()==Some("s")&&matches!(&e.sources[0],ImportSource::DatabaseRow{table,key} if table=="threads"&&key=="s")));
    assert!(
        result
            .events
            .iter()
            .all(|e| !matches!(&e.value,Event::Message(m) if !m.is_sidechain))
    );
    assert!(
        import_database(
            Agent::Zed,
            &path,
            "s",
            &ReadOptions {
                max_line_bytes: Some(256),
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn zcode_sequence_and_model_timeline_do_not_drop_message_parts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE session(id TEXT,directory TEXT,parent_id TEXT,title TEXT,time_created INTEGER);CREATE TABLE message(id TEXT,session_id TEXT,sequence INTEGER,data TEXT);CREATE TABLE part(id TEXT,message_id TEXT,session_id TEXT,sequence INTEGER,data TEXT);INSERT INTO session VALUES('s','test',NULL,'test',0);").unwrap();
    db.execute(
        "INSERT INTO message VALUES('z','s',1,?1)",
        [json!({"role":"user"}).to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO message VALUES('a','s',2,?1)",
        [json!({"role":"assistant"}).to_string()],
    )
    .unwrap();
    for (id, m, seq, data) in [
        ("z", "z", 1, json!({"type":"text","text":"问"})),
        ("y", "a", 2, json!({"type":"text","text":" second "})),
        ("x", "a", 1, json!({"type":"text","text":"first"})),
        (
            "r",
            "a",
            3,
            json!({"type":"reasoning","text":"ZCode 思考","signature":"native"}),
        ),
        (
            "t",
            "a",
            0,
            json!({"type":"timeline","timelineType":"model-change","toModel":{"modelID":"test"}}),
        ),
    ] {
        db.execute(
            "INSERT INTO part VALUES(?1,?2,'s',?3,?4)",
            rusqlite::params![id, m, seq, data.to_string()],
        )
        .unwrap();
    }
    drop(db);
    let result = import_database(Agent::ZCode, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(
        texts(&result),
        vec![(Role::User, "问"), (Role::Assistant, "first\n second ")]
    );
    assert_eq!(result.summary.ignored_types["zcode:model-timeline"], 1);
    assert!(result.events.iter().any(|e|matches!(&e.value,Event::Content(c) if c.kind=="reasoning" && c.data["signature"]=="native")));
}
