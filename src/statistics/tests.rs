use super::*;
use serde_json::json;

#[test]
fn selective_decode_preserves_selected_events_and_native_metadata() {
    let rows = [
        json!({"type":"session_meta","uuid":"record","timestamp":null,"created_at":100,
            "payload":{"id":"session","source":null,"originator":"Codex Desktop","cli_version":42,"cwd":"C:\\work\\项目"}}),
        json!({"type":"turn_context","payload":{"model":"m"}}),
        json!({"type":"response_item","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"not requested"}]}}),
        json!({"type":"response_item","payload":{"content":[{"type":"output_text","text":"legacy fixture"}]}}),
        json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00.000Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100}}}}),
        json!({"type":"token_usage_record","timestamp":"2026-01-01T00:00:00Z","payload":{"response_id":"r","usage":{"input_tokens":100}}}),
        json!({"type":"event_msg","payload":{"type":"token_count","info":null}}),
        json!({"type":"response_item","payload":{"type":"future"}}),
        json!({"type":"session_meta","payload":{"history_mode":"future-mode"}}),
        json!({"type":"session_meta","payload":{"history_mode":"paginated"}}),
        json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"Plan","id":"p","text":"unselected"}}}),
        json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"Extension","kind":"future.ext"}}}),
    ];
    for mode in [CodexUsageMode::TokenCount, CodexUsageMode::Response] {
        let opts = ReadOptions {
            accounting: AccountingPolicy::UsageStatistics,
            include: EventKinds::META.union(EventKinds::USAGE),
            codex_usage: mode,
            ..Default::default()
        };
        let mut normal = State::default();
        let mut selective = State::default();
        for value in &rows {
            let reference = parse(
                Agent::Codex,
                value,
                &mut normal,
                mode,
                opts.include,
                opts.accounting,
            )
            .unwrap();
            let fast = match decode(
                Agent::Codex,
                value.to_string().as_bytes(),
                &mut selective,
                &opts,
            ) {
                Ok(p) => p,
                Err(_) => panic!("valid record rejected"),
            };
            assert_eq!(reference.events, fast.events);
            assert_eq!(reference.unknown, fast.unknown);
            assert_eq!(reference.ignored, fast.ignored);
            if !reference.events.is_empty() {
                assert_eq!(reference.at, fast.at);
                assert_eq!(reference.timestamp_text, fast.timestamp_text);
                assert_eq!(reference.record_id, fast.record_id);
                assert_eq!(reference.record_type, fast.record_type);
            }
        }
    }
}

#[test]
fn selective_usage_retains_identity_and_fallback_baselines() {
    let opts = ReadOptions {
        accounting: AccountingPolicy::UsageStatistics,
        include: EventKinds::META.union(EventKinds::USAGE),
        ..Default::default()
    };
    let mut normal = State::default();
    let mut selective = State::default();
    let rows = [
        json!({"type":"session_meta","payload":{"id":"synthetic-session","model":"synthetic-model"}}),
        json!({"type":"turn_context","payload":{"model":"fixture-model"}}),
        json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100}}}}),
        json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1}}}}),
        json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"token_count","info":{"model":"changed","total_token_usage":{"input_tokens":100}}}}),
        json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":90}}}}),
        json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":110},"last_token_usage":{"input_tokens":20}}}}),
    ];
    for row in rows {
        let expected = parse(
            Agent::Codex,
            &row,
            &mut normal,
            opts.codex_usage,
            opts.include,
            opts.accounting,
        )
        .unwrap();
        let actual = decode(
            Agent::Codex,
            row.to_string().as_bytes(),
            &mut selective,
            &opts,
        )
        .unwrap_or_else(|_| panic!("valid record rejected"));
        assert_eq!(actual.events, expected.events);
        assert_eq!(actual.unknown, expected.unknown);
        assert_eq!(actual.ignored, expected.ignored);
        assert_eq!(selective.session_id, normal.session_id);
        assert_eq!(selective.model, normal.model);
        assert_eq!(selective.previous, normal.previous);
        assert_eq!(selective.broken_usage, normal.broken_usage);
    }
}
