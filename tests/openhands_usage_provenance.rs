use agent_sessions::{Agent, Event, EventKinds, ImportSource, ReadOptions, import_session};
use serde_json::{Value, json};

#[test]
fn openhands_usage_sources_resolve_to_each_original_counter() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("base_state.json");
    // Arbitrary SDK usage labels are dictionary keys, not path components.
    // Include a lookalike literal "~1" and non-ASCII to test one escape pass.
    let labels = [
        ("main", "main"),
        ("team/计划~cache", "team~1计划~0cache"),
        ("team~1计划~cache", "team~01计划~0cache"),
    ];
    let mut usage = serde_json::Map::new();
    for (i, (label, _)) in labels.iter().enumerate() {
        usage.insert(
            (*label).into(),
            json!({"token_usages":[{
                "model":"mock-model","prompt_tokens": i+11, "response_id": format!("request-{i}")
            }]}),
        );
    }
    let document = json!({"id":"authored","stats":{"usage_to_metrics":usage}});
    std::fs::write(&path, document.to_string()).unwrap();
    let opts = ReadOptions {
        include: EventKinds::USAGE,
        ..ReadOptions::default()
    };
    let report = import_session(Agent::OpenHands, &path, &opts).unwrap();
    assert!(report.summary.is_supported());
    assert_eq!(report.events.len(), labels.len());
    for (i, (label, escaped)) in labels.iter().enumerate() {
        let id = format!("request-{i}");
        let event = report
            .events
            .iter()
            .find(|e| e.message_id.as_deref() == Some(id.as_str()))
            .unwrap();
        assert!(matches!(&event.value, Event::Usage(u) if u.counts.input == Some(i as u64 + 11)));
        let [
            ImportSource::File {
                path: source_path,
                pointer,
            },
        ] = event.sources.as_slice()
        else {
            panic!("expected one file pointer");
        };
        assert_eq!(source_path, &path);
        let source_value: Value =
            serde_json::from_slice(&std::fs::read(source_path).unwrap()).unwrap();
        assert_eq!(
            source_value.pointer(pointer),
            Some(&document["stats"]["usage_to_metrics"][label]["token_usages"][0]),
            "{pointer} must identify {label:?}'s original row",
        );
        assert_eq!(
            pointer,
            &format!("/stats/usage_to_metrics/{escaped}/token_usages/0")
        );
    }
}
