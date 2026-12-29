use agent_sessions::{Agent, ImportError, LineErrorKind, ReadError, ReadOptions, import_session};
use serde_json::json;
use std::fs;

#[test]
fn legacy_duplicate_ids_do_not_replay_usage_or_content_twice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["session/project", "message/s", "part/m"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    let session = root.join("session/project/s.json");
    let message = root.join("message/s/first.json");
    let part = root.join("part/m/first.json");
    fs::write(&session, r#"{"id":"s","directory":"/fixture"}"#).unwrap();
    fs::write(
        &message,
        json!({"id":"m","role":"assistant","sessionID":"s","tokens":{"input":5,"output":2}})
            .to_string(),
    )
    .unwrap();
    fs::write(
        &part,
        json!({"id":"p","messageID":"m","sessionID":"s","type":"text","text":"one"}).to_string(),
    )
    .unwrap();
    let read = || import_session(Agent::OpenCode, &session, &ReadOptions::default());
    for (source, field) in [
        (message, "duplicate OpenCode message id"),
        (part, "duplicate OpenCode part id"),
    ] {
        assert!(read().unwrap().summary.is_supported());
        let duplicate = source.with_file_name("second.json");
        fs::copy(&source, &duplicate).unwrap();
        assert!(matches!(
            read(),
            Err(ImportError::Read(ReadError::Format(LineErrorKind::InvalidField(key)))) if key == field
        ));
        fs::remove_file(duplicate).unwrap();
    }
}
