//! Qoder project/task JSONL: Claude-style messages plus Qoder SDK metadata entries.
use super::anthropic::anthropic_message;
use super::*;

pub(super) fn qoder(v: &Value, state: &mut State, p: &mut Parsed) -> Result<(), LineErrorKind> {
    let kind = v
        .get("type")
        .filter(|kind| !kind.is_null())
        .or_else(|| v.get("role"))
        .and_then(Value::as_str)
        .ok_or(LineErrorKind::MissingField("type or role"))?;
    if let Some(id) = string(v, "sessionId") {
        state.session_id = Some(id);
    }
    match kind {
        "user" | "assistant" => {
            if !v.get("message").is_some_and(Value::is_object) {
                return Err(LineErrorKind::InvalidField("message".into()));
            }
            let role = if kind == "user" {
                Role::User
            } else {
                Role::Assistant
            };
            // The envelope already carries the canonical role. The shared
            // message parser does not need a rewritten nested role or type.
            anthropic_message(v, role, state, p)
        }
        "runtime-config" => {
            state.model = string(v, "model");
            p.emit(
                0,
                Event::Meta(MetaUpdate {
                    session_id: state.session_id.clone(),
                    model: state.model.clone(),
                    ..Default::default()
                }),
            );
            Ok(())
        }
        "session_meta" => {
            match v.pointer("/data/meta_type").and_then(Value::as_str) {
                Some("session_info" | "slash_command") => {
                    p.ignored.push("qoder:session-metadata".into())
                }
                _ => p.unknown.push("qoder:session-metadata-variant".into()),
            }
            Ok(())
        }
        // SDK leaf pointer: automatic entries follow the newest appended
        // record. A user-selected (rewound) leaf would hide appended entries.
        "active-leaf" => {
            if v.get("explicit").and_then(Value::as_bool) == Some(false)
                && v.get("rewound").is_none_or(|r| r == false)
            {
                p.ignored.push("qoder:active-leaf".into())
            } else {
                p.unknown.push("qoder:active-leaf-explicit".into())
            }
            Ok(())
        }
        "workspace-directories" => {
            p.ignored.push("qoder:workspace-directories".into());
            Ok(())
        }
        _ => crate::claude::parse(v, state, p),
    }
}
