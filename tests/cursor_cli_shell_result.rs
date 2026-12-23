use agent_sessions::*;
use serde_json::json;

fn bytes(field: u8, data: &[u8]) -> Vec<u8> {
    // All fixture payloads are shorter than 128 bytes.
    assert!(data.len() < 128);
    [vec![(field << 3) | 2, data.len() as u8], data.to_vec()].concat()
}

#[test]
fn shell_result_preserves_stderr_when_stdout_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE blobs(id TEXT PRIMARY KEY,data BLOB);CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT);").unwrap();
    let meta = json!({"agentId":"s","latestRootBlobId":"00"});
    let encoded = meta
        .to_string()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    db.execute("INSERT INTO meta VALUES('0',?1)", [encoded])
        .unwrap();

    // Four independent shell turns use the pinned vendor field numbers:
    // ConversationStateStructure.turns=8, ConversationTurnStructure.shell=2,
    // ShellConversationTurnStructure.command=1/output=2,
    // ShellOutput.stdout=1/stderr=2/exit_code=3.
    for (i, data) in [
        (
            0,
            [
                bytes(8, &[1]),
                bytes(8, &[4]),
                bytes(8, &[7]),
                bytes(8, &[10]),
            ]
            .concat(),
        ),
        (1, bytes(2, &[bytes(1, &[2]), bytes(2, &[3])].concat())),
        (2, bytes(1, b"synthetic command")),
        (
            3,
            [bytes(2, " 文件不存在\n ".as_bytes()), vec![24, 1]].concat(),
        ),
        (4, bytes(2, &[bytes(1, &[5]), bytes(2, &[6])].concat())),
        (5, bytes(1, b"synthetic command")),
        (6, [bytes(1, b" stdout\n "), bytes(2, b"stderr")].concat()),
        (7, bytes(2, &[bytes(1, &[8]), bytes(2, &[9])].concat())),
        (8, bytes(1, b"synthetic command")),
        (9, bytes(1, b"stdout only")),
        (10, bytes(2, &[bytes(1, &[11]), bytes(2, &[12])].concat())),
        (11, bytes(1, b"synthetic command")),
        (12, vec![]),
    ] {
        db.execute(
            "INSERT INTO blobs VALUES(?1,?2)",
            rusqlite::params![format!("{i:02x}"), data],
        )
        .unwrap();
    }
    drop(db);
    let result = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported(), "{:?}", result.summary);
    let results: Vec<_> = result
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::ToolResult(r) => Some(r),
            _ => None,
        })
        .collect();
    assert_eq!(results.len(), 4);
    assert_eq!(results[0].is_error, Some(true));
    assert_eq!(
        results[0].output,
        Some(json!({"stderr":" 文件不存在\n ","exitCode":1}))
    );
    assert_eq!(results[1].text, " stdout\n ");
    assert_eq!(results[1].is_error, Some(false));
    assert_eq!(
        results[1].output,
        Some(json!({"stdout":" stdout\n ","stderr":"stderr"}))
    );
    assert_eq!(results[2].text, "stdout only");
    assert_eq!(results[3].text, "");
    assert_eq!(results[3].output, Some(json!({})));
    assert_eq!(results[0].text, " 文件不存在\n ");
}
