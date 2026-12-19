use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_session_from};
use serde_json::json;
use std::io::Cursor;

#[test]
fn gemini_import_retains_the_selected_timestamp_spelling() {
    let stamp = "2026-01-01T01:00:00.120+01:00";
    let messages = [
        json!({"id":"alias","type":"user","content":"first","created_at":stamp}),
        json!({"id":"canonical","type":"gemini","content":"second","timestamp":stamp,"created_at":"ignored"}),
        json!({"id":"numeric","type":"user","content":"third","createdAt":1767225600}),
        json!({"id":"null","type":"gemini","content":"fourth","timestamp":null,"created_at":stamp}),
    ];
    let data = json!({"sessionId":"g","messages":messages}).to_string();
    let options = ReadOptions {
        include: EventKinds::MESSAGE,
        ..Default::default()
    };
    let session =
        import_session_from(Agent::GeminiCli, Cursor::new(data.as_bytes()), &options).unwrap();
    assert!(session.summary.is_supported());
    assert_eq!(session.events.len(), 4);
    assert!(
        session
            .events
            .iter()
            .all(|row| matches!(row.value, Event::Message(_)))
    );
    let rows = &session.events;
    assert_eq!(rows[0].at.unwrap().as_millisecond(), 1767225600120);
    assert_eq!(rows[0].timestamp_text.as_deref(), Some(stamp));
    assert_eq!(rows[1].at, rows[0].at);
    assert_eq!(rows[1].timestamp_text.as_deref(), Some(stamp));
    assert_eq!(rows[2].at.unwrap().as_second(), 1767225600);
    assert!(rows[2].timestamp_text.is_none());
    assert!(rows[3].at.is_none());
    assert!(rows[3].timestamp_text.is_none());
}
