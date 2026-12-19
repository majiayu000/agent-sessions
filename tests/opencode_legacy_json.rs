use agent_sessions::ImportSource;
use agent_sessions::{Agent, Event, ReadOptions, import_session};

#[test]
fn legacy_json_files_preserve_utf8_and_multiline_byte_counts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let session = root.join("session/project/s.json");
    let message = root.join("message/s/m.json");
    let part = root.join("part/m/p.json");
    for path in [&session, &message, &part] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    }
    let session_json = r#"{"id":"s","directory":"/fixture"}"#;
    let message_json = "{\n\"id\":\"m\",\"sessionID\":\"s\",\"role\":\"user\"\n}";
    let text = "界".repeat(50_000);
    let one_line =
        format!(r#"{{"id":"p","sessionID":"s","messageID":"m","type":"text","text":"{text}"}}"#);
    std::fs::write(&session, session_json).unwrap();
    std::fs::write(&message, message_json).unwrap();
    std::fs::write(&part, &one_line).unwrap();

    let result = import_session(Agent::OpenCode, &session, &ReadOptions::default()).unwrap();
    assert_eq!(
        result.summary.bytes_read,
        (session_json.len() + message_json.len() + one_line.len()) as u64
    );
    let actual = result.events.iter().find_map(|e| match &e.value {
        Event::Message(m) => {
            assert_eq!(e.sources.len(), 3);
            assert!(matches!(&e.sources[2], ImportSource::File {path, ..} if path == &part));
            Some(m.text.as_str())
        }
        _ => None,
    });
    assert_eq!(actual, Some(text.as_str()));
}
