use agent_sessions::*;
use serde_json::json;
use std::io::Cursor;

#[test]
fn excluded_turn_input_does_not_block_later_wire_usage() {
    for kind in ["TurnBegin", "SteerInput"] {
        let rows = [
            json!({"message":{"type":kind,"payload":{}}}),
            json!({"message":{"type":"StatusUpdate","payload":{"token_usage":{"output":7}}}}),
        ];
        let input = format!("{}\n{}\n", rows[0], rows[1]);
        let import = |include| {
            import_session_from(
                Agent::KimiCli,
                Cursor::new(input.as_bytes()),
                &ReadOptions {
                    include,
                    ..Default::default()
                },
            )
        };
        let result = import(EventKinds::USAGE).unwrap();
        assert!(result.summary.is_supported());
        assert_eq!(result.events.len(), 1);
        assert!(matches!(
            &result.events[0].value,
            Event::Usage(u) if u.counts.output == Some(7)
        ));
        assert!(matches!(
            result.events[0].sources.as_slice(),
            [ImportSource::Record(loc)] if loc.line_no == 2
        ));
        for include in [EventKinds::MESSAGE, EventKinds::CONTENT, EventKinds::ALL] {
            assert!(matches!(
                import(include),
                Err(ImportError::Read(ReadError::Format(
                    LineErrorKind::MissingField("user_input")
                )))
            ));
        }
    }
}
