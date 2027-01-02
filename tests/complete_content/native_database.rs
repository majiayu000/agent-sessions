//! Native database fixture tests for this integration suite.
use super::*;

#[test]
fn hermes_sqlite_restores_reasoning_native_codex_items_and_checks_combined_row_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE sessions(id TEXT,title TEXT,cwd TEXT,model TEXT,parent_session_id TEXT,started_at REAL);CREATE TABLE messages(id INTEGER,session_id TEXT,role TEXT,content TEXT,tool_call_id TEXT,tool_calls TEXT,timestamp REAL,reasoning TEXT,reasoning_content TEXT,reasoning_details TEXT,codex_reasoning_items TEXT,codex_message_items TEXT);INSERT INTO sessions VALUES('s','fixture',NULL,NULL,NULL,0);").unwrap();
    let native = json!([{"type":"reasoning","encrypted_content":"opaque","summary":[]}]);
    c.execute(
        "INSERT INTO messages VALUES(1,'s','assistant','回复',NULL,NULL,5,'思考','',?1,?2,NULL)",
        rusqlite::params![
            json!([{"type":"reasoning.text","text":"推理细节"}]).to_string(),
            native.to_string()
        ],
    )
    .unwrap();
    c.execute(
        "INSERT INTO messages VALUES(2,'s','user','稍后提问',NULL,NULL,1,NULL,NULL,NULL,NULL,NULL)",
        [],
    )
    .unwrap();
    drop(c);
    let r = import_database(Agent::Hermes, &path, "s", &ReadOptions::default()).unwrap();
    assert!(r.summary.is_supported());
    assert_eq!(messages(&r), ["回复", "稍后提问"]);
    assert!(has(&r, "reasoning", &json!("思考")));
    assert!(has(&r, "reasoning_content", &json!("")));
    assert!(has(&r, "codex_reasoning_items", &native));
    assert!(
        import_database(
            Agent::Hermes,
            &path,
            "s",
            &ReadOptions {
                max_line_bytes: Some(30),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        import_database(
            Agent::Hermes,
            &path,
            "s",
            &ReadOptions {
                include: EventKinds::MESSAGE,
                max_line_bytes: Some(30),
                ..Default::default()
            }
        )
        .is_ok()
    );
}
