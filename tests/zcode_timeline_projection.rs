use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_database};
use serde_json::json;

#[test]
fn ignored_zcode_timeline_parts_keep_projected_event_order_and_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE session(id TEXT,directory TEXT,parent_id TEXT,title TEXT,time_created INTEGER);CREATE TABLE message(id TEXT,session_id TEXT,sequence INTEGER,data TEXT);CREATE TABLE part(id TEXT,message_id TEXT,session_id TEXT,sequence INTEGER,data TEXT);INSERT INTO session VALUES('s','fixture',NULL,'test',0);INSERT INTO message VALUES('a','s',1,'{\"role\":\"assistant\"}');").unwrap();
    let parts = [
        json!({"type":"text","text":"first 界"}),
        json!({"type":"timeline","timelineType":"model-change","nativePadding":"x".repeat(131101)}),
        json!({"type":"tool","callID":"tool-a","tool":"fixture","state":{"status":"completed","input":{"path":"demo"},"output":"result"}}),
        json!({"type":"timeline","timelineType":"anything","nativePadding":"y".repeat(131101)}),
        json!({"type":"reasoning","text":"synthetic reasoning","signature":"demo"}),
        json!({"type":"text","text":"last"}),
    ];
    for (i, part) in parts.iter().enumerate() {
        db.execute(
            "INSERT INTO part VALUES(?1,'a','s',?2,?3)",
            rusqlite::params![i.to_string(), i, part.to_string()],
        )
        .unwrap();
    }
    let read = |include| {
        import_database(
            Agent::ZCode,
            &path,
            "s",
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let all = read(EventKinds::ALL);
    assert!(all.summary.is_supported());
    assert_eq!(all.summary.ignored_types["zcode:model-timeline"], 2);
    assert!(
        all.events
            .iter()
            .any(|e| matches!(&e.value,Event::Message(m) if m.text=="first 界\nlast"))
    );
    assert!(
        all.events
            .iter()
            .any(|e| matches!(&e.value,Event::Content(c) if c.kind=="reasoning"))
    );
    assert!(
        all.events
            .iter()
            .any(|e| matches!(&e.value,Event::ToolResult(r) if r.text=="result"))
    );
    let projected_calls = read(EventKinds::TOOL_CALL);
    assert_eq!(
        projected_calls.events,
        all.events
            .iter()
            .filter(|e| matches!(e.value, Event::ToolCall(_)))
            .cloned()
            .collect::<Vec<_>>()
    );
}
