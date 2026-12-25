use agent_sessions::*;
use serde_json::json;
use std::io::Cursor;

fn oracle(text: &str, budget: usize, suffix: bool) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    if suffix {
        chars.reverse();
    }
    let (mut ascii, mut other) = (0_usize, 0_usize);
    let n = chars
        .iter()
        .take_while(|c| {
            if c.is_ascii() {
                ascii += 1;
            } else {
                other += 1;
            }
            ascii.div_ceil(4) + other <= budget
        })
        .count();
    chars.truncate(n);
    if suffix {
        chars.reverse();
    }
    chars.into_iter().collect()
}

#[test]
fn compaction_preserves_mixed_utf8_prefix_and_suffix_boundaries() {
    for pattern in ["a", "中🙂", "abc中🙂z", "🙂ab", "\n\t中e\u{301}"] {
        let text = format!("start-{pattern}-{}-end", pattern.repeat(90_001));
        let rows = [
            json!({"type":"context.append_message","message":{"id":"u","role":"user","content":[{"type":"text","text":text}]}}),
            json!({"type":"context.apply_compaction","summary":"summary","compactedCount":1,"keptUserMessageCount":1}),
        ];
        let input = rows
            .iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let r = import_session_from(Agent::KimiCli, Cursor::new(input), &ReadOptions::default())
            .unwrap();
        let messages: Vec<&str> = r
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::Message(m) if !m.text.is_empty() => Some(m.text.as_str()),
                _ => None,
            })
            .collect();
        let tail = oracle(&text, 18_000, true);
        let head = oracle(&text[..text.len() - tail.len()], 2_000, false);
        assert_eq!(messages, [head.as_str(), tail.as_str(), "summary"]);
    }
}
