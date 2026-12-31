use crate::parser::{Parsed, State, string};
use crate::{Event, EventKinds, MetaUpdate};
use jiff::{Timestamp, civil::Date};
use serde_json::Value;

/// Pre-envelope headers are recognized only by the metadata-only stream
/// reader at physical record zero. Preserve the original date text but do
/// not invent midnight or a timezone for a date without an instant.
pub(crate) fn decode(bytes: &[u8], state: &mut State) -> Option<Parsed> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    if v.get("type").is_some() || v.get("payload").is_some() {
        return None;
    }
    let id = string(&v, "id").filter(|id| !id.trim().is_empty())?;
    let timestamp = v.get("timestamp")?.as_str()?;
    let date_only = timestamp.len() == 10
        && timestamp.as_bytes()[4] == b'-'
        && timestamp.as_bytes()[7] == b'-'
        && timestamp.parse::<Date>().is_ok();
    let at = if date_only {
        None
    } else if timestamp.as_bytes().get(10) == Some(&b'T') {
        Some(timestamp.parse::<Timestamp>().ok()?)
    } else {
        return None;
    };
    let cwd = match v.get("cwd") {
        None | Some(Value::Null) => None,
        Some(Value::String(cwd)) => Some(cwd.clone()),
        _ => return None,
    };
    state.session_id = Some(id.clone());
    let mut parsed = Parsed {
        at,
        timestamp_text: Some(timestamp.to_owned()),
        include: EventKinds::META,
        ..Parsed::default()
    };
    parsed.emit(
        0,
        Event::Meta(MetaUpdate {
            session_id: Some(id),
            cwd,
            ..MetaUpdate::default()
        }),
    );
    Some(parsed)
}
