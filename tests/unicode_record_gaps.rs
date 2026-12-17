use agent_sessions::{
    Agent, Event, EventKinds, ImportSource, LineErrorKind, RawReadOptions, ReadOptions, ReadStatus,
    StreamError, import_session_from, read_from, read_raw_from,
};
use serde_json::json;
use std::io::{BufReader, Cursor};

#[test]
fn unicode_only_gaps_preserve_positions_in_the_stream_and_replayed_snapshot() {
    let gap = "\u{00a0}\u{2003}\u{3000}\r\n";
    let text = "　保留两端的空白 🍵\u{00a0}";
    let row = json!({"type":"message","id":"m","role":"user","content":text});
    let data = format!("{gap}{row}\n{gap}");
    let input = || BufReader::with_capacity(1, Cursor::new(data.as_bytes()));
    let opts = ReadOptions {
        include: EventKinds::MESSAGE,
        ..Default::default()
    };
    let mut reader = read_from(Agent::CodeBuddy, input(), &opts).unwrap();
    let events = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0].value, Event::Message(m) if m.text==text));
    let loc = &events[0].location;
    assert_eq!(
        (loc.line_no, loc.byte_start, loc.byte_end),
        (2, gap.len() as u64, (data.len() - gap.len()) as u64)
    );
    let snapshot = import_session_from(Agent::CodeBuddy, input(), &opts).unwrap();
    assert_eq!(snapshot.events.len(), 1);
    assert_eq!(snapshot.events[0].value, events[0].value);
    assert!(
        matches!(snapshot.events[0].sources.as_slice(), [ImportSource::Record(r)] if (r.line_no,r.byte_start,r.byte_end)==(loc.line_no,loc.byte_start,loc.byte_end))
    );
    for summary in [reader.finish(), snapshot.summary] {
        assert!(summary.is_supported());
        assert_eq!(
            (
                summary.lines,
                summary.bytes_read,
                summary.last_complete_byte
            ),
            (3, data.len() as u64, data.len() as u64)
        );
    }
    let raw = read_raw_from(input(), &RawReadOptions::default())
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(raw.len(), 3);
    assert_eq!(raw[0].bytes, gap.as_bytes());
    assert_eq!(raw[2].bytes, gap.as_bytes());
}
#[test]
fn a_nonblank_gap_is_not_repaired_and_utf8_errors_remain_visible() {
    let data = b"\xe3\x80\x80\n\xe3\x80\x80{}\n\xff\n";
    let mut reader =
        read_from(Agent::CodeBuddy, Cursor::new(data), &ReadOptions::default()).unwrap();
    assert!(matches!(
        reader.next(),
        Some(Err(StreamError::Line {
            line_no: 2,
            kind: LineErrorKind::InvalidJson,
            ..
        }))
    ));
    assert!(matches!(
        reader.next(),
        Some(Err(StreamError::Line {
            line_no: 3,
            kind: LineErrorKind::InvalidUtf8,
            ..
        }))
    ));
    assert!(reader.next().is_none());
    let summary = reader.finish();
    assert_eq!(summary.status, ReadStatus::CompleteWithErrors);
    assert_eq!((summary.line_errors, summary.last_complete_byte), (2, 4));
}
