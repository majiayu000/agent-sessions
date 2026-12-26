use agent_sessions::{Agent, Event, ReadOptions, read_from};
use serde_json::json;
const SIZE: usize = 131_101;
const PARTS: usize = 24;

#[test]
fn joined_text_keeps_utf8_ranges_and_native_content() {
    let part = format!("{}界", "x".repeat(SIZE - 3));
    let mut blocks = vec![json!({"type":"text","text":""})];
    for _ in 0..PARTS {
        blocks.push(json!({"type":"text","text":part}));
        blocks.push(json!({"type":"thinking","thinking":"fixture"}));
    }
    blocks.push(json!({"type":"text","text":""}));
    let input = json!({"type":"assistant","uuid":"r","message":{"id":"m","role":"assistant","content":blocks}}).to_string();
    let mut reader =
        read_from(Agent::ClaudeCode, input.as_bytes(), &ReadOptions::default()).unwrap();
    let events: Vec<_> = reader.by_ref().collect::<Result<_, _>>().unwrap();
    let message = events
        .iter()
        .find_map(|e| match &e.value {
            Event::Message(m) => Some(m),
            _ => None,
        })
        .unwrap();
    let expected = std::iter::once("")
        .chain(std::iter::repeat_n(part.as_str(), PARTS))
        .chain(std::iter::once(""))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(message.text, expected);
    assert_eq!(message.text_segments.len(), PARTS + 2);
    for (i, span) in message.text_segments.iter().enumerate() {
        assert_eq!(
            message.text.get(span.clone()).unwrap(),
            if i == 0 || i == PARTS + 1 { "" } else { &part }
        );
    }
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(&e.value, Event::Content(c) if c.kind=="thinking"))
            .count(),
        PARTS
    );
}
