use agent_sessions::{
    Agent, Event, ReadOptions, Role, project_conversation, project_transcript, read_from,
};
use serde_json::{Value, json};
use std::io::Cursor;

fn item(role: &str, content: Value) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":role,"content":content}})
}

#[test]
fn typed_strings_match_the_stream_and_archival_view() {
    for (native, role) in [("user", Role::User), ("assistant", Role::Assistant)] {
        for value in ["one line", "  你好\n🪶  ", "\t"] {
            let row = item(native, json!(value));
            let archival = project_conversation(&row).unwrap();
            let mut reader = read_from(
                Agent::Codex,
                Cursor::new(row.to_string()),
                &ReadOptions::default(),
            )
            .unwrap();
            let Event::Message(expected) = reader.next().unwrap().unwrap().value else {
                panic!("expected a message");
            };
            assert_eq!(expected.role, role);
            assert_eq!(expected.text, archival.text);
            assert_eq!(expected.first_text(), Some(value));
            let preview = project_transcript(Agent::Codex, &row);
            assert_eq!(preview.message, Some(expected));
        }
    }
}

#[test]
fn strings_do_not_widen_role_or_block_selection() {
    for row in [
        item("developer", json!("hidden")),
        item("system", json!("hidden")),
        json!({"type":"response_item","payload":{"content":"untyped legacy"}}),
        item("assistant", json!("")),
        item("user", json!(null)),
        item("user", json!({"text":"object"})),
        item("user", json!([{"type":"output_text","text":"wrong role"}])),
        json!({"type":"response_item","payload":{"type":"message","content":"missing role"}}),
        json!({"type":"response_item","payload":{"type":"function_call","content":"not a message"}}),
    ] {
        assert!(project_transcript(Agent::Codex, &row).message.is_none());
    }
}
