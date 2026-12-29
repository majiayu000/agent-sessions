use agent_sessions::{Agent, ReadOptions, import_database, list_database_sessions};

#[test]
fn cursor_lists_only_importable_exact_namespace_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.vscdb");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE cursorDiskKV(key TEXT PRIMARY KEY,value BLOB)")
        .unwrap();
    for key in [
        "composerData:one",
        "composerData:two",
        "ComposerData:ghost",
        "COMPOSERDATA:one",
        "bubbleId:one:example",
    ] {
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1,?2)",
            [key, r#"{"fullConversationHeadersOnly":[]}"#],
        )
        .unwrap();
    }
    drop(db);

    let opts = ReadOptions::default();
    let sessions = list_database_sessions(Agent::Cursor, &path, &opts).unwrap();
    let ids: Vec<_> = sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["one", "two"]);
    for id in ids {
        assert!(import_database(Agent::Cursor, &path, id, &opts).is_ok());
    }
}
