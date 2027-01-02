use agent_sessions::*;
use serde_json::{Value, json};
use std::{fs, io::Cursor};

fn row(id: &str, kind: &str, content: Value, flags: Value) -> Value {
    let mut v = json!({
        "type": kind, "uuid": id, "sessionId": "fixture-session", "cwd": "/synthetic",
        "timestamp": "2026-07-30T07:56:53Z",
        "parentUuid": "fixture-parent", "message": {"id": id, "role": kind, "content": content}
    });
    v.as_object_mut()
        .unwrap()
        .extend(flags.as_object().unwrap().clone());
    v
}
fn user(id: &str, text: &str, flags: Value) -> Value {
    row(id, "user", json!(text), flags)
}
fn data(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}
fn opts() -> ReadOptions {
    ReadOptions::default()
}

// Check that the additive paths retain exactly the ordinary serialized events,
// positions and summaries; assert the explicit marker only on user Messages.
fn compare(rows: &[Value], options: &ReadOptions) -> Vec<MessageProvenance> {
    let raw = data(rows);
    let path = tempfile::NamedTempFile::new().unwrap();
    fs::write(path.path(), &raw).unwrap();
    let old = import_session(Agent::ClaudeCode, path.path(), options).unwrap();
    let new =
        import_session_with_message_provenance(Agent::ClaudeCode, path.path(), options).unwrap();
    let from = import_session_from_with_message_provenance(
        Agent::ClaudeCode,
        Cursor::new(raw.as_bytes()),
        options,
    )
    .unwrap();
    assert_eq!(json!(old.summary), json!(new.summary));
    assert_eq!(json!(new.summary), json!(from.summary));
    assert_eq!(old.events.len(), new.events.len());
    assert_eq!(json!(new.events), json!(from.events));

    let mut legacy_reader =
        read_from(Agent::ClaudeCode, Cursor::new(raw.as_bytes()), options).unwrap();
    let mut reader =
        read_from_with_message_provenance(Agent::ClaudeCode, Cursor::new(raw.as_bytes()), options)
            .unwrap();
    let legacy = legacy_reader
        .by_ref()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let stream = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(json!(legacy_reader.finish()), json!(reader.finish()));
    assert_eq!(old.events.len(), stream.len());

    let mut markers = Vec::new();
    for (((a, b), s), l) in old.events.iter().zip(&new.events).zip(&stream).zip(&legacy) {
        assert_eq!(a, &b.item);
        assert_eq!(&s.item, l);
        assert_eq!(b.message_provenance, s.message_provenance);
        let [ImportSource::Record(loc)] = a.sources.as_slice() else {
            panic!("missing location")
        };
        assert_eq!(loc, &s.item.location);
        let native = &rows[loc.record_index as usize];
        let expected = if matches!(&a.value, Event::Message(m) if m.role == Role::User)
            && native["type"] == "user"
        {
            native["isCompactSummary"]
                .as_bool()
                .map(MessageProvenance::ClaudeCompactSummaryFlag)
                .unwrap_or(MessageProvenance::Unspecified)
        } else {
            MessageProvenance::Unspecified
        };
        assert_eq!(b.message_provenance, expected);
        if matches!(&a.value, Event::Message(m) if m.role == Role::User) {
            markers.push(expected);
            let old = project_transcript(Agent::ClaudeCode, native);
            let new = project_transcript_with_message_provenance(Agent::ClaudeCode, native);
            assert_eq!(old, new.item);
            assert_eq!(
                new.message_provenance,
                if old.message.is_some() {
                    expected
                } else {
                    MessageProvenance::Unspecified
                }
            );
        }
    }
    assert_eq!(fs::read_to_string(path.path()).unwrap(), raw);
    markers
}

#[test]
fn raw_seven_markers_and_mixed_user_role_filter_three_not_five() {
    let text = "Synthetic: identical 可读";
    let summary_rows = [
        user(
            "s1",
            text,
            json!({"isCompactSummary": true, "isVisibleInTranscriptOnly": true}),
        ),
        user("s2", text, json!({"isCompactSummary": true})),
        row(
            "s3",
            "user",
            json!([{"type":"text","text":text}]),
            json!({"isCompactSummary": true}),
        ),
        user(
            "s4",
            text,
            json!({"isCompactSummary": true, "isMeta": false}),
        ),
        user(
            "s5",
            text,
            json!({"isCompactSummary": true, "isMeta": true}),
        ),
    ];
    let mut count = 0;
    for r in summary_rows {
        let seen = compare(&[r], &opts());
        assert_eq!(seen, [MessageProvenance::ClaudeCompactSummaryFlag(true)]);
        count += seen.iter().filter(|m| m.is_compact_summary()).count();
    }

    let boundary = row(
        "boundary",
        "system",
        json!("boundary"),
        json!({"subtype":"compact_boundary"}),
    );
    let mixed = [
        user("u1", "first", json!({})),
        boundary.clone(),
        user(
            "s1",
            text,
            json!({"isCompactSummary": true, "isVisibleInTranscriptOnly": true}),
        ),
        user("u2", text, json!({"isCompactSummary": false})),
        boundary,
        user("s2", text, json!({"isCompactSummary": true})),
        user("u3", "last", json!({})),
    ];
    let seen = compare(&mixed, &opts());
    count += seen.iter().filter(|m| m.is_compact_summary()).count();
    assert_eq!(count, 7);
    let raw = data(&mixed);
    let got = import_session_from_with_message_provenance(
        Agent::ClaudeCode,
        Cursor::new(raw.as_bytes()),
        &opts(),
    )
    .unwrap();
    let users: Vec<_> = got
        .events
        .iter()
        .filter(|e| {
            matches!(&e.item.value,Event::Message(m)
        if m.role == Role::User && !m.is_meta && !m.is_sidechain)
        })
        .collect();
    assert_eq!(users.len(), 5);
    let retained: Vec<_> = users
        .iter()
        .filter(|e| !e.is_compact_summary())
        .map(|e| e.item.message_id.as_deref())
        .collect();
    assert_eq!(retained, [Some("u1"), Some("u2"), Some("u3")]);
    assert_eq!(
        got.events.iter().filter(|r| r.is_compact_summary()).count(),
        2
    );
}

#[test]
fn summary_first_and_only_can_be_filtered_without_pruning_archived_events() {
    let summary = user("summary", "same", json!({"isCompactSummary":true}));
    let prompt = user("prompt", "same", json!({"isCompactSummary":false}));
    for rows in [vec![summary.clone()], vec![summary.clone(), prompt.clone()]] {
        let raw = data(&rows);
        let imported = import_session_from_with_message_provenance(
            Agent::ClaudeCode,
            Cursor::new(raw.as_bytes()),
            &opts(),
        )
        .unwrap();
        let selected = imported.events.iter().find_map(|e| match &e.item.value {
            Event::Message(m) if m.role == Role::User && !e.is_compact_summary() => {
                Some(e.item.message_id.as_deref().unwrap())
            }
            _ => None,
        });
        assert_eq!(selected, (rows.len() > 1).then_some("prompt"));
        assert_eq!(
            imported
                .events
                .iter()
                .filter(|e| matches!(e.item.value, Event::Message(_)))
                .count(),
            rows.len()
        );
        assert_eq!(
            imported
                .events
                .iter()
                .filter(|e| e.is_compact_summary())
                .count(),
            1
        );
    }
    // Equal-width native records with the same text, IDs, flags and positions
    // after legacy projection; only the raw flag can distinguish them.
    let mut positive = user("same", "same", json!({"isCompactSummary":true})).to_string();
    let negative = user("same", "same", json!({"isCompactSummary":false})).to_string();
    positive.push(' ');
    assert_eq!(positive.len(), negative.len());
    let read = |raw: &str| {
        read_from_with_message_provenance(Agent::ClaudeCode, Cursor::new(raw.as_bytes()), &opts())
            .unwrap()
            .map(Result::unwrap)
            .find(|e| matches!(e.item.value, Event::Message(_)))
            .unwrap()
    };
    let yes = read(&positive);
    let no = read(&negative);
    assert_eq!(yes.item, no.item);
    assert_eq!(
        yes.message_provenance,
        MessageProvenance::ClaudeCompactSummaryFlag(true)
    );
    assert_eq!(
        no.message_provenance,
        MessageProvenance::ClaudeCompactSummaryFlag(false)
    );
}

#[test]
fn only_the_explicit_top_level_boolean_on_claude_user_messages_is_evidence() {
    let rows = [
        user("ordinary", "same", json!({})),
        user(
            "visibility",
            "same",
            json!({"isVisibleInTranscriptOnly":true}),
        ),
        user("meta", "same", json!({"isMeta":true})),
        user("side", "same", json!({"isSidechain":true})),
        user("text-flag", "same", json!({"isCompactSummary":"true"})),
        user("null-flag", "same", json!({"isCompactSummary":null})),
        user("array-flag", "same", json!({"isCompactSummary":[true]})),
        user(
            "object-flag",
            "same",
            json!({"isCompactSummary":{"value":true}}),
        ),
        user("number-flag", "same", json!({"isCompactSummary":1})),
        json!({"type":"user","message":{"content":"same","isCompactSummary":true}}),
        row(
            "assistant",
            "assistant",
            json!("same"),
            json!({"isCompactSummary":true}),
        ),
        row(
            "system",
            "system",
            json!("same"),
            json!({"isCompactSummary":true}),
        ),
    ];
    assert!(
        compare(&rows, &opts())
            .into_iter()
            .all(|m| m == MessageProvenance::Unspecified)
    );
    let codex = json!({"type":"response_item","isCompactSummary":true,"payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"same"}]}});
    let raw = data(std::slice::from_ref(&codex));
    let old = import_session_from(Agent::Codex, Cursor::new(raw.as_bytes()), &opts()).unwrap();
    let new = import_session_from_with_message_provenance(
        Agent::Codex,
        Cursor::new(raw.as_bytes()),
        &opts(),
    )
    .unwrap();
    assert!(!new.events.is_empty());
    assert_eq!(
        old.events,
        new.events
            .iter()
            .map(|e| e.item.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        new.events
            .iter()
            .all(|e| e.message_provenance == MessageProvenance::Unspecified)
    );
    let p = project_transcript_with_message_provenance(Agent::Codex, &codex);
    assert!(p.item.message.is_some());
    assert_eq!(p.message_provenance, MessageProvenance::Unspecified);
}

#[test]
fn masks_and_interleaved_non_message_events_keep_legacy_semantics() {
    let mut assistant = row("assistant", "assistant", json!([]), json!({}));
    assistant["message"]["usage"] = json!({"input_tokens":10,"output_tokens":2});
    let rows = [
        row(
            "summary",
            "user",
            json!([{"type":"text","text":"one","citations":[]},{"type":"text","text":"two"}]),
            json!({"isCompactSummary":true}),
        ),
        assistant,
        user("ordinary", "three", json!({})),
    ];
    for include in [
        EventKinds::ALL,
        EventKinds::MESSAGE,
        EventKinds::META,
        EventKinds::CONTENT,
        EventKinds::USAGE,
        EventKinds::TOOL_CALL,
        EventKinds::META.union(EventKinds::MESSAGE),
    ] {
        for accounting in [AccountingPolicy::Strict, AccountingPolicy::UsageStatistics] {
            let got = compare(
                &rows,
                &ReadOptions {
                    include,
                    accounting,
                    ..opts()
                },
            );
            assert_eq!(
                got.iter().filter(|m| m.is_compact_summary()).count(),
                usize::from(include.contains(EventKinds::MESSAGE))
            );
        }
    }
}

#[test]
fn streaming_errors_empty_records_eof_stop_and_finish_match_legacy() {
    let first = data(&[user("summary", "one", json!({"isCompactSummary":true}))]);
    let next = data(&[user("ordinary", "two", json!({}))]);
    let wire = format!(
        "{first}\n{{broken}}\n[]\n{{\"type\":\"user\",\"message\":{{}},\"isCompactSummary\":true}}\n{next}{{\"type\":"
    );
    let options = ReadOptions {
        tail: TailMode::AllowIncomplete,
        ..opts()
    };
    let mut old = read_from(Agent::ClaudeCode, Cursor::new(wire.as_bytes()), &options).unwrap();
    let mut new = read_from_with_message_provenance(
        Agent::ClaudeCode,
        Cursor::new(wire.as_bytes()),
        &options,
    )
    .unwrap();
    let mut count = 0;
    loop {
        match (old.next(), new.next()) {
            (Some(Ok(a)), Some(Ok(b))) => {
                assert_eq!(a, b.item);
                count += usize::from(b.is_compact_summary());
                if matches!(&b.item.value,Event::Message(m) if m.text=="two") {
                    assert!(!b.is_compact_summary());
                }
            }
            (Some(Err(a)), Some(Err(b))) => assert_eq!(a.to_string(), b.to_string()),
            (None, None) => break,
            other => panic!("reader difference: {other:?}"),
        }
        assert_eq!(json!(old.summary()), json!(new.summary()));
    }
    assert_eq!(count, 1);
    assert_eq!(json!(old.finish()), json!(new.finish()));

    for options in [
        opts(),
        ReadOptions {
            stop_at_byte: Some(first.len() as u64),
            ..opts()
        },
        ReadOptions {
            max_line_bytes: Some(first.len() - 1),
            ..opts()
        },
    ] {
        let wire = format!("{first}{next}");
        let mut old = read_from(Agent::ClaudeCode, Cursor::new(wire.as_bytes()), &options).unwrap();
        let mut new = read_from_with_message_provenance(
            Agent::ClaudeCode,
            Cursor::new(wire.as_bytes()),
            &options,
        )
        .unwrap();
        match (old.next().unwrap(), new.next().unwrap()) {
            (Ok(a), Ok(b)) => assert_eq!(a, b.item),
            (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string()),
            other => panic!("{other:?}"),
        }
        // A pending Message may remain; finish must not drain it or promote a checkpoint.
        assert_eq!(json!(old.finish()), json!(new.finish()));
        let mut old = read_from(Agent::ClaudeCode, Cursor::new(wire.as_bytes()), &options).unwrap();
        let mut new = read_from_with_message_provenance(
            Agent::ClaudeCode,
            Cursor::new(wire.as_bytes()),
            &options,
        )
        .unwrap();
        assert_eq!(
            old.by_ref()
                .map(|e| e.map_err(|e| e.to_string()))
                .collect::<Vec<_>>(),
            new.by_ref()
                .map(|e| e.map(|e| e.item).map_err(|e| e.to_string()))
                .collect::<Vec<_>>()
        );
        assert_eq!(json!(old.finish()), json!(new.finish()));
    }
}

#[test]
fn file_reader_retains_implicit_subagent_and_archive_budget_errors() {
    let directory = tempfile::tempdir().unwrap();
    let sub = directory.path().join("subagents");
    fs::create_dir(&sub).unwrap();
    let path = sub.join("fixture.jsonl");
    let raw = data(&[user("summary", "one", json!({"isCompactSummary":true}))]);
    fs::write(&path, &raw).unwrap();
    let file = SessionFile::inspect(Agent::ClaudeCode, &path).unwrap();
    let old = read(&file, &opts())
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let new = read_with_message_provenance(&file, &opts())
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(old, new.iter().map(|e| e.item.clone()).collect::<Vec<_>>());
    let summary = new.iter().find(|e| e.is_compact_summary()).unwrap();
    assert!(matches!(&summary.item.value,Event::Message(m) if m.is_sidechain));
    // Preserve the exact archive error variant, not just its display text.
    let tiny = ReadOptions {
        max_file_bytes: Some(1),
        ..opts()
    };
    assert!(matches!(
        import_session(Agent::ClaudeCode, &path, &tiny),
        Err(ImportError::Read(ReadError::TooLarge { limit: 1 }))
    ));
    assert!(matches!(
        import_session_with_message_provenance(Agent::ClaudeCode, &path, &tiny),
        Err(ImportError::Read(ReadError::TooLarge { limit: 1 }))
    ));
}

#[test]
fn string_and_array_content_have_identical_explicit_flag_policy() {
    let variants = [
        json!({}),
        json!({"isCompactSummary":true,"isVisibleInTranscriptOnly":true}),
        json!({"isCompactSummary":true}),
        json!({"isVisibleInTranscriptOnly":true}),
        json!({"isCompactSummary":false}),
        json!({"isMeta":true}),
        json!({"isMeta":false,"isCompactSummary":true}),
    ];
    let mut markers = 0;
    for flags in variants {
        for content in [json!("same"), json!([{"type":"text","text":"same"}])] {
            let row = row("fixture", "user", content, flags.clone());
            let expected = flags["isCompactSummary"]
                .as_bool()
                .map(MessageProvenance::ClaudeCompactSummaryFlag)
                .unwrap_or_default();
            assert_eq!(compare(&[row], &opts()), [expected]);
            markers += usize::from(expected.is_compact_summary());
        }
    }
    assert_eq!(markers, 6);
    let array = json!([{"type":"user","message":{"content":"inside"},"isCompactSummary":true}]);
    let view = project_transcript_with_message_provenance(Agent::ClaudeCode, &array);
    assert_eq!(view.item, project_transcript(Agent::ClaudeCode, &array));
    assert_eq!(view.message_provenance, MessageProvenance::Unspecified);
}
