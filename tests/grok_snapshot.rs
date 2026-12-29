use agent_sessions::{Agent, Event, ReadOptions, import_session_from};
use serde_json::{Value, json};
use std::io::Cursor;

#[test]
fn grok_chat_snapshot_role_normalization_keeps_native_reasoning_and_model() {
    let reason = json!({"type":"reasoning","role":"original","summary":[],"model_id":"fixture"});
    let rows = [
        json!({"type":"user","role":"thinking","id":"u","content":"fixture"}),
        reason.clone(),
        json!({"type":"assistant","role":"user","content":"response","model_id":"next"}),
    ];
    let text = rows
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let r = import_session_from(Agent::Grok, Cursor::new(text), &ReadOptions::default()).unwrap();
    let messages: Vec<_> = r
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::Message(m) if !m.text.is_empty() => Some(m.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["fixture", "response"]);
    assert!(r.events.iter().any(|e| matches!(&e.value, Event::Content(c) if c.kind == "reasoning" && c.data == reason && !e.sources.is_empty())));
    assert!(r.events.iter().any(
        |e| matches!(&e.value, Event::Meta(meta) if meta.model.as_deref() == Some("fixture"))
    ));
    assert!(
        r.events.iter().any(
            |e| matches!(&e.value, Event::Meta(meta) if meta.model.as_deref() == Some("next"))
        )
    );
}
