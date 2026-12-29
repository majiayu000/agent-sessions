use agent_sessions::*;
use serde_json::json;
use std::io::Cursor;

#[test]
fn usage_only_accepts_native_usage_record_without_message_content() {
    let row = json!({"type":"assistant","message":{"id":"fixture","usage":{"input_tokens":1}}})
        .to_string();
    let opts = ReadOptions {
        include: EventKinds::USAGE,
        ..Default::default()
    };
    let mut reader = read_from(Agent::ClaudeCode, Cursor::new(row), &opts).unwrap();
    let events = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].location.event_index, 2);
    assert!(reader.finish().is_complete());
}

#[test]
fn malformed_unselected_payload_does_not_block_messages() {
    let row =
        json!({"type":"assistant","message":{"content":"keep","usage":{"input_tokens":"bad"}}})
            .to_string();
    let opts = ReadOptions {
        include: EventKinds::MESSAGE,
        ..Default::default()
    };
    let events = read_from(Agent::ClaudeCode, Cursor::new(row), &opts)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(matches!(&events[0].value,Event::Message(m) if m.text=="keep"));
}

#[test]
fn malformed_meta_flag_is_an_error_not_false() {
    let row = json!({"type":"user","isMeta":"true","message":{"content":"context"}}).to_string();
    let mut reader =
        read_from(Agent::ClaudeCode, Cursor::new(row), &ReadOptions::default()).unwrap();
    assert!(matches!(
        reader.next(),
        Some(Err(StreamError::Line {
            kind: LineErrorKind::InvalidField(_),
            ..
        }))
    ));
}

#[test]
fn usage_does_not_inherit_a_different_claude_messages_model() {
    let rows = [
        json!({"type":"assistant","message":{"model":"model-one","usage":{"input_tokens":1}}}),
        json!({"type":"assistant","message":{"usage":{"input_tokens":2}}}),
    ];
    let data = rows
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let opts = ReadOptions {
        include: EventKinds::USAGE,
        ..Default::default()
    };
    let events = read_from(Agent::ClaudeCode, Cursor::new(data), &opts)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(matches!(&events[1].value,Event::Usage(u) if u.model.is_none()));
}

#[test]
fn all_projection_diagnostics_and_unknown_counters_still_work() {
    let data = "{\"type\":\"future\"}\n{\"type\":\"assistant\",\"message\":{\"usage\":{}}}\n";
    let opts = ReadOptions {
        include: EventKinds::USAGE,
        ..Default::default()
    };
    let mut reader = read_from(Agent::ClaudeCode, Cursor::new(data), &opts).unwrap();
    assert!(reader.next().unwrap().is_err());
    assert!(reader.next().is_none());
    let summary = reader.finish();
    assert_eq!(summary.unknown_types["future"], 1);
    assert_eq!(summary.line_errors, 1);
}

#[test]
fn archival_projection_keeps_empty_meta_and_tolerant_text() {
    let row = json!({"type":"user","isMeta":true,"timestamp":"bad","createdAt":100,"message":{"content":[{}, {"type":"text","text":"你好"},{"type":"output_text","text":42},{"type":"input_text","text":"next"}]}});
    let message = project_conversation(&row).unwrap();
    assert_eq!(message.role, Role::User);
    assert_eq!(message.text, "你好\nnext");
    assert_eq!(message.created_at_epoch, None);
    assert_eq!(
        project_conversation(&json!({"type":"assistant"}))
            .unwrap()
            .text,
        ""
    );
    assert!(
        project_conversation(
            &json!({"type":"response_item","payload":{"type":"message","role":"developer"}})
        )
        .is_none()
    );
    assert!(
        project_conversation(&json!({"type":"response_item","payload":{"content":[]}})).is_none()
    );
    for value in [
        json!(i64::MAX),
        json!(" 42 "),
        json!(" 2026-01-01T00:00:00Z "),
    ] {
        assert!(tolerant_timestamp_epoch(&json!({"timestamp":value})).is_some());
    }
    assert_eq!(
        tolerant_timestamp_epoch(&json!({"timestamp":null,"createdAt":42})),
        None
    );
}

#[test]
fn native_function_projection_preserves_types_and_missing_fields() {
    for arguments in [json!("{}"), json!({"cmd":"true"}), json!(null)] {
        let row = json!({"type":"response_item","payload":{"type":"function_call","arguments":arguments}});
        assert_eq!(
            project_codex_function(&row),
            Some(CodexFunction::Call {
                call_id: None,
                name: None,
                arguments: row.pointer("/payload/arguments")
            })
        );
    }
    let row = json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"one","output":{"text":"not a string"}}});
    let Some(CodexFunction::Output { call_id, output }) = project_codex_function(&row) else {
        panic!("output projection")
    };
    assert_eq!(call_id, Some("one"));
    assert!(output.unwrap().is_object());
    assert!(
        project_codex_function(
            &json!({"type":"response_item","payload":{"type":"custom_tool_call"}})
        )
        .is_none()
    );
}

#[test]
fn transcript_preserves_legacy_and_role_specific_text_and_metadata() {
    let legacy =
        json!({"type":"response_item","payload":{"content":[{"type":"text","text":"legacy"}]}});
    assert_eq!(
        project_transcript(Agent::Codex, &legacy)
            .message
            .unwrap()
            .text,
        "legacy"
    );
    let current = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"user"},{"type":"output_text","text":"excluded"}]}});
    assert_eq!(
        project_transcript(Agent::Codex, &current)
            .message
            .unwrap()
            .text,
        "user"
    );
    let meta = json!({"type":"session_meta","model":"old-model","timestamp":"bad","payload":{"timestamp":"2026-01-01T00:00:00.123Z","source":"exec","originator":"Codex Desktop"}});
    let projected = project_transcript(Agent::Codex, &meta);
    assert_eq!(projected.meta.origin, Some(Origin::Exec));
    assert_eq!(projected.meta.model.as_deref(), Some("old-model"));
    assert_eq!(projected.at.unwrap().subsec_millisecond(), 123);
    let claude = json!({"type":"user","isMeta":true,"message":{"content":[{"type":"text","text":""},{"type":"text","text":"你好"},{"type":"input_text","text":"excluded"}]}});
    let message = project_transcript(Agent::ClaudeCode, &claude)
        .message
        .unwrap();
    assert!(message.is_meta);
    assert_eq!(message.first_text(), Some(""));
    assert_eq!(message.text, "\n你好");
}

#[test]
fn pi_transcript_uses_the_same_message_timestamp_as_the_stream() {
    for (outer, inner) in [
        (json!("1970-01-01T00:00:02Z"), json!(1000)),
        (json!("1970-01-01T00:00:02Z"), json!("invalid")),
        (json!(null), json!(1000)),
    ] {
        let row = json!({"type":"message","timestamp":outer,
            "message":{"role":"user","content":"hello","timestamp":inner}});
        let data = row.to_string();
        let mut stream = read_from(Agent::Pi, Cursor::new(data), &ReadOptions::default()).unwrap();
        let expected = stream.next().unwrap().unwrap();
        let Event::Message(expected_message) = expected.value else {
            panic!("expected a Pi message");
        };
        let projected = project_transcript(Agent::Pi, &row);
        assert_eq!(projected.message, Some(expected_message));
        assert_eq!(projected.at, expected.at);
    }
}

#[test]
fn timestamp_projection_retains_offsets_and_floors_pre_epoch_seconds() {
    let row = json!({"type":"session_meta","timestamp":"1970-01-01T00:59:59.125+01:00"});
    assert_eq!(tolerant_timestamp_epoch(&row), Some(-1));
    let projection = project_transcript(Agent::Codex, &row);
    assert_eq!(
        serde_json::to_value(projection.at).unwrap(),
        json!("1969-12-31T23:59:59.125Z"),
    );
}

#[test]
fn goose_fractional_seconds_parse_on_both_sides_of_the_unix_epoch() {
    for (created, expected_nanos) in [
        (1.25, 1_250_000_000),
        (-1.25, -1_250_000_000),
        (-0.999_999_999_999_999_9, -1_000_000_000),
        (-1e-18, -1),
    ] {
        let export = json!({"id":"g","conversation":[
            {"id":"u","role":"user","created":created,"content":[{"type":"text","text":"request"}]}
        ]});
        let imported = import_session_from(
            Agent::Goose,
            Cursor::new(export.to_string()),
            &ReadOptions::default(),
        )
        .unwrap();
        let message = imported
            .events
            .iter()
            .find(|event| matches!(event.value, Event::Message(_)))
            .expect("expected Goose message");
        assert_eq!(message.at.unwrap().as_nanosecond(), expected_nanos);
    }
}

#[test]
fn explicit_directory_preserves_root_and_reports_absence() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("subagents/explicit");
    std::fs::create_dir_all(root.join("subagents")).unwrap();
    std::fs::write(root.join("one.jsonl"), "{}").unwrap();
    std::fs::write(root.join("subagents/two.jsonl"), "{}").unwrap();
    let result = discover_directory(Agent::ClaudeCode, &root, &DiscoverFilter::default());
    assert_eq!(result.files.len(), 1);
    assert!(result.errors.is_empty());
    assert_eq!(result.files[0].kind, FileKind::Subagent);
    let result = discover_directory(
        Agent::Codex,
        &root.join("missing"),
        &DiscoverFilter::default(),
    );
    assert_eq!(result.errors.len(), 1);
    assert_eq!(
        result.errors[0].operation,
        DiscoverOperation::DirectoryMetadata
    );
}

#[test]
fn history_preserves_native_out_of_range_timestamp_and_physical_lines() {
    let opts = HistoryOptions {
        strict_fields: false,
        ..Default::default()
    };
    let data = format!("\u{2003}\n{{\"ts\":{}}}\n", i64::MAX);
    // Rust strings cannot contain invalid UTF-8; append the failing byte separately.
    let mut data = data.into_bytes();
    data.push(255);
    let mut reader = read_history_from(Agent::Codex, std::io::Cursor::new(data), &opts).unwrap();
    let row = reader.next().unwrap().unwrap();
    assert_eq!(row.location.line_no, 2);
    assert_eq!(row.value.timestamp, Some(i64::MAX));
    assert_eq!(row.value.at, None);
    assert!(matches!(
        reader.next().unwrap(),
        Err(StreamError::Line {
            line_no: 3,
            kind: LineErrorKind::InvalidUtf8,
            ..
        })
    ));
}

#[test]
fn history_io_error_reports_physical_line_after_blank_records() {
    struct FailsAtEnd(std::io::Cursor<Vec<u8>>);
    impl std::io::Read for FailsAtEnd {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(bytes)
        }
    }
    impl std::io::BufRead for FailsAtEnd {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            if self.0.position() as usize == self.0.get_ref().len() {
                Err(std::io::Error::other("synthetic read failure"))
            } else {
                self.0.fill_buf()
            }
        }
        fn consume(&mut self, amount: usize) {
            self.0.consume(amount);
        }
    }
    let source = FailsAtEnd(std::io::Cursor::new(b"\n\n".to_vec()));
    let mut reader = read_history_from(Agent::Codex, source, &HistoryOptions::default()).unwrap();
    assert!(matches!(reader.next(), Some(Err(StreamError::Io(_)))));
    assert_eq!(reader.next_line_no(), 3);
}

#[test]
fn codex_automation_fallback_preserves_explicit_source_priority() {
    for (payload, expected) in [
        (
            json!({"thread_source":"automation","originator":"Codex Desktop"}),
            Origin::Exec,
        ),
        (json!({"originator":"codex_work_desktop"}), Origin::Ide),
        (
            json!({"thread_source":"automation","source":{"subagent":{}}}),
            Origin::Subagent,
        ),
        (
            json!({"thread_source":"automation","source":"cli"}),
            Origin::Interactive,
        ),
    ] {
        let row = json!({"type":"session_meta","payload":payload});
        assert_eq!(
            project_transcript(Agent::Codex, &row).meta.origin,
            Some(expected)
        );
    }
}

#[test]
fn progress_only_validates_selected_tool_content() {
    let row = r#"{"type":"progress","data":{"message":{"message":{"content":42}}}}"#;
    for include in [EventKinds::USAGE, EventKinds::MESSAGE, EventKinds::META] {
        let mut reader = read_from(
            Agent::ClaudeCode,
            Cursor::new(row),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(reader.next().is_none());
        let summary = reader.finish();
        assert!(summary.is_complete());
        assert_eq!(summary.last_complete_byte, row.len() as u64);
    }
    for include in [
        EventKinds::TOOL_CALL,
        EventKinds::TOOL_RESULT,
        EventKinds::ALL,
    ] {
        let mut reader = read_from(
            Agent::ClaudeCode,
            Cursor::new(row),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            matches!(reader.next(),Some(Err(StreamError::Line {kind:LineErrorKind::InvalidField(ref field),..})) if field=="content")
        );
        assert!(reader.next().is_none());
        assert_eq!(reader.finish().status, ReadStatus::CompleteWithErrors);
    }
}

#[test]
fn archival_text_keeps_join_semantics_without_transcript_ranges() {
    for (content, expected, expected_ranges) in [
        (json!("你好"), "你好", std::iter::once(0..6).collect()),
        (
            json!([{"type":"text","text":""},{"type":"text","text":"é"},{"type":"text","text":""},{"type":"text","text":"中"},{"type":"text","text":42},{"type":"image","text":"ignored"}]),
            "\né\n\n中",
            vec![0..0, 1..3, 4..4, 5..8],
        ),
        (
            json!(["ignored",{"type":"text","text":"one\ntwo"}]),
            "one\ntwo",
            std::iter::once(0..7).collect(),
        ),
        (json!({"type":"text","text":"ignored"}), "", vec![]),
    ] {
        let row = json!({"type":"user","message":{"content":content}});
        assert_eq!(project_conversation(&row).unwrap().text, expected);
        let message = project_transcript(Agent::ClaudeCode, &row).message;
        if expected.is_empty() {
            assert!(message.is_none());
        } else {
            let message = message.unwrap();
            assert_eq!(message.text, expected);
            assert_eq!(message.text_segments, expected_ranges);
        }
    }
}
