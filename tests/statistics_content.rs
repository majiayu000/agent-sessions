use agent_sessions::{AccountingPolicy, Agent, Event, EventKinds, ReadOptions, read_from};
use serde_json::{Value, json};
use std::io::{BufReader, Cursor};

#[test]
fn statistics_content_keeps_original_payload_and_native_indices() {
    let attachment = json!({"type":"input_image","image_url":"fixture:晴天🧩"});
    let reason = json!({"type":"reasoning","id":"note","summary":[{"type":"summary_text","text":"再核对一次"}]});
    let data=[
        json!({"type":"session_meta","payload":{"id":"S"}}),
        json!({"type":"response_item","payload":{"type":"message","id":"one","role":"user","content":[{"type":"input_text","text":"图"},attachment]}}),
        json!({"type":"response_item","payload":reason}),
        json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":3,"output_tokens":1}}}})
    ].iter().map(Value::to_string).collect::<Vec<_>>().join("\r\n");
    for include in [
        EventKinds::CONTENT,
        EventKinds::CONTENT.union(EventKinds::USAGE),
    ] {
        let read = |include| {
            let opts = ReadOptions {
                include,
                accounting: AccountingPolicy::UsageStatistics,
                ..Default::default()
            };
            let mut reader = read_from(
                Agent::Codex,
                BufReader::with_capacity(1, Cursor::new(&data)),
                &opts,
            )
            .unwrap();
            let items = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
            assert!(reader.finish().is_supported());
            items
        };
        let expected = read(EventKinds::ALL)
            .into_iter()
            .filter(|e| {
                matches!(e.value, Event::Content(_))
                    || (include.contains(EventKinds::USAGE) && matches!(e.value, Event::Usage(_)))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            expected.len(),
            if include == EventKinds::CONTENT { 2 } else { 3 }
        );
        assert_eq!(expected[0].location.event_index, 4);
        assert!(matches!(&expected[0].value, Event::Content(c) if c.data==attachment));
        assert!(matches!(&expected[1].value, Event::Content(c) if c.data==reason));
        assert_eq!(read(include), expected);
    }
}

#[test]
fn a_legacy_user_attachment_does_not_require_the_message_projection() {
    let block = json!({"type":"image","url":"fixture:草图"});
    let data = json!({"type":"user_message","content":[block]}).to_string();
    for accounting in [AccountingPolicy::Strict, AccountingPolicy::UsageStatistics] {
        let opts = ReadOptions {
            accounting,
            include: EventKinds::CONTENT,
            ..Default::default()
        };
        let mut reader = read_from(Agent::Codex, Cursor::new(&data), &opts).unwrap();
        let events = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0].value, Event::Content(c) if c.data==block));
        assert_eq!(events[0].location.event_index, 3);
        assert!(reader.finish().is_supported());
    }
}
