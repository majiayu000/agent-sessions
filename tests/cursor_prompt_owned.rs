use agent_sessions::*;
use serde_json::json;

#[test]
fn checkpoint_mixed_prompt_retains_projection_and_native_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE blobs(id TEXT PRIMARY KEY,data BLOB);CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT);").unwrap();
    let meta = json!({"agentId":"s","latestRootBlobId":"00"});
    let hex = meta
        .to_string()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    db.execute("INSERT INTO meta VALUES('0',?1)", [hex])
        .unwrap();
    db.execute("INSERT INTO blobs VALUES('00',?1)", [vec![10u8, 1, 1]])
        .unwrap();
    let body = "中文".repeat(1301);
    let prompt = json!({"role":"assistant","content":[
        {"type":"text","text":"note"},
        {"type":"tool-call","toolCallId":"c","toolName":"read","args":{"input":body}},
        {"type":"text","text":"tail"},
        {"type":"tool-result","toolCallId":"c","output":{"type":"text","value":body}}
    ]});
    db.execute(
        "INSERT INTO blobs VALUES('01',?1)",
        [serde_json::to_vec(&prompt).unwrap()],
    )
    .unwrap();
    drop(db);
    let all = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    let message = all
        .events
        .iter()
        .find_map(|e| match &e.value {
            Event::Message(m) => Some(m),
            _ => None,
        })
        .unwrap();
    assert_eq!(message.text, "note\ntail");
    let call = all
        .events
        .iter()
        .find_map(|e| match &e.value {
            Event::ToolCall(c) => Some(c),
            _ => None,
        })
        .unwrap();
    assert_eq!(call.arguments, ToolArgs::Json(json!({"input":body})));
    let result = all
        .events
        .iter()
        .find_map(|e| match &e.value {
            Event::ToolResult(r) => Some(r),
            _ => None,
        })
        .unwrap();
    assert_eq!(result.output, Some(json!({"type":"text","value":body})));
    assert_eq!(result.text, body);
    let projected = import_database(
        Agent::CursorCli,
        &path,
        "s",
        &ReadOptions {
            include: EventKinds::MESSAGE,
            ..Default::default()
        },
    )
    .unwrap();
    let expected: Vec<_> = all
        .events
        .iter()
        .filter(|e| matches!(e.value, Event::Message(_)))
        .cloned()
        .collect();
    assert_eq!(projected.events, expected);
}
