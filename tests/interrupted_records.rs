use agent_sessions::{
    Agent, Event, EventKinds, LineErrorKind, RawReadOptions, ReadOptions, ReadStatus, StreamError,
    read_from, read_raw_from,
};
use std::io::{self, BufReader, Cursor, ErrorKind, Read};

struct Once<'a> {
    bytes: Cursor<&'a [u8]>,
    at: u64,
    fault: Option<ErrorKind>,
}
impl Read for Once<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.bytes.position() == self.at
            && let Some(kind) = self.fault.take()
        {
            return Err(kind.into());
        }
        self.bytes.read(buf)
    }
}
fn source(data: &[u8], at: u64, kind: ErrorKind) -> BufReader<Once<'_>> {
    BufReader::with_capacity(
        1,
        Once {
            bytes: Cursor::new(data),
            at,
            fault: Some(kind),
        },
    )
}
#[test]
fn a_temporary_interruption_does_not_discard_a_split_utf8_record() {
    let text = "{\"type\":\"user\",\"message\":{\"content\":\"晴🧩\"}}\r\n";
    let bytes = text.as_bytes();
    for at in [0, (text.find('🧩').unwrap() + 1) as u64, bytes.len() as u64] {
        let opts = ReadOptions {
            include: EventKinds::MESSAGE,
            ..Default::default()
        };
        let mut r = read_from(
            Agent::ClaudeCode,
            source(bytes, at, ErrorKind::Interrupted),
            &opts,
        )
        .unwrap();
        let events = r.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0].value,Event::Message(m) if m.text=="晴🧩"));
        assert_eq!(events[0].location.byte_end, bytes.len() as u64);
        let s = r.finish();
        assert_eq!(s.status, ReadStatus::Complete);
        assert_eq!(
            (s.lines, s.line_errors, s.last_complete_byte),
            (1, 0, bytes.len() as u64)
        );
    }
}
#[test]
fn interruption_while_draining_still_reports_an_oversized_row_once() {
    let options = RawReadOptions {
        max_line_bytes: Some(3),
        ..Default::default()
    };
    let mut r = read_raw_from(
        source(b"abcde\r\nok\n", 5, ErrorKind::Interrupted),
        &options,
    )
    .unwrap();
    assert!(matches!(
        r.next(),
        Some(Err(StreamError::Line {
            line_no: 1,
            kind: LineErrorKind::TooLong,
            ..
        }))
    ));
    let next = r.next().unwrap().unwrap();
    assert_eq!(next.bytes, b"ok\n");
    assert_eq!((next.byte_start, next.byte_end, next.line_no), (7, 10, 2));
    assert!(r.next().is_none());
    let s = r.finish();
    assert_eq!(s.status, ReadStatus::CompleteWithErrors);
    assert_eq!(
        (s.line_errors, s.bytes_read, s.delivered_through),
        (1, 10, 0)
    );
}
#[test]
fn nonretryable_io_still_fails_once_and_preserves_the_prior_prefix() {
    let mut r = read_raw_from(
        source(b"ok\nnext\n", 5, ErrorKind::Other),
        &RawReadOptions::default(),
    )
    .unwrap();
    assert_eq!(r.next().unwrap().unwrap().bytes, b"ok\n");
    assert!(matches!(r.next(),Some(Err(StreamError::Io(e))) if e.kind()==ErrorKind::Other));
    assert!(r.next().is_none());
    let s = r.finish();
    assert_eq!(s.status, ReadStatus::Failed);
    assert_eq!((s.records, s.bytes_read, s.delivered_through), (1, 5, 3));
}
