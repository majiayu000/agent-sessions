//! OpenCode SQLite: v1 session/message/part and v2 session_v2/session_message
//! can coexist. Never infer the layout from a version string or session_message
//! alone: older databases can have a table by that name without seq.
use super::*;
use serde_json::json;
mod assistant;
mod parts;

enum Layout {
    Legacy,
    V2,
    Mixed,
}

fn has_table(conn: &Connection, name: &str) -> Result<bool, ImportError> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1))",
        [name],
        |r| r.get(0),
    )
    .map_err(|e| ReadError::Database(e).into())
}

fn layout(conn: &Connection) -> Result<Layout, ImportError> {
    if !has_table(conn, "session_v2")? {
        return Ok(Layout::Legacy);
    }
    let legacy = has_table(conn, "session")?;
    // Empty migration scaffolding must not break an otherwise usable v1 store.
    if legacy
        && !conn
            .query_row("SELECT EXISTS(SELECT 1 FROM session_v2)", [], |r| {
                r.get::<_, bool>(0)
            })
            .map_err(ReadError::Database)?
    {
        return Ok(Layout::Legacy);
    }
    Ok(if legacy { Layout::Mixed } else { Layout::V2 })
}

fn duplicate_id() -> ImportError {
    LineErrorKind::InvalidField("duplicate OpenCode session id".into()).into()
}

pub(super) fn list(conn: &Connection) -> Result<Vec<DatabaseSession>, ImportError> {
    let layout = layout(conn)?;
    // Verify the v2 columns before advertising sessions. Direct imports
    // validate only the chosen layout, so a legacy ID remains readable
    // during a partial migration.
    if !matches!(layout, Layout::Legacy) {
        conn.prepare("SELECT parent_id FROM session_v2 LIMIT 0")
            .map_err(ReadError::Database)?;
        conn.prepare(
            "SELECT id,session_id,type,seq,time_created,data FROM session_message LIMIT 0",
        )
        .map_err(ReadError::Database)?;
    }
    let sql = match layout {
        Layout::Legacy => "SELECT id,title,directory FROM session ORDER BY time_created,id",
        Layout::V2 => "SELECT id,title,directory FROM session_v2 ORDER BY time_created,id",
        Layout::Mixed => {
            "SELECT id,title,directory,time_created FROM session
             UNION ALL
             SELECT id,title,directory,time_created FROM session_v2
             ORDER BY time_created,id"
        }
    };
    let mut stmt = conn.prepare(sql).map_err(ReadError::Database)?;
    let sessions = stmt
        .query_map([], |r| {
            Ok(DatabaseSession {
                id: r.get(0)?,
                title: r.get(1)?,
                cwd: r.get(2)?,
            })
        })
        .map_err(ReadError::Database)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(ReadError::Database)?;
    let mut seen = std::collections::HashSet::new();
    if sessions.iter().any(|s| !seen.insert(&s.id)) {
        return Err(duplicate_id());
    }
    Ok(sessions)
}

// The public lookup key has no layout qualifier. Never silently choose a
// winner for an ambiguous ID or let a different session block this lookup.
pub(super) fn is_v2(conn: &Connection, id: &str) -> Result<bool, ImportError> {
    let sql = match layout(conn)? {
        Layout::Legacy => "SELECT 0 FROM session WHERE id=?1",
        Layout::V2 => "SELECT 1 FROM session_v2 WHERE id=?1",
        Layout::Mixed => {
            "SELECT 0 FROM session WHERE id=?1 UNION ALL SELECT 1 FROM session_v2 WHERE id=?1"
        }
    };
    let mut stmt = conn.prepare(sql).map_err(ReadError::Database)?;
    let mut rows = stmt.query([id]).map_err(ReadError::Database)?;
    let first = rows
        .next()
        .map_err(ReadError::Database)?
        .ok_or(ReadError::Database(rusqlite::Error::QueryReturnedNoRows))?
        .get(0)
        .map_err(ReadError::Database)?;
    if rows.next().map_err(ReadError::Database)?.is_some() {
        return Err(duplicate_id());
    }
    Ok(first)
}

pub(super) fn import(
    conn: &Connection,
    id: &str,
    opts: &ReadOptions,
    result: &mut SessionImport,
) -> Result<(), ImportError> {
    let (cwd, parent): (String, Option<String>) = conn
        .query_row(
            "SELECT directory,parent_id FROM session_v2 WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(ReadError::Database)?;
    let state = State {
        session_id: Some(id.into()),
        sidechain: parent.is_some(),
        ..Default::default()
    };
    emit_meta(
        MetaUpdate {
            session_id: state.session_id.clone(),
            cwd: Some(cwd),
            source: Some(json!({"parent_id":parent})),
            ..Default::default()
        },
        vec![source("session_v2", id)],
        opts,
        result,
    );

    let has_parts = parts::available(conn, id, &mut result.summary)?;

    // A native primary-key lookup also catches ambiguous provenance in
    // snapshots copied without constraints, even across session boundaries.
    let mut stmt = conn.prepare(
        "SELECT m.id,m.type,m.seq,m.time_created,length(CAST(m.data AS BLOB)),CAST(m.data AS BLOB),
                (SELECT count(*) FROM session_message x WHERE x.id=m.id)
         FROM session_message m WHERE m.session_id=?1 ORDER BY m.seq"
    ).map_err(ReadError::Database)?;
    let mut rows = stmt.query([id]).map_err(ReadError::Database)?;
    let mut previous = None;
    while let Some(row) = rows.next().map_err(ReadError::Database)? {
        let key: String = row.get(0).map_err(ReadError::Database)?;
        let kind: String = row.get(1).map_err(ReadError::Database)?;
        let seq: i64 = row.get(2).map_err(ReadError::Database)?;
        if previous.replace(seq) == Some(seq) {
            return Err(
                LineErrorKind::InvalidField("duplicate OpenCode message seq".into()).into(),
            );
        }
        if row.get::<_, u64>(6).map_err(ReadError::Database)? != 1 {
            return Err(LineErrorKind::InvalidField("duplicate OpenCode message id".into()).into());
        }
        let size: u64 = row.get(4).map_err(ReadError::Database)?;
        if opts.max_line_bytes.is_some_and(|n| size > n as u64) {
            return Err(LineErrorKind::TooLong.into());
        }

        if kind == "assistant" {
            let split = if has_parts {
                parts::load(
                    conn,
                    id,
                    &key,
                    opts,
                    assistant::wants_parts(opts),
                    &mut result.summary,
                )?
            } else {
                parts::PartRows::default()
            };
            assistant::project(row, &key, seq, &split, opts, &state, result)?;
        } else {
            if has_parts {
                parts::unhandled(conn, &key, &mut result.summary)?;
            }
            let mut p = project(row, &kind, seq, opts.include)?;
            p.message_id = Some(key.clone());
            append(p, &state, vec![source("session_message", &key)], result);
        }
        result.summary.lines += 1;
    }
    Ok(())
}

fn project(
    row: &rusqlite::Row<'_>,
    kind: &str,
    seq: i64,
    include: EventKinds,
) -> Result<Parsed, ImportError> {
    let mut p = Parsed {
        include,
        ..Default::default()
    };
    let role = match kind {
        "user" => Some(Role::User),
        "synthetic" => Some(Role::System),
        _ => {
            p.unknown.push(format!("opencode:{kind}"));
            None
        }
    };
    if !p.wants(EventKinds::CONTENT) {
        p.ignored.push("content:opencode:session_message".into());
    }
    if !(p.wants(EventKinds::CONTENT) || (role.is_some() && p.wants(EventKinds::MESSAGE))) {
        return Ok(p);
    }
    let (at, data) = decode(row)?;
    p.at = Some(at);
    if let Some(role) = role
        && p.wants(EventKinds::MESSAGE)
    {
        let text = crate::parser::required(&data, "text")?;
        p.emit(
            0,
            Event::Message(Message {
                role,
                text: text.into(),
                text_segments: std::iter::once(0..text.len()).collect(),
                is_meta: kind == "synthetic",
                is_sidechain: false,
                parent_id: None,
            }),
        );
    }
    if p.wants(EventKinds::CONTENT) {
        let mut envelope = json!({"type":kind,"seq":seq});
        envelope["data"] = data;
        p.emit(
            1,
            Event::Content(Content {
                role,
                kind: "opencode:session_message".into(),
                data: envelope,
            }),
        );
    }
    Ok(p)
}

fn decode(row: &rusqlite::Row<'_>) -> Result<(Timestamp, Value), ImportError> {
    let created: i64 = row.get(3).map_err(ReadError::Database)?;
    let at = Timestamp::from_millisecond(created)
        .map_err(|_| LineErrorKind::InvalidField("time_created".into()))?;
    let blob = row.get_ref(5).map_err(ReadError::Database)?;
    let bytes = blob
        .as_blob()
        .map_err(|_| LineErrorKind::InvalidField("session_message.data".into()))?;
    let data: Value = serde_json::from_slice(bytes).map_err(|_| LineErrorKind::InvalidJson)?;
    if !data.is_object() {
        return Err(LineErrorKind::InvalidField("session_message.data".into()).into());
    }
    Ok((at, data))
}
