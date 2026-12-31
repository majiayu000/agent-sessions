use agent_sessions::*;

// Hand-coded wire fixtures use field numbers from the bundled descriptor.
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
fn warp_completed_shell_results_preserve_exit_status() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("warp.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE agent_conversations(conversation_id TEXT);
         CREATE TABLE agent_tasks(id INTEGER,conversation_id TEXT,task BLOB);
         INSERT INTO agent_conversations VALUES('s');",
    )
    .unwrap();

    // Both RunShellCommandResult and ShellCommandFinished carry int32 exit_code at 2.
    let failed = vec![2 << 3, 23];
    let cases = [
        ("run", 2, pb_bytes(5, &failed), true),
        ("write", 17, pb_bytes(2, &failed), true),
        ("read", 27, pb_bytes(3, &failed), true),
        ("transfer", 35, pb_bytes(2, &failed), true),
        ("direct", 2, failed.clone(), true),
        ("ok", 2, pb_bytes(5, &[2 << 3, 0]), false),
        ("running", 2, pb_bytes(4, &[]), false),
    ];
    let mut task = pb_bytes(1, b"task");
    for (id, tag, body, _) in &cases {
        let output = pb_join(&[(1, id.as_bytes().to_vec()), (*tag, body.clone())]);
        task.extend(pb_bytes(5, &pb_bytes(5, &output)));
    }
    db.execute("INSERT INTO agent_tasks VALUES(1,'s',?1)", [task])
        .unwrap();
    drop(db);
    let result = import_database(
        Agent::Warp,
        &path,
        "s",
        &ReadOptions {
            include: EventKinds::TOOL_RESULT,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(result.summary.is_supported());
    let mut statuses = Vec::new();
    for event in &result.events {
        let Event::ToolResult(tool) = &event.value else {
            panic!("unexpected event")
        };
        let id = tool.call_id.as_deref().unwrap();
        let output = tool.output.as_ref().unwrap();
        assert_eq!(output["toolCallId"], id);
        if matches!(id, "run" | "read" | "write" | "transfer") {
            assert!(
                output
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|v| v["commandFinished"]["exitCode"] == 23)
            );
        }
        if id == "direct" {
            assert_eq!(output["runShellCommand"]["exitCode"], 23);
        }
        statuses.push((id, tool.is_error));
    }
    assert_eq!(statuses, cases.map(|(id, _, _, error)| (id, Some(error))));
}
