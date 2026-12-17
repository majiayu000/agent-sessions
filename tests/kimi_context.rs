use agent_sessions::*;
use std::io::Cursor;

#[test]
fn role_records_keep_stream_timestamps_and_ids_in_snapshots() {
    let input = [
        r#"{"role":"user","content":"ask","timestamp":1700000000.25,"uuid":"a"}"#,
        r#"{"role":"assistant","content":"reply","timestamp":1700000001}"#,
        r#"{"role":"user","content":"next","timestamp":"2026-01-01T00:00:00Z"}"#,
        r#"{"role":"assistant","content":"done"}"#,
    ]
    .join("\n");
    let opts = ReadOptions::default();
    let stream = read_from(Agent::KimiCli, Cursor::new(&input), &opts)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let snapshot = import_session_from(Agent::KimiCli, Cursor::new(&input), &opts).unwrap();
    assert!(snapshot.summary.is_supported());
    assert_eq!(stream.len(), 4);
    assert_eq!(stream[0].at.unwrap().as_millisecond(), 1_700_000_000_250);
    assert_eq!(stream[0].record_id.as_deref(), Some("a"));
    assert_eq!(stream[1].at.unwrap().as_second(), 1_700_000_001);
    assert_eq!(
        stream[2].timestamp_text.as_deref(),
        Some("2026-01-01T00:00:00Z")
    );
    assert_eq!(stream[3].at, None);
    assert_eq!(snapshot.events.len(), stream.len());
    for (row, event) in stream.into_iter().zip(snapshot.events) {
        assert_eq!(event.at, row.at);
        assert_eq!(event.timestamp_text, row.timestamp_text);
        assert_eq!(event.record_id, row.record_id);
        assert_eq!(event.value, row.value);
        // Snapshot sources identify the physical record, not the projected event slot.
        assert_eq!(
            event.sources,
            [ImportSource::Record(Location {
                event_index: 0,
                ..row.location
            })]
        );
    }
}
