use agent_sessions::*;
use std::{fs, io::Cursor};

#[test]
fn metadata_discovery_and_readers_work_in_both_profiles() {
    let directory = tempfile::tempdir().unwrap();
    let roots = Roots::from_home(directory.path());
    let fixtures = [
        (
            ".claude/projects/p/one.jsonl",
            r#"{"type":"user","cwd":"/fixture/claude","message":{"content":"text"}}"#,
            Agent::ClaudeCode,
            "/fixture/claude",
        ),
        (
            ".codex/sessions/2026/two.jsonl",
            r#"{"type":"session_meta","payload":{"cwd":"/fixture/codex"}}"#,
            Agent::Codex,
            "/fixture/codex",
        ),
    ];
    for (relative, line, _, _) in fixtures {
        let path = directory.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("{line}\n")).unwrap();
    }
    let found = discover(&roots, &DiscoverFilter::default());
    assert!(found.errors.is_empty());
    assert_eq!(found.files.len(), fixtures.len());
    for (relative, line, agent, cwd) in fixtures {
        let path = directory.path().join(relative);
        let file = found.files.iter().find(|f| f.path == path).unwrap();
        assert_eq!(file.agent, agent);
        let opts = ReadOptions {
            include: EventKinds::META,
            ..Default::default()
        };
        let mut reader = read(file, &opts).unwrap();
        let event = reader.next().unwrap().unwrap();
        assert!(matches!(event.value,Event::Meta(m) if m.cwd.as_deref()==Some(cwd)));
        assert_eq!(reader.finish().status, ReadStatus::StoppedEarly);
        let mut reader = read_from(agent, Cursor::new(line.as_bytes()), &opts).unwrap();
        assert!(
            matches!(reader.next().unwrap().unwrap().value,Event::Meta(m) if m.cwd.as_deref()==Some(cwd))
        );
    }
}

#[cfg(feature = "native-database")]
#[test]
fn default_database_api_and_concrete_error_source_are_unchanged() {
    use std::error::Error;
    let list: fn(
        Agent,
        &std::path::Path,
        &ReadOptions,
    ) -> Result<Vec<DatabaseSession>, ImportError> = list_database_sessions;
    let import: fn(
        Agent,
        &std::path::Path,
        &str,
        &ReadOptions,
    ) -> Result<SessionImport, ImportError> = import_database;
    let _ = (list, import);
    let session = DatabaseSession {
        id: "fixture".into(),
        title: Some("title".into()),
        cwd: None,
    };
    let DatabaseSession { id, title, cwd } = session;
    assert_eq!(id, "fixture");
    assert_eq!(title.as_deref(), Some("title"));
    assert!(cwd.is_none());
    let error = ReadError::Database(rusqlite::Error::InvalidQuery);
    assert!(matches!(
        error,
        ReadError::Database(rusqlite::Error::InvalidQuery)
    ));
    assert!(
        error
            .source()
            .unwrap()
            .downcast_ref::<rusqlite::Error>()
            .is_some()
    );
}

#[cfg(not(feature = "native-database"))]
#[test]
fn disabled_database_routes_fail_explicitly_without_opening_paths_or_reading_input() {
    use std::io::{self, BufRead, Read};
    struct NeverRead;
    impl Read for NeverRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("disabled adapter read")
        }
    }
    impl BufRead for NeverRead {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            panic!("disabled adapter filled")
        }
        fn consume(&mut self, _: usize) {
            panic!("disabled adapter consumed")
        }
    }
    fn is_disabled(error: &ReadError) -> bool {
        matches!(error,ReadError::InvalidOptions(message) if message.contains("native-database"))
    }
    fn import_disabled<T>(result: Result<T, ImportError>) {
        assert!(matches!(result,Err(ImportError::Read(ref error)) if is_disabled(error)));
    }
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing.db");
    let opts = ReadOptions::default();
    for agent in [
        Agent::OpenCode,
        Agent::Cursor,
        Agent::Goose,
        Agent::Hermes,
        Agent::ZCode,
        Agent::CursorCli,
        Agent::Zed,
        Agent::Warp,
        Agent::Crush,
    ] {
        import_disabled(list_database_sessions(agent, &missing, &opts));
        import_disabled(import_database(agent, &missing, "session", &opts));
        assert!(!missing.exists());
    }
    for agent in [
        Agent::Cursor,
        Agent::ZCode,
        Agent::CursorCli,
        Agent::Warp,
        Agent::Crush,
    ] {
        import_disabled(import_session(agent, &missing, &opts));
        import_disabled(import_session_with_message_provenance(
            agent, &missing, &opts,
        ));
        import_disabled(import_session_from(agent, NeverRead, &opts));
        import_disabled(import_session_from_with_message_provenance(
            agent, NeverRead, &opts,
        ));
        let file = SessionFile {
            agent,
            path: missing.clone(),
            kind: FileKind::Main,
            size: 0,
            modified: std::time::UNIX_EPOCH,
        };
        assert!(matches!(read(&file,&opts),Err(ref error) if is_disabled(error)));
        assert!(matches!(read_from(agent,NeverRead,&opts),Err(ref error) if is_disabled(error)));
        assert!(
            matches!(read_with_message_provenance(&file,&opts),Err(ref error) if is_disabled(error))
        );
        assert!(
            matches!(read_from_with_message_provenance(agent,NeverRead,&opts),Err(ref error) if is_disabled(error))
        );
    }
    assert_eq!(
        DatabaseSession {
            id: "fixture".into(),
            title: None,
            cwd: None
        }
        .id,
        "fixture"
    );
}
