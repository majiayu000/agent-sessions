use agent_sessions::{Agent, HistoryOptions, ReadError, read_history, read_history_from};
use std::io::Cursor;

#[test]
fn an_unsupported_source_cannot_report_a_successful_empty_history() {
    for &agent in Agent::SUPPORTED {
        for data in ["", "\r\n", "{\"text\":\"摘要\"}\n"] {
            let result = read_history_from(agent, Cursor::new(data), &HistoryOptions::default());
            if matches!(agent, Agent::ClaudeCode | Agent::Codex) {
                let mut reader = result.unwrap();
                let entries = reader.by_ref().collect::<Result<Vec<_>, _>>().unwrap();
                assert_eq!(entries.len(), usize::from(!data.trim().is_empty()));
                assert!(reader.finish().is_supported());
            } else {
                assert!(
                    matches!(result, Err(ReadError::InvalidOptions(_))),
                    "{agent:?}"
                );
            }
        }
    }
}

#[test]
fn unsupported_history_is_rejected_before_file_io() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("not-created.jsonl");
    let opts = HistoryOptions::default();
    assert!(matches!(
        read_history(Agent::Pi, &path, &opts),
        Err(ReadError::InvalidOptions(_))
    ));
    assert!(
        matches!(read_history(Agent::Codex,&path,&opts),Err(ReadError::Io(e)) if e.kind()==std::io::ErrorKind::NotFound)
    );
}
