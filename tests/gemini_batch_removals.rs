use agent_sessions::{Agent, Event, ReadOptions, import_session_from};
use serde_json::json;
use std::time::Instant;

#[test]
fn gemini_batch_removals_preserve_order_and_sources() {
    let rows: Vec<_> = (0..1500)
        .map(|i| json!({"id":format!("m{i}"),"type":"user","content":format!("text {i}")}))
        .collect();
    let mut ids: Vec<_> = (0..15000).map(|i| format!("missing{i}")).collect();
    ids.extend((0..1500).step_by(2).map(|i| format!("m{i}")));
    ids.extend(["m0".into(), "m2".into()]);
    let journal = format!(
        "{}\n{}\n",
        json!({"sessionId":"synthetic","projectHash":"fixture","messages":rows}),
        json!({"$patch":{"removeIds":ids}})
    );
    let start = Instant::now();
    let result = import_session_from(
        Agent::GeminiCli,
        journal.as_bytes(),
        &ReadOptions::default(),
    )
    .unwrap();
    eprintln!("batch removal elapsed {:?}", start.elapsed());
    assert!(result.summary.is_supported());
    let messages: Vec<_> = result
        .events
        .iter()
        .filter_map(|event| match &event.value {
            Event::Message(m) => Some((m.text.as_str(), &event.sources)),
            _ => None,
        })
        .collect();
    assert_eq!(messages.len(), 750);
    for (i, (text, sources)) in messages.iter().enumerate() {
        assert_eq!(*text, format!("text {}", i * 2 + 1));
        assert_eq!(sources.len(), 1);
    }
    let malformed = format!(
        "{}\n{}\n",
        json!({"id":"m","type":"user","content":"text"}),
        json!({"$patch":{"removeIds":["m",7]}})
    );
    assert!(
        import_session_from(
            Agent::GeminiCli,
            malformed.as_bytes(),
            &ReadOptions::default()
        )
        .unwrap_err()
        .to_string()
        .contains("removeIds")
    );
}
