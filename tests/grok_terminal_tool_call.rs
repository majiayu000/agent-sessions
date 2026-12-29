use agent_sessions::*;
use serde_json::{Value, json};

#[test]
fn completed_creation_record_has_one_call_and_one_result() {
    for (status, is_error) in [("completed", false), ("failed", true)] {
        for later in [false, true] {
            let mut rows = vec![json!({
                "method":"session/update",
                "params":{"sessionId":"s","update":{
                    "sessionUpdate":"tool_call","toolCallId":"call","title":"test",
                    "status":status,"_meta":{"x.ai/tool":{"name":"test"}},
                    "rawInput":{"arg":"value"},"rawOutput":"initial output"
                }}
            })];
            if later {
                rows.push(json!({
                    "method":"session/update",
                    "params":{"sessionId":"s","update":{
                        "sessionUpdate":"tool_call_update","toolCallId":"call",
                        "status":status,"rawOutput":"updated output"
                    }}
                }));
            }
            let stream = rows
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            for include in [
                EventKinds::ALL,
                EventKinds::TOOL_CALL,
                EventKinds::TOOL_RESULT,
            ] {
                let imported = import_session_from(
                    Agent::Grok,
                    stream.as_bytes(),
                    &ReadOptions {
                        include,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert!(imported.summary.is_supported(), "{:?}", imported.summary);
                let calls: Vec<_> = imported
                    .events
                    .iter()
                    .filter(|e| matches!(e.value, Event::ToolCall(_)))
                    .collect();
                let results: Vec<_> = imported
                    .events
                    .iter()
                    .filter_map(|e| match &e.value {
                        Event::ToolResult(r) => Some(r),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    calls.len(),
                    usize::from(include.contains(EventKinds::TOOL_CALL))
                );
                assert_eq!(
                    results.len(),
                    usize::from(include.contains(EventKinds::TOOL_RESULT))
                );
                if let Some(r) = results.first() {
                    let expected = if later {
                        "updated output"
                    } else {
                        "initial output"
                    };
                    assert_eq!(r.call_id.as_deref(), Some("call"));
                    assert_eq!(r.is_error, Some(is_error));
                    assert_eq!(r.text, expected);
                    assert_eq!(r.output, Some(json!(expected)));
                }
            }
        }
    }
}

#[test]
fn terminal_updates_retain_prior_payload_when_omitted_or_null() {
    let initial_content =
        json!([{"type":"content","content":{"type":"text","text":"prior content"}}]);
    for (prior, update, expected, text) in [
        (
            json!({"rawOutput":"prior raw"}),
            json!({}),
            json!("prior raw"),
            "prior raw",
        ),
        (
            json!({"rawOutput":"prior raw"}),
            json!({"rawOutput":null}),
            json!("prior raw"),
            "prior raw",
        ),
        (
            json!({"rawOutput":"prior raw"}),
            json!({"rawOutput":""}),
            json!(""),
            "",
        ),
        (
            json!({"content":initial_content}),
            json!({}),
            initial_content.clone(),
            "prior content",
        ),
        (
            json!({"content":initial_content}),
            json!({"content":null}),
            initial_content.clone(),
            "prior content",
        ),
        (
            json!({"content":initial_content}),
            json!({"content":[]}),
            json!([]),
            "",
        ),
    ] {
        let mut first = json!({"sessionUpdate":"tool_call","toolCallId":"call","status":"completed",
            "_meta":{"x.ai/tool":{"name":"test"}}});
        first
            .as_object_mut()
            .unwrap()
            .extend(prior.as_object().unwrap().clone());
        let mut last =
            json!({"sessionUpdate":"tool_call_update","toolCallId":"call","status":"failed"});
        last.as_object_mut()
            .unwrap()
            .extend(update.as_object().unwrap().clone());
        let rows = [first, last].map(|update| {
            json!({"method":"session/update",
            "params":{"sessionId":"s","update":update}})
            .to_string()
        });
        let stream = rows.join("\n");
        let imported =
            import_session_from(Agent::Grok, stream.as_bytes(), &ReadOptions::default()).unwrap();
        assert!(imported.summary.is_supported(), "{:?}", imported.summary);
        let results: Vec<_> = imported
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::ToolResult(r) => Some((r, &e.sources)),
                _ => None,
            })
            .collect();
        assert_eq!(results.len(), 1, "{prior} {update}");
        let (r, sources) = results[0];
        assert_eq!(r.is_error, Some(true));
        assert_eq!(r.output, Some(expected), "{prior} {update}");
        assert_eq!(r.text, text);
        assert_eq!(sources.len(), 2);
    }
}

#[test]
fn in_progress_payload_survives_status_only_completion() {
    fn row(id: &str, fields: Value) -> String {
        let mut update = json!({"sessionUpdate":"tool_call_update","toolCallId":id});
        update
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        json!({"method":"session/update","params":{"sessionId":"s","update":update}}).to_string()
    }
    let content = json!([{"type":"content","content":{"type":"text","text":"partial"}}]);
    for (early, final_fields, expected, source_lines) in [
        (
            json!({"content":content}),
            json!({"status":"completed"}),
            content.clone(),
            vec![2, 4],
        ),
        (
            json!({"rawOutput":"answer"}),
            json!({"status":"failed","rawOutput":null}),
            json!("answer"),
            vec![2, 4],
        ),
        (
            json!({"rawOutput":"answer"}),
            json!({"status":"completed","rawOutput":""}),
            json!(""),
            vec![4],
        ),
    ] {
        let mut progress = early;
        progress["status"] = json!("in_progress");
        let journal = [
            row("c", json!({"sessionUpdate":"tool_call","status":"pending","_meta":{"x.ai/tool":{"name":"test"}}})),
            row("c", progress),
            row("other", json!({"status":"in_progress","rawOutput":"unrelated"})),
            row("c", final_fields.clone()),
        ].join("\n");
        let imported = import_session_from(
            Agent::Grok,
            journal.as_bytes(),
            &ReadOptions {
                include: EventKinds::TOOL_RESULT,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(imported.summary.is_supported(), "{:?}", imported.summary);
        let found: Vec<_> = imported
            .events
            .iter()
            .filter_map(|e| match &e.value {
                Event::ToolResult(r) => Some((r, &e.sources)),
                _ => None,
            })
            .collect();
        assert_eq!(found.len(), 1);
        let (r, sources) = found[0];
        assert_eq!(r.call_id.as_deref(), Some("c"));
        assert_eq!(r.is_error, Some(final_fields["status"] == "failed"));
        assert_eq!(r.output.as_ref(), Some(&expected));
        let lines: Vec<_> = sources
            .iter()
            .map(|source| match source {
                ImportSource::Record(loc) => loc.line_no,
                _ => panic!("expected journal record provenance"),
            })
            .collect();
        assert_eq!(lines, source_lines);
    }
}
