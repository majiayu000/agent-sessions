//! OpenCode v2's authoritative split rows. Both foreign keys must agree.
use super::*;
use crate::parser::tally;

pub(super) struct Part {
    pub ordinal: i64,
    pub data: Value,
    pub valid: bool,
}

impl Part {
    pub fn source(&self, message: &str) -> ImportSource {
        // Native primary key is (message_id, ordinal), not ordinal alone.
        source("session_part", &json!([message, self.ordinal]).to_string())
    }
}

pub(super) fn available(
    conn: &Connection,
    id: &str,
    summary: &mut ReadSummary,
) -> Result<bool, ImportError> {
    if !has_table(conn, "session_part")? {
        return Ok(false);
    }
    let columns: u64 = conn
        .query_row(
            "SELECT count(*) FROM pragma_table_info('session_part')
         WHERE name IN ('message_id','session_id','ordinal','type','call_id','data')",
            [],
            |r| r.get(0),
        )
        .map_err(ReadError::Database)?;
    let sql = if columns == 6 {
        "SELECT count(*) FROM session_part p WHERE p.session_id=?1 AND NOT EXISTS
         (SELECT 1 FROM session_message m WHERE m.id=p.message_id AND m.session_id=p.session_id)"
    } else {
        // Partial migration scaffolding: preserve the previous diagnostic.
        "SELECT count(*) FROM session_part WHERE session_id=?1"
    };
    let count: u64 = conn
        .query_row(sql, [id], |r| r.get(0))
        .map_err(ReadError::Database)?;
    if count != 0 {
        summary
            .unknown_types
            .insert("opencode:session_part".into(), count);
    }
    Ok(columns == 6)
}

pub(super) fn unhandled(
    conn: &Connection,
    message: &str,
    summary: &mut ReadSummary,
) -> Result<(), ImportError> {
    let count: u64 = conn
        .query_row(
            "SELECT count(*) FROM session_part WHERE message_id=?1",
            [message],
            |r| r.get(0),
        )
        .map_err(ReadError::Database)?;
    if count != 0 {
        *summary
            .unknown_types
            .entry("opencode:session_part".into())
            .or_default() += count;
    }
    Ok(())
}

pub(super) fn load(
    conn: &Connection,
    session: &str,
    message: &str,
    opts: &ReadOptions,
    materialize: bool,
    summary: &mut ReadSummary,
) -> Result<Vec<Part>, ImportError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT session_id,ordinal,type,call_id,CASE WHEN session_id=?2 THEN length(CAST(data AS BLOB)) ELSE NULL END,
                CASE WHEN session_id=?2 AND ?3 THEN CAST(data AS BLOB) ELSE NULL END
         FROM session_part WHERE message_id=?1 ORDER BY ordinal",
        )
        .map_err(ReadError::Database)?;
    let mut rows = stmt
        .query(rusqlite::params![message, session, materialize])
        .map_err(ReadError::Database)?;
    let mut parts = Vec::new();
    let mut previous = None;
    let mut previous_any = None;
    while let Some(row) = rows.next().map_err(ReadError::Database)? {
        let ordinal: i64 = row.get(1).map_err(ReadError::Database)?;
        if previous_any.replace(ordinal) == Some(ordinal) {
            return Err(
                LineErrorKind::InvalidField("duplicate OpenCode part ordinal".into()).into(),
            );
        }
        let owner: Option<String> = row.get(0).map_err(ReadError::Database)?;
        if owner.as_deref() != Some(session) {
            tally(&mut summary.unknown_types, "opencode:session_part:foreign");
            continue;
        }
        if ordinal != previous.map_or(0_i64, |i: i64| i.saturating_add(1)) {
            tally(&mut summary.unknown_types, "opencode:session_part:ordinal");
        }
        previous = Some(ordinal);
        let size: u64 = row.get(4).map_err(ReadError::Database)?;
        if opts.max_line_bytes.is_some_and(|n| size > n as u64) {
            return Err(LineErrorKind::TooLong.into());
        }
        if !materialize {
            let kind: String = row.get(2).map_err(ReadError::Database)?;
            if !matches!(kind.as_str(), "text" | "reasoning" | "tool") {
                tally(&mut summary.unknown_types, &format!("opencode:part:{kind}"));
            }
            // Metadata/usage-only reads still validate row identity and budget,
            // but do not load or parse the unselected part payload.
            parts.push(Part {
                ordinal,
                data: Value::Null,
                valid: true,
            });
            continue;
        }
        let blob = row.get_ref(5).map_err(ReadError::Database)?;
        let bytes = blob
            .as_blob()
            .map_err(|_| LineErrorKind::InvalidField("session_part.data".into()))?;
        let data: Value = serde_json::from_slice(bytes).map_err(|_| LineErrorKind::InvalidJson)?;
        let kind: String = row.get(2).map_err(ReadError::Database)?;
        let call: Option<String> = row.get(3).map_err(ReadError::Database)?;
        let valid = data.get("type").and_then(Value::as_str) == Some(&kind)
            && call.as_deref().is_none_or(|id| {
                kind == "tool" && data.get("id").and_then(Value::as_str) == Some(id)
            });
        if !valid {
            tally(&mut summary.unknown_types, "opencode:session_part:identity");
        }
        parts.push(Part {
            ordinal,
            data,
            valid,
        });
    }
    Ok(parts)
}
