use agent_sessions::{Agent, Role, project_conversation, project_transcript};
use serde_json::{Value, json};
#[test]
fn projections_join_exact_text_and_ranges() {
    let parts = ["", "a", "界🙂", "line\ninside"];
    let expected: Vec<_> = (0..2048).map(|i| parts[i % parts.len()]).collect();
    let blocks: Vec<_> = expected
        .iter()
        .flat_map(|v| {
            [
                json!({"type":"text","text":v}),
                json!({"type":"thinking","text":"ignore"}),
            ]
        })
        .collect();
    let row = json!({"type":"assistant","message":{"content":blocks}});
    let text = expected.join("\n");
    let conversation = project_conversation(&row).unwrap();
    let transcript = project_transcript(Agent::ClaudeCode, &row);
    let message = transcript.message.unwrap();
    assert_eq!(conversation.text, text);
    assert_eq!(message.text, text);
    assert_eq!(conversation.role, Role::Assistant);
    assert_eq!(message.role, Role::Assistant);
    assert_eq!(message.text_segments.len(), expected.len());
    let mut offset = 0;
    for (range, value) in message.text_segments.iter().zip(expected) {
        assert_eq!(range.clone(), offset..offset + value.len());
        assert_eq!(&message.text[range.clone()], value);
        offset += value.len() + 1;
    }
}
fn segments(parts: &[&str]) -> Vec<std::ops::Range<usize>> {
    let mut n = 0;
    parts
        .iter()
        .map(|s| {
            let r = n..n + s.len();
            n += s.len() + 1;
            r
        })
        .collect()
}
#[test]
fn tolerant_text_parts_empty_plain_invalid_and_role_controls() {
    let raw_values = [
        Value::Null,
        json!(42),
        json!(""),
        json!("plain🙂"),
        json!([]),
        json!([{},{"type":"text","text":""}]),
        json!([{"type":"text","text":""},{"type":"text","text":""}]),
    ];
    for raw in raw_values {
        let row = json!({"type":"user","message":{"content":raw}});
        let expected: Vec<_> = if let Some(s) = raw.as_str() {
            vec![s]
        } else {
            raw.as_array()
                .into_iter()
                .flatten()
                .filter_map(|b| {
                    if b.get("type")?.as_str()? == "text" {
                        b.get("text")?.as_str()
                    } else {
                        None
                    }
                })
                .collect()
        };
        let text = expected.join("\n");
        assert_eq!(project_conversation(&row).unwrap().text, text);
        let got = project_transcript(Agent::ClaudeCode, &row).message;
        if text.is_empty() {
            assert!(got.is_none());
        } else {
            let got = got.unwrap();
            assert_eq!(got.text, text);
            assert_eq!(got.text_segments, segments(&expected));
        }
    }
    let blocks = json!([{"type":"text","text":""},{"type":"input_text","text":"中"},{"type":"output_text","text":"🙂"},{"type":"text","text":"line\ninside"},{"type":"other","text":"ignored"},{"type":"text","text":42}]);
    for (role, parts) in [
        ("user", vec!["", "中", "line\ninside"]),
        ("assistant", vec!["", "🙂", "line\ninside"]),
    ] {
        let row = json!({"type":"response_item","payload":{"type":"message","role":role,"content":blocks},"isMeta":true,"isSidechain":true,"parentUuid":"fixture"});
        assert_eq!(
            project_conversation(&row).unwrap().text,
            "\n中\n🙂\nline\ninside"
        );
        let got = project_transcript(Agent::Codex, &row).message.unwrap();
        assert_eq!(got.text, parts.join("\n"));
        assert_eq!(got.text_segments, segments(&parts));
        assert!(got.is_meta && got.is_sidechain);
        assert_eq!(got.parent_id.as_deref(), Some("fixture"));
    }
    let legacy = json!({"type":"response_item","payload":{"content":blocks}});
    assert_eq!(
        project_transcript(Agent::Codex, &legacy)
            .message
            .unwrap()
            .text,
        "\nline\ninside"
    );
    assert!(
        project_transcript(
            Agent::Codex,
            &json!({"type":"response_item","payload":{"content":"legacy plain"}})
        )
        .message
        .is_none()
    );
}
