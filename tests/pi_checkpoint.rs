use agent_sessions::*;
use std::io::Cursor;

// Synthetic Pi v3 records; see pi-mono 6f66956d, buildSessionProjection.
fn snapshot(rows: &str, include: EventKinds) -> SessionImport {
    let opts = ReadOptions {
        include,
        ..Default::default()
    };
    let result = import_session_from(Agent::Pi, Cursor::new(rows), &opts).unwrap();
    assert!(result.summary.is_supported(), "{:?}", result.summary);
    result
}

fn messages(result: &SessionImport) -> Vec<(&str, &str, Role)> {
    result
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::Message(m) => Some((e.record_id.as_deref().unwrap(), m.text.as_str(), m.role)),
            _ => None,
        })
        .collect()
}

#[test]
fn latest_compaction_replaces_older_summary_but_keeps_notes_edits_and_usage() {
    let rows = r#"{"type":"session","version":3,"id":"s"}
{"type":"message","id":"q","parentId":null,"message":{"role":"user","content":"before"}}
{"type":"compaction","id":"c1","parentId":"q","summary":"old summary","firstKeptEntryId":"q","usage":{"input":4}}
{"type":"branch_summary","id":"b","parentId":"c1","summary":"branch note"}
{"type":"compaction","id":"c2","parentId":"b","summary":"current summary","firstKeptEntryId":"q","usage":{"input":7}}
{"type":"context_edit","id":"e","parentId":"c2","targetId":"q","replacement":{"content":"edited"}}
"#;
    let all = snapshot(rows, EventKinds::ALL);
    assert_eq!(
        messages(&all),
        [
            ("c2", "current summary", Role::System),
            ("q", "edited", Role::User),
            ("b", "branch note", Role::System)
        ]
    );
    let usage: Vec<_> = all
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::Usage(u) => Some(u.counts.input),
            _ => None,
        })
        .collect();
    assert_eq!(usage, [Some(4), Some(7)]);
    assert!(all.events.iter().any(|e| matches!(&e.value, Event::Content(c) if c.kind == "compaction" && c.data["summary"] == "old summary")));
    assert!(
        all.events
            .iter()
            .any(|e| e.record_id.as_deref() == Some("q") && e.sources.len() == 2)
    );
    // The streaming API still reports physical records, not the resolved snapshot.
    let stream = read_from(Agent::Pi, Cursor::new(rows), &ReadOptions::default()).unwrap();
    assert!(
        stream
            .map(Result::unwrap)
            .any(|e| matches!(e.value,Event::Message(m) if m.text == "old summary"))
    );
}

#[test]
fn checkpoint_precedes_summary_and_supersedes_only_pre_boundary_system_messages() {
    let rows = r#"{"type":"session","version":3,"id":"s"}
{"type":"message","id":"q","parentId":null,"message":{"role":"user","content":"question"}}
{"type":"message","id":"s1","parentId":"q","message":{"role":"system","content":"stale"}}
{"type":"compaction","id":"c","parentId":"s1","summary":"summary","firstKeptEntryId":"q","systemMessage":{"role":"system","content":[{"type":"text","text":"当前"},{"type":"text","text":"context"}],"sections":{"demo":"section"}}}
{"type":"message","id":"s2","parentId":"c","message":{"role":"system","content":"follow-up"}}
"#;
    let all = snapshot(rows, EventKinds::ALL);
    assert_eq!(
        messages(&all),
        [
            ("c", "当前\ncontext", Role::System),
            ("c", "summary", Role::System),
            ("q", "question", Role::User),
            ("s2", "follow-up", Role::System)
        ]
    );
    let checkpoint = all
        .events
        .iter()
        .find(|e| matches!(&e.value,Event::Message(m) if m.first_text() == Some("当前")))
        .unwrap();
    assert!(matches!(checkpoint.sources.as_slice(), [ImportSource::Record(l)] if l.line_no == 4));
    assert_eq!(checkpoint.session_id.as_deref(), Some("s"));
    assert!(all.events.iter().any(|e| matches!(&e.value,Event::Content(c) if c.data.pointer("/systemMessage/sections/demo").and_then(|d|d.as_str()) == Some("section"))));
    for include in [EventKinds::MESSAGE, EventKinds::CONTENT] {
        let projected = snapshot(rows, include);
        let expected: Vec<_> = all
            .events
            .iter()
            .filter(|e| match e.value {
                Event::Message(_) => include == EventKinds::MESSAGE,
                Event::Content(_) => include == EventKinds::CONTENT,
                _ => false,
            })
            .cloned()
            .collect();
        assert_eq!(projected.events, expected);
    }
}
