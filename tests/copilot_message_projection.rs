use agent_sessions::{Agent, Event, EventKinds, ReadOptions, import_session_from};

#[test]
fn excluded_copilot_messages_do_not_block_selected_events() {
    let log = concat!(
        "{\"type\":\"assistant.message\",\"data\":{\"attachments\":[]}}\n",
        "{\"type\":\"system.message\",\"data\":{\"toolRequests\":[]}}\n",
        "{\"type\":\"assistant.usage\",\"data\":{\"inputTokens\":7}}\n",
        "{\"type\":\"tool.execution_complete\",\"data\":{\"toolCallId\":\"t\",\"success\":true,\"result\":{\"content\":\"ok\"}}}\n",
    );
    for include in [EventKinds::USAGE, EventKinds::TOOL_RESULT] {
        let result = import_session_from(
            Agent::CopilotCli,
            log.as_bytes(),
            &ReadOptions {
                include,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.summary.is_supported());
        assert_eq!(result.summary.ignored_types["content:attachments"], 1);
        assert_eq!(result.summary.ignored_types["content:toolRequests"], 1);
        assert_eq!(result.events.len(), 1);
        match (include, &result.events[0].value) {
            (EventKinds::USAGE, Event::Usage(u)) => assert_eq!(u.counts.input, Some(7)),
            (EventKinds::TOOL_RESULT, Event::ToolResult(r)) => assert_eq!(r.text, "ok"),
            _ => panic!("unexpected event"),
        }
    }
    for line in log.lines().take(2) {
        for include in [EventKinds::MESSAGE, EventKinds::CONTENT] {
            assert!(
                import_session_from(
                    Agent::CopilotCli,
                    line.as_bytes(),
                    &ReadOptions {
                        include,
                        ..Default::default()
                    },
                )
                .is_err()
            );
        }
    }
}
