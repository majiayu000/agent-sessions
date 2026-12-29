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

#[test]
fn compaction_preserves_multiple_prompt_rows_and_sources() {
    for length in [7992, 7996] {
        let texts: Vec<_> = (0..20)
            .map(|i| format!("{i:04}{}", "x".repeat(length - 8)) + &format!("{i:04}"))
            .collect();
        let mut input = String::new();
        for (i, text) in texts.iter().enumerate() {
            input += &json!({"type":"context.append_message","time":1700000000000u64+i as u64,
                "message":{"id":format!("u{i}"),"role":"user","content":[{"type":"text","text":text}]}}).to_string();
            input.push('\n');
        }
        input += &json!({"type":"context.apply_compaction","summary":"summary","compactedCount":20,"keptUserMessageCount":20}).to_string();
        input.push('\n');
        let result =
            import_session_from(Agent::KimiCli, Cursor::new(input), &ReadOptions::default())
                .unwrap();
        let messages: Vec<_> = result
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::Message(m) if !m.text.is_empty() => Some((e, m.text.as_str())),
                _ => None,
            })
            .collect();
        let mut expected = vec![(0, texts[0].as_str())];
        if length == 7992 {
            expected.push((1, &texts[1][..4]));
            expected.push((10, &texts[10][length - 36..]));
        }
        expected.extend((11..20).map(|i| (i, texts[i].as_str())));
        assert_eq!(messages.len(), expected.len() + 1);
        for ((event, text), (i, expected_text)) in messages.iter().zip(expected) {
            assert_eq!(*text, expected_text);
            assert_eq!(event.message_id.as_deref(), Some(format!("u{i}").as_str()));
            assert_eq!(event.at.unwrap().as_millisecond(), 1700000000000 + i as i64);
            assert_eq!(event.sources.len(), 1);
        }
        assert_eq!(messages.last().unwrap().1, "summary");
    }
}

#[test]
fn media_boundary_does_not_duplicate_a_fully_retained_caption() {
    for caption in ["", "caption", "中🙂"] {
        let mut parts = vec![json!({"type":"image_url","image_url":{"url":"fixture"}}); 11];
        parts.push(json!({"type":"text","text":caption}));
        let data = [
            json!({"type":"context.append_message","time":1000,"message":{"id":"u","role":"user","content":parts}}),
            json!({"type":"context.apply_compaction","summary":"summary","compactedCount":1,"keptUserMessageCount":1}),
        ]
        .map(|v| v.to_string())
        .join("\n");
        let result =
            import_session_from(Agent::KimiCli, Cursor::new(data), &ReadOptions::default())
                .unwrap();
        assert!(result.summary.is_supported());
        let messages: Vec<_> = result
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::Message(m) => Some((e.message_id.as_deref(), m.text.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(messages, [(Some("u"), caption), (None, "summary")]);
    }
}
