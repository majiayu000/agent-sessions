//! Cursor Agent CLI, Cursor IDE and Qoder record shapes first seen in a
//! read-only sweep of real local histories (`examples/corpus_sweep.rs`).
//! Fixtures are synthetic: they copy the native field structure, never the
//! original text, IDs or payloads. Protobuf fixtures are hand-built from vendor
//! field numbers, not from serializer output of the implementation under test.
use agent_sessions::*;
use serde_json::{Value, json};
use std::io::Cursor;
#[cfg(feature = "native-database")]
use std::path::Path;

fn texts(result: &SessionImport) -> Vec<(Role, &str)> {
    result
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::Message(m) => Some((m.role, m.text.as_str())),
            _ => None,
        })
        .collect()
}
#[cfg(feature = "native-database")]
fn tools(result: &SessionImport) -> Vec<&str> {
    result
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::ToolCall(c) => Some(c.name.as_str()),
            _ => None,
        })
        .collect()
}
#[cfg(feature = "native-database")]
fn contents<'a>(result: &'a SessionImport, kind: &str) -> Vec<&'a Value> {
    result
        .events
        .iter()
        .filter_map(|e| match &e.value {
            Event::Content(c) if c.kind == kind => Some(&c.data),
            _ => None,
        })
        .collect()
}

#[cfg(feature = "native-database")]
fn pb_varint(mut n: u64) -> Vec<u8> {
    let mut v = Vec::new();
    while n >= 128 {
        v.push((n as u8) | 128);
        n >>= 7;
    }
    v.push(n as u8);
    v
}
#[cfg(feature = "native-database")]
fn pb_bytes(tag: u64, data: &[u8]) -> Vec<u8> {
    let mut v = pb_varint(tag << 3 | 2);
    v.extend(pb_varint(data.len() as u64));
    v.extend(data);
    v
}
#[cfg(feature = "native-database")]
fn pb_bool(tag: u64) -> Vec<u8> {
    let mut v = pb_varint(tag << 3);
    v.push(1);
    v
}
#[cfg(feature = "native-database")]
fn hex(v: &[u8]) -> String {
    v.iter().map(|b| format!("{b:02x}")).collect()
}

/// A Cursor Agent CLI `store.db` with the given root blob id and blobs.
#[cfg(feature = "native-database")]
fn cursor_cli_store(dir: &Path, root_id: &str, blobs: &[(u8, Vec<u8>)]) -> std::path::PathBuf {
    let path = dir.join("store.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE blobs(id TEXT PRIMARY KEY,data BLOB);CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT);").unwrap();
    let meta = json!({"agentId":"s","latestRootBlobId":root_id,"name":"New Agent","mode":"default",
        "isRunEverything":false,"createdAt":1700000000000_i64,"blobEncryptionKey":"synthetic-secret"});
    db.execute(
        "INSERT INTO meta VALUES('0',?1)",
        [hex(meta.to_string().as_bytes())],
    )
    .unwrap();
    for (id, data) in blobs {
        db.execute(
            "INSERT INTO blobs VALUES(?1,?2)",
            rusqlite::params![hex(&[*id]), data],
        )
        .unwrap();
    }
    path
}

// CLI 2026.10.22 checkpoints set ConversationStateStructure field 46
// (`writes_voice_call_utterances`, bool) and may carry voice-call utterances
// (field 43, text-bearing). The flag is metadata; utterances stay native Content.
#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_voice_call_state_fields_are_known() {
    let dir = tempfile::tempdir().unwrap();
    let user = pb_bytes(1, "问".as_bytes());
    let turn = pb_bytes(1, &pb_bytes(1, &[2]));
    let utterance = [
        pb_bytes(1, b"v"),
        pb_varint(2 << 3),
        vec![1],
        pb_bytes(3, "语音".as_bytes()),
    ]
    .concat();
    let root = [pb_bytes(8, &[1]), pb_bytes(43, &utterance), pb_bool(46)].concat();
    let path = cursor_cli_store(dir.path(), "00", &[(0, root), (1, turn), (2, user)]);
    let result = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported(), "{:?}", result.summary);
    assert_eq!(texts(&result), vec![(Role::User, "问")]);
    let voice = contents(&result, "voiceCallUtterance");
    assert_eq!(voice.len(), 1, "{:?}", result.events);
    assert_eq!(voice[0]["text"], "语音");
    assert_eq!(voice[0]["kind"], "KIND_SEND");
    assert_eq!(
        result.summary.ignored_types["cursor-cli:voice-call-flags"],
        1
    );
}

// Tool variants dropped from the 2026.10.22 definitions (e.g. Pi tools,
// ToolCall field 61) still occur in older checkpoints and must stay decoded.
#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_tool_variants_removed_upstream_still_decode() {
    let dir = tempfile::tempdir().unwrap();
    let args = pb_bytes(1, b"p");
    let pi_read = pb_bytes(1, &args);
    let tool = pb_bytes(61, &pi_read);
    let step = pb_bytes(2, &tool);
    let turn = pb_bytes(1, &[pb_bytes(1, &[2]), pb_bytes(2, &[3])].concat());
    let root = pb_bytes(8, &[1]);
    let path = cursor_cli_store(
        dir.path(),
        "00",
        &[(0, root), (1, turn), (2, pb_bytes(1, b"q")), (3, step)],
    );
    let result = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported(), "{:?}", result.summary);
    assert_eq!(tools(&result), vec!["piReadToolCall"]);
}

// A store the CLI created but never checkpointed keeps the default empty
// `latestRootBlobId`; its prompt blobs are unreachable and are not history.
#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_store_without_checkpoint_is_empty_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let prompt = serde_json::to_vec(&json!({"role":"system","content":"context"})).unwrap();
    let path = cursor_cli_store(dir.path(), "", &[(5, prompt)]);
    let result = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    assert!(texts(&result).is_empty());
    assert!(tools(&result).is_empty());
    assert!(
        result.summary.unknown_types.is_empty(),
        "{:?}",
        result.summary
    );
    assert!(
        !serde_json::to_string(&result)
            .unwrap()
            .contains("synthetic-secret")
    );
}

// Cursor IDE rebuilds bubbles from agent conversation state with
// `createdAt: ""` (no recorded time). That is an absent timestamp.
#[test]
#[cfg(feature = "native-database")]
fn cursor_ide_bubble_with_empty_created_at_has_no_timestamp() {
    for blank in ["", " \t"] {
        assert_cursor_ide_bubble_has_no_timestamp(blank);
    }
}

#[cfg(feature = "native-database")]
fn assert_cursor_ide_bubble_has_no_timestamp(blank: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.vscdb");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE cursorDiskKV(key TEXT PRIMARY KEY,value BLOB)")
        .unwrap();
    for (key, value) in [
        (
            "composerData:c",
            json!({"_v":18,"fullConversationHeadersOnly":[{"bubbleId":"u","type":1},{"bubbleId":"a","type":2}]}),
        ),
        (
            "bubbleId:c:u",
            json!({"_v":3,"bubbleId":"u","type":1,"text":"问","createdAt":"2026-01-01T00:00:00.000Z"}),
        ),
        (
            "bubbleId:c:a",
            json!({"_v":3,"bubbleId":"a","type":2,"text":"答","createdAt":blank}),
        ),
    ] {
        c.execute(
            "INSERT INTO cursorDiskKV VALUES(?1,?2)",
            rusqlite::params![key, value.to_string()],
        )
        .unwrap();
    }
    drop(c);
    let result = import_database(Agent::Cursor, &path, "c", &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported(), "{:?}", result.summary);
    assert_eq!(
        texts(&result),
        vec![(Role::User, "问"), (Role::Assistant, "答")]
    );
    let answer = result
        .events
        .iter()
        .find(|e| matches!(&e.value, Event::Message(m) if m.role == Role::Assistant))
        .unwrap();
    assert_eq!(answer.at, None);
    assert_eq!(answer.timestamp_text, None);
}

fn qoder(rows: &[Value]) -> SessionImport {
    let text = rows
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    import_session_from(Agent::Qoder, Cursor::new(text), &ReadOptions::default()).unwrap()
}

// Qoder SDK writes `active-leaf` after each appended entry: a pointer to the
// newest transcript entry (`explicit: false`), optionally naming a compact
// boundary. It carries no text and needs no branch selection.
#[test]
fn qoder_automatic_active_leaf_is_metadata() {
    let rows = [
        json!({"type":"user","uuid":"u","parentUuid":null,"sessionId":"s","timestamp":"2026-01-01T00:00:00.000Z","message":{"role":"user","content":"问"}}),
        json!({"type":"active-leaf","sessionId":"s","leafUuid":"u","explicit":false,"timestamp":1767225600000_i64}),
        json!({"type":"assistant","uuid":"a","parentUuid":"u","sessionId":"s","timestamp":"2026-01-01T00:00:01.000Z","message":{"id":"m","role":"assistant","model":"test","content":[{"type":"text","text":"答"}]}}),
        json!({"type":"active-leaf","sessionId":"s","leafUuid":"a","explicit":false,"compactBoundaryUuid":"b","timestamp":1767225601000_i64}),
    ];
    let result = qoder(&rows);
    assert!(result.summary.is_supported(), "{:?}", result.summary);
    assert_eq!(
        texts(&result),
        vec![(Role::User, "问"), (Role::Assistant, "答")]
    );
    assert_eq!(result.summary.ignored_types["qoder:active-leaf"], 2);
}

// A user-selected leaf (`explicit: true`, e.g. after a rewind) means some
// appended entries may be off the visible branch. Not observed in real
// history yet, so it stays unknown instead of silently replaying all entries.
#[test]
fn qoder_explicit_active_leaf_stays_unknown() {
    let rows = [
        json!({"type":"user","uuid":"u","parentUuid":null,"sessionId":"s","timestamp":"2026-01-01T00:00:00.000Z","message":{"role":"user","content":"问"}}),
        json!({"type":"active-leaf","sessionId":"s","leafUuid":"u","explicit":true,"rewound":true,"timestamp":1767225600000_i64}),
    ];
    let result = qoder(&rows);
    assert!(!result.summary.is_supported());
    assert_eq!(
        result.summary.unknown_types["qoder:active-leaf-explicit"],
        1
    );
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_ai_sdk_typed_tool_outputs_preserve_text_and_error() {
    let dir = tempfile::tempdir().unwrap();
    // Root checkpoint's prompt references are field 1. These synthetic AI SDK
    // ModelMessage parts follow the documented typed output union.
    let outputs = [
        (
            json!({"type":"text","value":"  answer\n第二行 "}),
            "  answer\n第二行 ",
            Some(false),
        ),
        (
            json!({"type":"error-text","value":"not found"}),
            "not found",
            Some(true),
        ),
        (
            json!({"type":"json","value":{"text":"structured"}}),
            "",
            Some(false),
        ),
        (
            json!({"type":"error-json","value":{"message":"failure"}}),
            "",
            Some(true),
        ),
        (json!("legacy text"), "legacy text", None),
    ];
    let blocks: Vec<_> = outputs.iter().enumerate().map(|(i,(output,_,_))|
        json!({"type":"tool-result","toolCallId":format!("t{i}"),"toolName":"read","output":output})).collect();
    let prompt = serde_json::to_vec(&json!({"role":"tool","content":blocks})).unwrap();
    let path = cursor_cli_store(dir.path(), "00", &[(0, pb_bytes(1, &[1])), (1, prompt)]);
    for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
        let result = import_database(
            Agent::CursorCli,
            &path,
            "s",
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.summary.is_supported());
        let results: Vec<_> = result
            .events
            .iter()
            .filter_map(|event| match &event.value {
                Event::ToolResult(result) => Some(result),
                _ => None,
            })
            .collect();
        assert_eq!(results.len(), outputs.len());
        for (i, (result, (output, text, error))) in results.iter().zip(&outputs).enumerate() {
            assert_eq!(result.call_id.as_deref(), Some(format!("t{i}").as_str()));
            assert_eq!(result.output.as_ref(), Some(output));
            assert_eq!(&result.text, text);
            assert_eq!(result.is_error, *error);
        }
    }
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_typed_output_preserves_legacy_and_unknown_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let samples = [
        (
            json!({"result":{"type":"error-text","value":"legacy object"},"output":{"type":"text","value":"ignored"}}),
            json!({"type":"error-text","value":"legacy object"}),
            "",
            None,
        ),
        (
            json!({"output":{"type":"text","value":7}}),
            json!({"type":"text","value":7}),
            "",
            None,
        ),
        (
            json!({"output":{"type":"text"}}),
            json!({"type":"text"}),
            "",
            None,
        ),
        (
            json!({"output":{"type":"future","value":"not text"}}),
            json!({"type":"future","value":"not text"}),
            "",
            None,
        ),
        (
            json!({"output":{"type":"execution-denied","reason":"not approved"}}),
            json!({"type":"execution-denied","reason":"not approved"}),
            "",
            None,
        ),
        (
            json!({"output":{"type":"content","value":[{"type":"text","text":"untouched"}]}}),
            json!({"type":"content","value":[{"type":"text","text":"untouched"}]}),
            "",
            None,
        ),
        (
            json!({"output":{"type":"text","value":""},"isError":true}),
            json!({"type":"text","value":""}),
            "",
            Some(true),
        ),
        (
            json!({"output":{"type":"error-text","value":"reported"},"isError":false}),
            json!({"type":"error-text","value":"reported"}),
            "reported",
            Some(false),
        ),
        (
            json!({"output":{"type":"json","value":null}}),
            json!({"type":"json","value":null}),
            "",
            Some(false),
        ),
    ];
    let blocks: Vec<_> = samples
        .iter()
        .enumerate()
        .map(|(i, (fields, _, _, _))| {
            let mut block =
                json!({"type":"tool-result","toolCallId":format!("t{i}"),"toolName":"read"});
            block
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            block
        })
        .collect();
    let prompt = serde_json::to_vec(&json!({"role":"tool","content":blocks})).unwrap();
    let path = cursor_cli_store(dir.path(), "00", &[(0, pb_bytes(1, &[1])), (1, prompt)]);
    let result = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    let rows: Vec<_> = result
        .events
        .iter()
        .filter_map(|event| match &event.value {
            Event::ToolResult(result) => Some(result),
            _ => None,
        })
        .collect();
    assert_eq!(rows.len(), samples.len());
    for (r, (_, output, text, error)) in rows.iter().zip(&samples) {
        assert_eq!(r.output.as_ref(), Some(output));
        assert_eq!(&r.text, text);
        assert_eq!(r.is_error, *error);
    }
    let filtered = import_database(
        Agent::CursorCli,
        &path,
        "s",
        &ReadOptions {
            include: EventKinds::MESSAGE,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(filtered.events.is_empty());
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_mixed_prompt_keeps_native_content_and_tool_order() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = json!([
        {"type":"text","text":"Before"},
        {"type":"tool-call","toolCallId":"c1","toolName":"read","input":{"path":"demo"}},
        {"type":"reasoning","text":"Read returned"},
        {"type":"tool-call","toolCallId":"c2","toolName":"list","input":{}},
        {"type":"reasoning","text":"List returned"},
        {"type":"text","text":"After"}
    ]);
    let prompt = serde_json::to_vec(&json!({"role":"assistant","content":blocks,
        "reasoning_content":"summary"}))
    .unwrap();
    let path = cursor_cli_store(dir.path(), "00", &[(0, pb_bytes(1, &[1])), (1, prompt)]);
    for include in [
        EventKinds::ALL,
        EventKinds::CONTENT.union(EventKinds::TOOL_CALL),
    ] {
        let result = import_database(
            Agent::CursorCli,
            &path,
            "s",
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.summary.is_supported());
        let order: Vec<_> = result
            .events
            .iter()
            .filter_map(|event| match &event.value {
                Event::ToolCall(call) => call.id.as_deref(),
                Event::Content(content) if content.kind == "reasoning" => {
                    content.data["text"].as_str()
                }
                Event::Content(content) if content.kind == "reasoning_content" => {
                    content.data.as_str()
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            order,
            ["c1", "Read returned", "c2", "List returned", "summary"]
        );
        if include == EventKinds::ALL {
            assert_eq!(texts(&result), [(Role::Assistant, "Before\nAfter")]);
        }
    }
}

#[cfg(feature = "native-database")]
fn cursor_cli_checkpoint_projection(
    mask: EventKinds,
    call: serde_json::Value,
    result: serde_json::Value,
) {
    let dir = tempfile::tempdir().unwrap();
    let prompt = serde_json::to_vec(
        &json!({"role":"assistant","content":[{"type":"text","text":"note"},call,result]}),
    )
    .unwrap();
    let path = cursor_cli_store(dir.path(), "00", &[(0, pb_bytes(1, &[1])), (1, prompt)]);
    let options = ReadOptions {
        include: mask,
        ..Default::default()
    };
    let projected = import_database(Agent::CursorCli, &path, "s", &options).unwrap();
    assert!(projected.summary.is_supported());
    assert_eq!(projected.events.len(), 1);
    assert!(match &projected.events[0].value {
        Event::ToolCall(c) => mask == EventKinds::TOOL_CALL && c.name == "read",
        Event::ToolResult(r) => mask == EventKinds::TOOL_RESULT && r.text == "done",
        Event::Message(m) => mask == EventKinds::MESSAGE && m.first_text() == Some("note"),
        _ => false,
    });
    assert!(import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).is_err());
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_checkpoint_call_only_skips_unselected_result_validation() {
    cursor_cli_checkpoint_projection(
        EventKinds::TOOL_CALL,
        json!({"type":"tool-call","toolCallId":"c","toolName":"read","args":{}}),
        json!({"type":"tool-result","toolCallId":"c"}),
    );
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_checkpoint_result_only_skips_unselected_call_validation() {
    cursor_cli_checkpoint_projection(
        EventKinds::TOOL_RESULT,
        json!({"type":"tool-call","toolCallId":"c","args":{}}),
        json!({"type":"tool-result","toolCallId":"c","output":"done"}),
    );
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_checkpoint_message_only_skips_unselected_tool_validation() {
    cursor_cli_checkpoint_projection(
        EventKinds::MESSAGE,
        json!({"type":"tool-call","toolCallId":"c","args":{}}),
        json!({"type":"tool-result","toolCallId":"c"}),
    );
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_checkpoint_valid_projection_matches_full_events() {
    let dir = tempfile::tempdir().unwrap();
    let prompt = serde_json::to_vec(&json!({"role":"assistant","content":[
        {"type":"text","text":"note"},
        {"type":"tool-call","toolCallId":"c","toolName":"read","args":{}},
        {"type":"tool-result","toolCallId":"c","output":{"type":"text","value":"done"}}
    ]}))
    .unwrap();
    let path = cursor_cli_store(dir.path(), "00", &[(0, pb_bytes(1, &[1])), (1, prompt)]);
    let all = import_database(Agent::CursorCli, &path, "s", &ReadOptions::default()).unwrap();
    for mask in [
        EventKinds::MESSAGE,
        EventKinds::TOOL_CALL,
        EventKinds::TOOL_RESULT,
    ] {
        let filtered = import_database(
            Agent::CursorCli,
            &path,
            "s",
            &ReadOptions {
                include: mask,
                ..Default::default()
            },
        )
        .unwrap();
        let expected: Vec<_> = all
            .events
            .iter()
            .filter(|e| {
                matches!(
                    (&e.value, mask),
                    (Event::Message(_), EventKinds::MESSAGE)
                        | (Event::ToolCall(_), EventKinds::TOOL_CALL)
                        | (Event::ToolResult(_), EventKinds::TOOL_RESULT)
                )
            })
            .cloned()
            .collect();
        assert_eq!(filtered.events, expected);
    }
}

#[test]
#[cfg(feature = "native-database")]
fn cursor_cli_user_start_time_is_preserved_on_selected_events() {
    // started_at_ms is optional uint64 field 25 on UserMessage; field 2 on AssistantMessage.
    for time in [Some(1_700_000_000_123_u64), Some(0), None] {
        let dir = tempfile::tempdir().unwrap();
        let timed = |field: u64, text: &[u8]| {
            let mut body = pb_bytes(1, text);
            if let Some(ms) = time {
                body.extend(pb_varint(field << 3));
                body.extend(pb_varint(ms));
            }
            body
        };
        let turn = pb_bytes(1, &[pb_bytes(1, &[2]), pb_bytes(2, &[3])].concat());
        let path = cursor_cli_store(
            dir.path(),
            "00",
            &[
                (0, pb_bytes(8, &[1])),
                (1, turn),
                (2, timed(25, b"question")),
                (3, pb_bytes(1, &timed(2, b"reply"))),
            ],
        );
        for include in [EventKinds::ALL, EventKinds::MESSAGE, EventKinds::CONTENT] {
            let opts = ReadOptions {
                include,
                ..ReadOptions::default()
            };
            let imported = import_database(Agent::CursorCli, &path, "s", &opts).unwrap();
            assert!(imported.summary.is_supported());
            let actual: Vec<_> = imported
                .events
                .iter()
                .filter_map(|e| {
                    let kind = match &e.value {
                        Event::Message(m) if m.role == Role::User => "user",
                        Event::Message(m) if m.role == Role::Assistant => "assistant",
                        Event::Content(c) if c.kind == "userMessage" => "native",
                        _ => return None,
                    };
                    Some((kind, e.at.map(|t| t.as_millisecond())))
                })
                .collect();
            let expected: Vec<_> = [
                ("user", EventKinds::MESSAGE),
                ("native", EventKinds::CONTENT),
                ("assistant", EventKinds::MESSAGE),
            ]
            .into_iter()
            .filter(|(_, kind)| include.contains(*kind))
            .map(|(kind, _)| (kind, time.map(|ms| ms as i64)))
            .collect();
            assert_eq!(actual, expected);
        }
    }
}
