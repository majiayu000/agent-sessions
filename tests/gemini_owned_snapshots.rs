use agent_sessions::{Agent, Event, ImportSource, ReadOptions, import_session_from};

fn lines(sources: &[ImportSource]) -> Vec<u64> {
    sources
        .iter()
        .map(|s| match s {
            ImportSource::Record(loc) => loc.line_no,
            _ => panic!("expected JSONL provenance"),
        })
        .collect()
}

#[test]
fn snapshots_upsert_while_sets_replace_only_when_messages_are_present() {
    let journal = r#"{"sessionId":"old","projectHash":"p","messages":[{"id":"gone","type":"user","content":"before"}]}
{"$set":{"messages":[{"id":"x","type":"user","content":"first"},{"id":"y","type":"user","content":"second"},{"id":"x","type":"user","content":"third"}]}}
{"sessionId":"new","projectHash":"p","messages":[{"id":"y","type":"user","content":"第四"}]}
{"$set":{"kind":"subagent"}}
{"$patch":{"id":"x","content":"edited"}}
"#;
    let result = import_session_from(
        Agent::GeminiCli,
        journal.as_bytes(),
        &ReadOptions::default(),
    )
    .unwrap();
    assert!(result.summary.is_supported());
    let [meta, x, y] = result.events.as_slice() else {
        panic!("unexpected replay")
    };
    assert!(
        matches!(&meta.value, Event::Meta(update) if update.session_id.as_deref() == Some("new"))
    );
    assert_eq!(lines(&meta.sources), [1, 2, 3, 4]);
    for (entry, id, text, provenance) in [
        (x, "x", "edited", &[2, 2, 5][..]),
        (y, "y", "第四", &[2, 3][..]),
    ] {
        assert_eq!(entry.message_id.as_deref(), Some(id));
        assert_eq!(entry.session_id.as_deref(), Some("new"));
        assert!(matches!(&entry.value, Event::Message(m) if m.text == text));
        assert_eq!(lines(&entry.sources), provenance);
    }
}

#[test]
fn malformed_snapshots_still_report_the_invalid_field() {
    for (record, field) in [
        (r#"{"$set":null}"#, "$set"),
        (r#"{"$set":{"messages":null}}"#, "messages"),
        (
            r#"{"sessionId":"s","projectHash":"p","messages":{}}"#,
            "messages",
        ),
        (r#"{"$set":{"messages":[{}]}}"#, "id"),
    ] {
        let journal = format!("{{\"sessionId\":\"s\",\"projectHash\":\"p\"}}\n{record}\n");
        let err = import_session_from(
            Agent::GeminiCli,
            journal.as_bytes(),
            &ReadOptions::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains(field), "{err}");
    }
}

#[test]
fn explicit_empty_set_clears_messages_but_keeps_session() {
    let journal = r#"{"sessionId":"s","projectHash":"p","messages":[{"id":"a","type":"user","content":"old"}]}
{"$set":{"messages":[]}}
"#;
    let result = import_session_from(
        Agent::GeminiCli,
        journal.as_bytes(),
        &ReadOptions::default(),
    )
    .unwrap();
    let [meta] = result.events.as_slice() else {
        panic!("expected only metadata")
    };
    assert!(
        matches!(&meta.value, Event::Meta(update) if update.session_id.as_deref() == Some("s"))
    );
    assert_eq!(lines(&meta.sources), [1, 2]);
}
