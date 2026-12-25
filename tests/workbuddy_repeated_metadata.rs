use agent_sessions::{Agent, Event, EventKinds, ReadOptions, read_from};
use serde_json::json;
#[test]
fn repeating_workbuddy_metadata_preserves_message_identity() {
    let sid = "s".repeat(1297);
    let model = "m".repeat(1301);
    let rows = (0..128).map(|i| json!({"type":"message","id":format!("r{i}"),"role":"user","content":"hello","sessionId":sid,"providerData":{"model":model}}).to_string()).collect::<Vec<_>>().join("\n");
    let options = ReadOptions {
        include: EventKinds::MESSAGE,
        ..Default::default()
    };
    let mut reader = read_from(Agent::WorkBuddy, rows.as_bytes(), &options).unwrap();
    let events = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
    assert!(reader.finish().is_supported());
    assert_eq!(events.len(), 128);
    for event in events {
        assert_eq!(event.session_id.as_deref(), Some(sid.as_str()));
        assert!(matches!(event.value, Event::Message(m) if m.text == "hello"));
    }
}
