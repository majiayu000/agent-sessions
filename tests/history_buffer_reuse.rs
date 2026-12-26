use agent_sessions::*;
use std::io::{BufReader, Cursor};

#[test]
fn history_reuses_lines_without_changing_locations_errors_or_owned_text() {
    for (agent, id, text) in [
        (Agent::ClaudeCode, "sessionId", "display"),
        (Agent::Codex, "session_id", "text"),
    ] {
        let long_text = "x".repeat(80 * 1024);
        let rows = [
            format!("{{\"{id}\":\"first\",\"{text}\":\"{long_text}\"}}\r\n").into_bytes(),
            "\u{2003}\r\n".as_bytes().to_vec(),
            format!("{{\"{id}\":\"second\",\"{text}\":\"α\\n文字\"}}\n").into_bytes(),
            b"\xff\n".to_vec(),
            [vec![b'x'; 100 * 1024], b"\n".to_vec()].concat(),
            b"{bad}\n".to_vec(),
            format!("{{\"{id}\":\"third\",\"{text}\":42}}\n").into_bytes(),
            b"{".to_vec(),
        ];
        let input = rows.concat();
        let start = |i: usize| 27 + rows[..i].iter().map(|row| row.len() as u64).sum::<u64>();
        for strict_fields in [false, true] {
            for tail in [TailMode::Strict, TailMode::AllowIncomplete] {
                for cap in [17, 8192, 131072] {
                    let opts = HistoryOptions {
                        strict_fields,
                        tail,
                        read: RawReadOptions {
                            start_offset: 27,
                            stop_at_byte: Some(start(rows.len())),
                            max_line_bytes: Some(90 * 1024),
                            ..Default::default()
                        },
                    };
                    let mut reader = read_history_from(
                        agent,
                        BufReader::with_capacity(cap, Cursor::new(&input)),
                        &opts,
                    )
                    .unwrap();
                    let first = reader.next().unwrap().unwrap();
                    let second = reader.next().unwrap().unwrap();
                    for (row, index, expected_id, expected_text) in [
                        (&first, 0, "first", long_text.as_str()),
                        (&second, 2, "second", "α\n文字"),
                    ] {
                        assert_eq!(row.session_id.as_deref(), Some(expected_id));
                        assert_eq!(row.value.session_id.as_deref(), Some(expected_id));
                        assert_eq!(row.value.text.as_deref(), Some(expected_text));
                        assert_eq!(row.location.byte_start, start(index));
                        assert_eq!(row.location.byte_end, start(index + 1));
                        assert_eq!(row.location.line_no, index as u64 + 1);
                        assert_eq!(row.location.record_index, index as u64);
                    }
                    for (i, expected) in [
                        (3, LineErrorKind::InvalidUtf8),
                        (4, LineErrorKind::TooLong),
                        (5, LineErrorKind::InvalidJson),
                    ] {
                        assert!(matches!(
                            reader.next().unwrap(),
                            Err(StreamError::Line { line_no, byte_start, kind })
                                if line_no == i as u64 + 1
                                    && byte_start == start(i)
                                    && kind == expected
                        ));
                    }
                    let third = reader.next().unwrap();
                    if strict_fields {
                        assert!(matches!(
                            third,
                            Err(StreamError::Line {
                                line_no: 7,
                                byte_start,
                                kind: LineErrorKind::InvalidField(key),
                            }) if byte_start == start(6) && key == text
                        ));
                    } else {
                        let third = third.unwrap();
                        assert_eq!(third.value.session_id.as_deref(), Some("third"));
                        assert_eq!(third.value.text, None);
                        assert_eq!(third.value.invalid_fields, vec![text]);
                        assert_eq!(third.location.byte_start, start(6));
                    }
                    if tail == TailMode::Strict {
                        assert!(matches!(
                            reader.next().unwrap(),
                            Err(StreamError::Line {
                                line_no: 8,
                                byte_start,
                                kind: LineErrorKind::InvalidJson,
                            }) if byte_start == start(7)
                        ));
                    }
                    assert!(reader.next().is_none());
                    assert!(reader.next().is_none());
                    assert_eq!(first.value.text.as_deref(), Some(long_text.as_str()));
                    assert_eq!(second.value.text.as_deref(), Some("α\n文字"));
                    let summary = reader.finish();
                    assert_eq!(summary.lines, 8);
                    assert_eq!(summary.bytes_read, input.len() as u64);
                    assert_eq!(summary.last_complete_byte, start(3));
                    assert_eq!(
                        summary.line_errors,
                        3 + u64::from(strict_fields) + u64::from(tail == TailMode::Strict)
                    );
                    assert_eq!(summary.truncated_tail, tail == TailMode::AllowIncomplete);
                    assert_eq!(
                        summary.status,
                        if tail == TailMode::Strict {
                            ReadStatus::CompleteWithErrors
                        } else {
                            ReadStatus::IncompleteTail
                        }
                    );
                }
            }
        }
    }
}
