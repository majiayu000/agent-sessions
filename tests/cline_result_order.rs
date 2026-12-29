use agent_sessions::{Agent, Event, EventKinds, ImportSource, ReadOptions, import_session_from};
use serde_json::json;
use std::io::Cursor;

#[test]
fn mixed_cline_cli_results_keep_their_native_order() {
    let first = json!([{"query":{},"result":"一","success":true}]);
    let second = json!([{"query":{},"result":"two","success":true}]);
    let snapshot = json!({"sessionId":"s","messages":[{"id":"r","role":"user","content":[
        {"type":"tool_result","tool_use_id":"a","content":first},
        {"type":"tool_result","tool_use_id":"b","content":second},
        {"type":"tool_result","tool_use_id":"c","content":"three","is_error":true}
    ]}]});
    for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
        let imported = import_session_from(
            Agent::ClineCli,
            Cursor::new(snapshot.to_string()),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(imported.summary.is_supported());
        let results: Vec<_> = imported
            .events
            .iter()
            .filter_map(|event| {
                assert_eq!(event.message_id.as_deref(), Some("r"));
                assert_eq!(
                    event.sources,
                    [ImportSource::JsonPointer("/messages/0".into())]
                );
                match &event.value {
                    Event::ToolResult(result) => Some(result),
                    _ => None,
                }
            })
            .collect();
        assert_eq!(
            results
                .iter()
                .map(|r| (r.call_id.as_deref(), r.text.as_str()))
                .collect::<Vec<_>>(),
            [(Some("a"), "一"), (Some("b"), "two"), (Some("c"), "three")]
        );
        assert_eq!(results[0].output.as_ref(), Some(&first));
        assert_eq!(results[1].output.as_ref(), Some(&second));
        assert_eq!(results[2].is_error, Some(true));
    }
}

#[test]
fn cline_ide_does_not_inherit_cli_only_result_shapes() {
    let result = json!([{"role":"user","content":[
        {"type":"tool_result","tool_use_id":"a","content":[{"query":{},"result":"a","success":true}]}
    ]}]);
    for agent in [Agent::Cline, Agent::RooCode] {
        let imported = import_session_from(
            agent,
            Cursor::new(result.to_string()),
            &ReadOptions::default(),
        )
        .unwrap();
        assert_eq!(imported.summary.unknown_types["content:untyped"], 1);
        assert!(
            imported
                .events
                .iter()
                .any(|e| matches!(&e.value, Event::ToolResult(r) if r.text.is_empty()))
        );
    }
}

#[test]
fn cline_cli_join_preserves_empty_strings_and_skips_non_strings() {
    let rows = json!([
        {"result":"","success":true},
        {"result":"日本","success":false},
        {"result":{"structured":true},"success":true},
        {"result":null,"success":true},
        {"result":"","success":true}
    ]);
    let snapshot = json!({"sessionId":"s","messages":[{"id":"r","role":"user","content":[
        {"type":"tool_result","tool_use_id":"a","content":rows}
    ]}]});
    let imported = import_session_from(
        Agent::ClineCli,
        Cursor::new(snapshot.to_string()),
        &ReadOptions {
            include: EventKinds::TOOL_RESULT,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(imported.events.len(), 1);
    assert!(
        matches!(&imported.events[0].value, Event::ToolResult(result)
        if result.text == "\n日本\n" && result.output.as_ref() == Some(&rows))
    );
}

#[test]
fn cline_cli_structured_results_report_native_outcomes() {
    for (statuses, outer, expected) in [
        (vec![true], None, false),
        (vec![false], None, true),
        (vec![true, false], None, true),
        (vec![false, true], None, true),
        (vec![true], Some(true), true),
        (vec![false], Some(false), false),
    ] {
        let rows: Vec<_> = statuses
            .into_iter()
            .map(|success| json!({"result":"row","success":success}))
            .collect();
        let mut block = json!({"type":"tool_result","tool_use_id":"a","content":rows});
        if let Some(flag) = outer {
            block["is_error"] = json!(flag);
        }
        let snapshot = json!({"messages":[{"role":"user","content":[block]}]}).to_string();
        for include in [EventKinds::ALL, EventKinds::TOOL_RESULT] {
            let imported = import_session_from(
                Agent::ClineCli,
                Cursor::new(snapshot.as_bytes()),
                &ReadOptions {
                    include,
                    ..Default::default()
                },
            )
            .unwrap();
            let mut tools = imported
                .events
                .iter()
                .filter_map(|event| match &event.value {
                    Event::ToolResult(result) => Some(result),
                    _ => None,
                });
            let result = tools.next().unwrap();
            assert_eq!(result.is_error, Some(expected));
            assert_eq!(result.output.as_ref(), Some(&json!(rows)));
            assert!(tools.next().is_none());
        }
    }
}
