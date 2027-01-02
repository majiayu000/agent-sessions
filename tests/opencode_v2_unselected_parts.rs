use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_database};
use rusqlite::Connection;
use std::collections::BTreeMap;

fn fixture(rows: &str) -> tempfile::TempPath {
    let path = tempfile::NamedTempFile::new().unwrap().into_temp_path();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        r#"CREATE TABLE session_v2(id TEXT PRIMARY KEY,title TEXT,directory TEXT,parent_id TEXT,time_created INTEGER);
         CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
         CREATE TABLE session_part(message_id TEXT,session_id TEXT,ordinal INTEGER,type TEXT,call_id TEXT,data TEXT);
         INSERT INTO session_v2 VALUES('a','fixture','/a',NULL,1),('b','other','/b',NULL,1);
         INSERT INTO session_message VALUES('m','a','assistant',0,1,'{"content":[],"tokens":{"input":7,"output":2}}');"#,
    ).unwrap();
    conn.execute_batch(rows).unwrap();
    path
}

#[test]
fn unselected_rows_keep_presence_and_diagnostics_without_reading_payloads() {
    let path = fixture(
        "INSERT INTO session_part VALUES('m','a',0,'text',NULL,'not-json'),
         ('m','b',1,'text',NULL,'not-json'),
         ('m','a',2,'future',NULL,'not-json');",
    );
    let before = std::fs::read(&path).unwrap();
    for kind in [EventKinds::USAGE, EventKinds::META] {
        let opts = ReadOptions {
            include: kind,
            ..Default::default()
        };
        let got = import_database(Agent::OpenCode, &path, "a", &opts).unwrap();
        assert_eq!(got.summary.lines, 1);
        assert_eq!(
            got.summary.unknown_types,
            BTreeMap::from([
                ("opencode:part:future".into(), 1),
                ("opencode:session_part:foreign".into(), 1),
                ("opencode:session_part:ordinal".into(), 1)
            ])
        );
        assert_eq!(got.events.len(), 1);
        if kind == EventKinds::USAGE {
            assert!(matches!(
                &got.events[0].value,
                Event::Usage(usage) if usage.counts.input == Some(7) && usage.counts.output == Some(2)
            ));
        } else {
            assert!(matches!(&got.events[0].value, Event::Meta(_)));
        }
    }
    assert!(import_database(Agent::OpenCode, &path, "a", &ReadOptions::default()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_foreign_or_null_owner_is_not_counted_as_an_assistant_part() {
    for rows in [
        "",
        "INSERT INTO session_part VALUES('m','b',0,'text',NULL,'not-json');",
        "INSERT INTO session_part VALUES('m',NULL,0,'text',NULL,'not-json');",
    ] {
        let path = fixture(rows);
        let got = import_database(
            Agent::OpenCode,
            &path,
            "a",
            &ReadOptions {
                include: EventKinds::USAGE,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(got.events.len(), 1);
        assert_eq!(
            got.summary.unknown_types.get("opencode:assistant"),
            Some(&1)
        );
        assert_eq!(
            got.summary
                .unknown_types
                .get("opencode:session_part:foreign"),
            (!rows.is_empty()).then_some(&1)
        );
    }
}
