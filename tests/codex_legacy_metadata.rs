use agent_sessions::{Agent, Event, EventKinds, ReadOptions, TailMode, read_from};
use std::io::Cursor;

fn options() -> ReadOptions {
    ReadOptions {
        include: EventKinds::META,
        max_file_bytes: Some(1024 * 1024),
        max_line_bytes: Some(256 * 1024),
        tail: TailMode::AllowIncomplete,
        ..Default::default()
    }
}

#[test]
fn diffy_discovery_recovers_old_headers_without_inventing_timestamp() {
    for timestamp in ["2025-01-01", "2025-01-01T00:00:00Z"] {
        for cwd in [Some("/fixture/project"), None] {
            let mut v = serde_json::json!({"id":"old-session","timestamp":timestamp,"instructions":"ignored"});
            if let Some(cwd) = cwd {
                v["cwd"] = serde_json::json!(cwd);
            }
            let input = format!("{v}\n");
            let mut reader = read_from(Agent::Codex, Cursor::new(&input), &options()).unwrap();
            let event = reader.next().unwrap().unwrap();
            let Event::Meta(meta) = event.value else {
                panic!("metadata required")
            };
            assert_eq!(meta.cwd.as_deref(), cwd);
            assert_eq!(meta.session_id.as_deref(), Some("old-session"));
            assert_eq!(event.session_id.as_deref(), Some("old-session"));
            assert_eq!(event.timestamp_text.as_deref(), Some(timestamp));
            assert_eq!(event.at.is_some(), timestamp.contains('T'));
            assert_eq!(event.record_type, None);
            assert_eq!(event.location.line_no, 1);
            assert_eq!(event.location.byte_start, 0);
            assert_eq!(event.location.byte_end, input.len() as u64);
            assert_eq!(reader.summary().last_complete_byte, input.len() as u64);
            if cwd.is_none() {
                assert!(reader.next().is_none());
                assert!(reader.finish().is_complete());
            } else {
                assert_eq!(
                    reader.finish().status,
                    agent_sessions::ReadStatus::StoppedEarly
                );
            }
        }
    }
}

#[test]
fn narrow_header_controls() {
    let legacy = r#"{"id":"old","timestamp":"2025-01-01","cwd":"/fixture"}"#;
    let typed = r#"{"type":"session_meta","payload":{"id":"typed","cwd":"/typed","source":"cli"}}"#;
    let cases = [
        r#"{"cwd":"/fixture/no-header"}"#,
        r#"{"id":"","timestamp":"2025-01-01"}"#,
        r#"{"id":"old","timestamp":"2025-02-30"}"#,
        r#"{"id":"old","timestamp":"unknown"}"#,
        r#"{"id":"old","timestamp":"2025-01-01","type":null}"#,
        r#"{"id":"old","timestamp":"2025-01-01","cwd":4}"#,
        r#"{"id":"old","timestamp":"2025-01-01","payload":{}}"#,
    ];
    for line in cases {
        let text = format!("{line}\n");
        assert!(
            read_from(Agent::Codex, Cursor::new(text), &options())
                .unwrap()
                .next()
                .unwrap()
                .is_err(),
            "{line}"
        );
    }
    let mut reader = read_from(
        Agent::Codex,
        Cursor::new(format!("{typed}\n{legacy}\n")),
        &options(),
    )
    .unwrap();
    let Event::Meta(meta) = reader.next().unwrap().unwrap().value else {
        panic!("metadata required")
    };
    assert_eq!(meta.cwd.as_deref(), Some("/typed"));
    assert!(reader.next().unwrap().is_err());
    let mut reader = read_from(
        Agent::Codex,
        Cursor::new(format!("\n{legacy}\n")),
        &options(),
    )
    .unwrap();
    assert!(reader.next().unwrap().is_err());
    assert!(
        read_from(
            Agent::Codex,
            Cursor::new(format!("{legacy}\n")),
            &ReadOptions::default()
        )
        .unwrap()
        .next()
        .unwrap()
        .is_err()
    );
    let mut opts = options();
    opts.max_line_bytes = Some(8);
    assert!(
        read_from(Agent::Codex, Cursor::new(format!("{legacy}\n")), &opts)
            .unwrap()
            .next()
            .unwrap()
            .is_err()
    );
}

#[test]
fn stops_at_first_metadata_without_reading_next_line() {
    let legacy = "{\"id\":\"old\",\"timestamp\":\"2025-01-01\",\"cwd\":\"/fixture\"}\n";
    let text = format!("{legacy}invalid next record\n");
    let mut reader = read_from(Agent::Codex, Cursor::new(text), &options()).unwrap();
    assert!(reader.next().unwrap().is_ok());
    assert_eq!(reader.summary().bytes_read, legacy.len() as u64);
    assert_eq!(reader.finish().lines, 1);
}
