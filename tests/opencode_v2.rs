use agent_sessions::{
    Agent, Event, EventKinds, ImportError, ImportSource, LineErrorKind, ReadError, ReadOptions,
    Role, import_database, list_database_sessions,
};
use rusqlite::Connection;
use serde_json::json;

const LEGACY: &str = r#"
    CREATE TABLE session(id TEXT, title TEXT, directory TEXT, parent_id TEXT, time_created INTEGER);
    CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, sequence INTEGER, data TEXT);
    CREATE TABLE part(id TEXT, session_id TEXT, message_id TEXT, time_created INTEGER, sequence INTEGER, data TEXT);
    INSERT INTO session VALUES('old','legacy','/old',NULL,2);
    INSERT INTO message VALUES('a','old',0,1,'{"role":"user"}');
    INSERT INTO part VALUES('p','old','a',0,1,'{"type":"text","text":"original"}');
"#;

// Deliberately omit constraints to exercise ambiguous IDs and sequence numbers.
const V2: &str = r#"
    CREATE TABLE session_v2(id TEXT, title TEXT, directory TEXT, parent_id TEXT, time_created INTEGER);
    CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, data TEXT);
    INSERT INTO session_v2 VALUES('child',NULL,'/child','root',3),('root','title','/demo',NULL,1);
    INSERT INTO session_message VALUES
        ('a','root','synthetic',8,10,'{"text":"generated","description":"context"}'),
        ('b','child','user',1,20,'{"text":"delegated"}'),
        ('z','root','user',2,30,'{"text":"ask","files":[{"uri":"fixture"}]}');
"#;

fn fixture(sql: &str) -> tempfile::TempPath {
    let path = tempfile::NamedTempFile::new().unwrap().into_temp_path();
    Connection::open(&path).unwrap().execute_batch(sql).unwrap();
    path
}

fn source(table: &str, key: &str) -> ImportSource {
    ImportSource::DatabaseRow {
        table: table.into(),
        key: key.into(),
    }
}

#[test]
fn root_prompts_are_distinct_from_synthetic_and_delegated_text() {
    let path = fixture(V2);
    let before = std::fs::read(&path).unwrap();
    let opts = ReadOptions::default();
    let sessions = list_database_sessions(Agent::OpenCode, &path, &opts).unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].title.as_deref(), Some("title"));
    assert_eq!(sessions[1].title, None);
    let mut prompts = vec![];
    let mut messages = vec![];
    let mut content = vec![];
    for session in sessions {
        let child = session.id == "child";
        let snapshot = import_database(Agent::OpenCode, &path, &session.id, &opts).unwrap();
        assert!(snapshot.summary.is_supported());
        assert_eq!(snapshot.summary.lines, if child { 1 } else { 2 });
        let meta = &snapshot.events[0];
        assert_eq!(meta.sources, [source("session_v2", &session.id)]);
        let Event::Meta(meta) = &meta.value else {
            panic!()
        };
        assert_eq!(meta.cwd, session.cwd);
        assert_eq!(
            meta.source,
            Some(json!({"parent_id":child.then_some("root")}))
        );
        for event in snapshot.events.into_iter().skip(1) {
            assert_eq!(event.session_id.as_ref(), Some(&session.id));
            let key = event.message_id.unwrap();
            assert_eq!(event.sources, [source("session_message", &key)]);
            match event.value {
                Event::Message(m) => {
                    assert_eq!(m.first_text(), Some(m.text.as_str()));
                    assert_eq!(m.is_sidechain, child);
                    assert_eq!(m.parent_id, None);
                    if m.role == Role::User && !m.is_meta && !m.is_sidechain {
                        prompts.push(m.text.clone());
                    }
                    messages.push((
                        key,
                        m.text,
                        m.role,
                        m.is_meta,
                        event.at.unwrap().as_millisecond(),
                    ));
                }
                Event::Content(c) => {
                    assert_eq!(c.kind, "opencode:session_message");
                    content.push((key, c.data));
                }
                _ => panic!(),
            }
        }
    }
    assert_eq!(prompts, ["ask"]);
    assert_eq!(
        messages,
        [
            ("z".into(), "ask".into(), Role::User, false, 30),
            ("a".into(), "generated".into(), Role::System, true, 10),
            ("b".into(), "delegated".into(), Role::User, false, 20),
        ]
    );
    assert_eq!(content.len(), 3);
    assert_eq!(content[0].0, "z");
    assert_eq!(
        content[0].1,
        json!({"type":"user","seq":2,"data":{"text":"ask","files":[{"uri":"fixture"}]}})
    );
    assert_eq!(content[1].1["type"], "synthetic");
    assert_eq!(content[1].1["seq"], 8);
    assert_eq!(content[2].1["type"], "user");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn mixed_stores_interleave_by_time_without_changing_zcode() {
    let path = fixture(&format!("{LEGACY}{V2}"));
    let opts = ReadOptions::default();
    for (agent, expected) in [
        (Agent::OpenCode, vec!["root", "old", "child"]),
        (Agent::ZCode, vec!["old"]),
    ] {
        let sessions = list_database_sessions(agent, &path, &opts).unwrap();
        assert_eq!(
            sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            expected
        );
        for session in sessions {
            let snapshot = import_database(agent, &path, &session.id, &opts).unwrap();
            assert!(snapshot.summary.is_supported());
            assert_eq!(
                snapshot.summary.lines,
                if session.id == "root" { 2 } else { 1 }
            );
            if session.id == "old" {
                assert!(
                    matches!(&snapshot.events[1].value, Event::Message(m) if m.text=="original")
                );
            }
        }
    }
    assert!(import_database(Agent::ZCode, &path, "root", &opts).is_err());
    assert!(import_database(Agent::OpenCode, &path, "missing", &opts).is_err());
}

#[test]
fn old_message_table_without_seq_does_not_select_v2() {
    let path = fixture(&format!(
        "{LEGACY} CREATE TABLE session_message(id TEXT,session_id TEXT,type TEXT,time_created INTEGER,data TEXT);"
    ));
    let opts = ReadOptions::default();
    assert_eq!(
        list_database_sessions(Agent::OpenCode, &path, &opts)
            .unwrap()
            .len(),
        1
    );
    assert!(
        import_database(Agent::OpenCode, &path, "old", &opts)
            .unwrap()
            .summary
            .is_supported()
    );
}

#[test]
fn unknown_rows_are_preserved_but_do_not_impersonate_prompts_or_complete_replay() {
    let path = fixture(&format!(
        r#"{V2}
        INSERT INTO session_message VALUES
            ('x','root','assistant',9,40,'{{"text":"not a prompt"}}'),
            ('y','root','future',10,50,'{{"text":"other"}}');"#
    ));
    for include in [
        EventKinds::ALL,
        EventKinds::MESSAGE,
        EventKinds::CONTENT,
        EventKinds::USAGE,
    ] {
        let opts = ReadOptions {
            include,
            ..Default::default()
        };
        let snapshot = import_database(Agent::OpenCode, &path, "root", &opts).unwrap();
        assert!(!snapshot.summary.is_supported());
        assert_eq!(snapshot.summary.lines, 4);
        assert_eq!(snapshot.summary.unknown_types["opencode:assistant"], 1);
        assert_eq!(snapshot.summary.unknown_types["opencode:future"], 1);
        let mut messages = 0;
        let mut content = 0;
        for event in snapshot.events {
            match event.value {
                Event::Message(_) => messages += 1,
                Event::Content(c) => {
                    content += 1;
                    if content == 4 {
                        assert_eq!(c.data["data"]["text"], "other");
                    }
                }
                Event::Meta(_) if include == EventKinds::ALL => (),
                _ => panic!(),
            }
        }
        assert_eq!(
            messages,
            if include.contains(EventKinds::MESSAGE) {
                2
            } else {
                0
            }
        );
        assert_eq!(
            content,
            if include.contains(EventKinds::CONTENT) {
                4
            } else {
                0
            }
        );
    }
}

#[test]
fn ambiguous_session_ids_fail_closed_without_blocking_unrelated_imports() {
    let path = fixture(&format!("{V2}{LEGACY} UPDATE session SET id='root';"));
    let opts = ReadOptions::default();
    assert!(list_database_sessions(Agent::OpenCode, &path, &opts).is_err());
    assert!(import_database(Agent::OpenCode, &path, "root", &opts).is_err());
    assert!(import_database(Agent::OpenCode, &path, "child", &opts).is_ok());
}

#[test]
fn malformed_messages_do_not_contaminate_other_sessions() {
    for update in [
        "UPDATE session_message SET id='a' WHERE id='z'",
        "UPDATE session_message SET seq=8 WHERE id='z'",
        "UPDATE session_message SET data='{' WHERE id='z'",
        "UPDATE session_message SET data='[]' WHERE id='z'",
        "UPDATE session_message SET data='{}' WHERE id='z'",
    ] {
        let path = fixture(&format!("{V2}{update}"));
        let opts = ReadOptions::default();
        assert!(
            import_database(Agent::OpenCode, &path, "root", &opts).is_err(),
            "{update}"
        );
        assert!(import_database(Agent::OpenCode, &path, "child", &opts).is_ok());
    }
}

#[test]
fn projections_and_budgets_are_scoped() {
    let path = fixture(&format!(
        "{V2} UPDATE session_message SET data='invalid' WHERE id='a';"
    ));
    let read = |include, max_line_bytes| {
        import_database(
            Agent::OpenCode,
            &path,
            "root",
            &ReadOptions {
                include,
                max_line_bytes,
                ..Default::default()
            },
        )
    };
    let meta = read(EventKinds::META, None).unwrap();
    assert_eq!(meta.events.len(), 1);
    assert_eq!(meta.summary.lines, 2);
    assert!(matches!(
        read(EventKinds::MESSAGE, Some(2)),
        Err(ImportError::Read(ReadError::Format(LineErrorKind::TooLong)))
    ));
    assert!(matches!(
        read(EventKinds::CONTENT, None),
        Err(ImportError::Read(ReadError::Format(
            LineErrorKind::InvalidJson
        )))
    ));
    for opts in [
        ReadOptions {
            max_file_bytes: Some(1),
            ..Default::default()
        },
        ReadOptions {
            stop_at_byte: Some(1),
            ..Default::default()
        },
    ] {
        assert!(list_database_sessions(Agent::OpenCode, &path, &opts).is_err());
        assert!(import_database(Agent::OpenCode, &path, "root", &opts).is_err());
    }
}

#[test]
fn partially_migrated_stores_cannot_hide_v2_rows() {
    let path = fixture(&format!(
        "{LEGACY}{V2} ALTER TABLE session_message DROP COLUMN seq;"
    ));
    let opts = ReadOptions::default();
    assert!(list_database_sessions(Agent::OpenCode, &path, &opts).is_err());
    assert!(import_database(Agent::OpenCode, &path, "root", &opts).is_err());
    assert!(import_database(Agent::OpenCode, &path, "old", &opts).is_ok());
    Connection::open(&path)
        .unwrap()
        .execute_batch("DELETE FROM session_v2; DELETE FROM session_message;")
        .unwrap();
    assert_eq!(
        list_database_sessions(Agent::OpenCode, &path, &opts)
            .unwrap()
            .len(),
        1
    );
    assert!(import_database(Agent::OpenCode, &path, "old", &opts).is_ok());
}

#[test]
fn orphan_parts_and_ambiguous_row_keys_are_not_silent() {
    let path = fixture(&format!(
        "{V2} CREATE TABLE session_part(session_id TEXT);
        INSERT INTO session_part VALUES('child'),('child');"
    ));
    let opts = ReadOptions::default();
    let read = |id| import_database(Agent::OpenCode, &path, id, &opts);
    assert!(read("root").unwrap().summary.is_supported());
    let child = read("child").unwrap();
    assert!(!child.summary.is_supported());
    assert_eq!(child.summary.unknown_types["opencode:session_part"], 2);
    Connection::open(&path)
        .unwrap()
        .execute_batch("UPDATE session_message SET id='a' WHERE session_id='child'")
        .unwrap();
    assert!(read("child").is_err());
    assert!(read("root").is_err());
}
