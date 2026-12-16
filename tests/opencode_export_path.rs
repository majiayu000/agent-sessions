use agent_sessions::{
    Agent, Event, ImportError, ImportSource, ReadError, ReadOptions, StreamError, import_session,
    import_session_from,
};
use serde_json::json;
use std::io::Cursor;

#[test]
fn exported_document_is_independent_of_its_directory_name() {
    let dir = tempfile::tempdir().unwrap();
    let export = json!({
        "info": {"id":"ses_fixture", "directory":"/fixture"},
        "messages": [{
            "info": {
                "id":"msg_fixture", "role":"assistant", "sessionID":"ses_fixture",
                "tokens":{"input":12,"output":3}
            },
            "parts":[{"type":"text","text":"导出答复"}]
        }]
    })
    .to_string();
    let folder = dir.path().join("session/project");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("archived-export.json");
    std::fs::write(&path, &export).unwrap();
    let opts = ReadOptions::default();
    let expected = import_session_from(Agent::OpenCode, Cursor::new(&export), &opts).unwrap();
    let imported = import_session(Agent::OpenCode, &path, &opts).unwrap();
    assert!(imported.summary.is_supported());
    assert_eq!(imported.events, expected.events);
    assert!(imported.events.iter().any(|event| matches!(
        (&event.value, event.sources.as_slice()),
        (Event::Message(message), [ImportSource::JsonPointer(path)])
            if message.text == "导出答复" && path == "/messages/0"
    )));
    assert_eq!(imported.summary.last_complete_byte, export.len() as u64);

    // The bounded prefix of a self-contained export keeps the ordinary file
    // contract even when the same path could hold a legacy session entry.
    std::fs::write(&path, format!("{export}\nextra bytes")).unwrap();
    let prefix_len = export.len() as u64;
    let prefix = import_session(
        Agent::OpenCode,
        &path,
        &ReadOptions {
            stop_at_byte: Some(prefix_len),
            max_file_bytes: Some(prefix_len),
            ..opts
        },
    )
    .unwrap();
    assert_eq!(prefix.events, expected.events);
    assert_eq!(prefix.summary.bytes_read, prefix_len);
}

#[test]
fn legacy_session_keeps_file_provenance_and_rejects_a_byte_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = br#"{"id":"ses_fixture","directory":"/fixture"}"#;
    let path = dir.path().join("session/project/legacy-entry.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, legacy).unwrap();
    let result = import_session(Agent::OpenCode, &path, &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    assert_eq!(result.summary.bytes_read, legacy.len() as u64);
    assert_eq!(result.summary.last_complete_byte, 0);
    assert!(matches!(
        &result.events[0].sources[..],
        [ImportSource::File { path: source, pointer }] if source == &path && pointer.is_empty()
    ));
    let limit = legacy.len() as u64 - 1;
    assert!(matches!(
        import_session(
            Agent::OpenCode,
            &path,
            &ReadOptions {
                max_file_bytes: Some(limit),
                ..Default::default()
            },
        ),
        Err(ImportError::Stream(StreamError::TooLarge { limit: actual })) if actual == limit
    ));
    assert!(matches!(
        import_session(
            Agent::OpenCode,
            &path,
            &ReadOptions {
                stop_at_byte: Some(legacy.len() as u64),
                ..Default::default()
            },
        ),
        Err(ImportError::Read(ReadError::InvalidOptions(_)))
    ));
}
