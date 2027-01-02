#[cfg(feature = "native-database")]
use agent_sessions::import_database;
use agent_sessions::{
    Agent, Event, EventKinds, ImportSource, ReadOptions, Role, SessionImport, import_session_from,
};
use serde_json::{Value, json};
use std::io::Cursor;

fn export(info: Value, reply: Value, include: EventKinds) -> SessionImport {
    let data = json!({"info":info, "messages":[
        {"info":{"id":"u","role":"user"}, "parts":[{"type":"text","text":"问"}]},
        {"info":reply, "parts":[{"type":"text","text":"答"}]}
    ]});
    import_session_from(
        Agent::OpenCode,
        Cursor::new(data.to_string()),
        &ReadOptions {
            include,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn message_parent_and_session_parent_are_independent() {
    for include in [EventKinds::ALL, EventKinds::MESSAGE] {
        for child in [false, true] {
            let mut session = json!({"id":"s"});
            if child {
                session["parentID"] = json!("parent-session");
            }
            let snapshot = export(
                session,
                json!({"id":"a","role":"assistant","parentID":"u"}),
                include,
            );
            assert!(snapshot.summary.is_supported());
            let messages = snapshot
                .events
                .iter()
                .filter_map(|event| match &event.value {
                    Event::Message(m) => Some((event, m)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(messages.len(), 2);
            assert_eq!(messages[0].1.parent_id, None);
            let (reply, message) = messages[1];
            assert_eq!(
                reply.sources,
                [ImportSource::JsonPointer("/messages/1".into())]
            );
            assert_eq!(reply.session_id.as_deref(), Some("s"));
            assert_eq!(reply.message_id.as_deref(), Some("a"));
            assert_eq!(
                (message.role, message.text.as_str()),
                (Role::Assistant, "答")
            );
            assert_eq!(message.is_sidechain, child);
            assert_eq!(message.parent_id.as_deref(), Some("u"));
        }
    }
}

#[test]
fn native_parent_wins_but_missing_native_keys_do_not_guess() {
    for (fields, expected) in [
        (
            json!({"parentID":"u","parentUuid":"other","parentId":"old"}),
            Some("u"),
        ),
        (
            json!({"parentUuid":"prior","parentId":"old"}),
            Some("prior"),
        ),
        (json!({"parentId":"old"}), Some("old")),
        (json!({}), None),
    ] {
        let mut info = json!({"role":"assistant","id":"a"});
        info.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let snapshot = export(
            json!({"id":"s","parentID":"parent-session"}),
            info,
            EventKinds::MESSAGE,
        );
        let Event::Message(reply) = &snapshot.events[1].value else {
            panic!("missing reply")
        };
        assert_eq!(reply.parent_id.as_deref(), expected);
    }
}

#[test]
#[cfg(feature = "native-database")]
fn sqlite_preserves_native_reply_links_and_sources() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("opencode.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        r#"
        CREATE TABLE session(id TEXT,directory TEXT,parent_id TEXT);
        CREATE TABLE message(id TEXT,session_id TEXT,time_created INTEGER,data TEXT);
        CREATE TABLE part(id TEXT,message_id TEXT,session_id TEXT,time_created INTEGER,data TEXT);
        INSERT INTO session VALUES('s','/fixture',NULL);
        INSERT INTO message VALUES('u','s',1,'{"role":"user"}');
        INSERT INTO message VALUES('a','s',2,'{"role":"assistant","parentID":"u"}');
        INSERT INTO part VALUES('p','a','s',2,'{"type":"text","text":"reply"}');
    "#,
    )
    .unwrap();
    drop(db);
    let snapshot = import_database(Agent::OpenCode, &path, "s", &ReadOptions::default()).unwrap();
    let reply = snapshot
        .events
        .iter()
        .find(|e| e.message_id.as_deref() == Some("a"))
        .unwrap();
    let Event::Message(message) = &reply.value else {
        panic!("missing reply")
    };
    assert!(snapshot.summary.is_supported());
    assert_eq!(message.text, "reply");
    assert!(!message.is_sidechain);
    assert!(matches!(reply.sources.as_slice(),
        [ImportSource::DatabaseRow{table,key}, ImportSource::DatabaseRow{table:part,key:id}]
        if table=="message" && key=="a" && part=="part" && id=="p"));
    assert_eq!(message.parent_id.as_deref(), Some("u"));
}
