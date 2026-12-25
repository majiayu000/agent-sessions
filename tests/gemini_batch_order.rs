use agent_sessions::{Agent, Event, ReadOptions, import_session_from};
use serde_json::{Value, json};

fn journal(order: &[Value], n: usize) -> String {
    let rows: Vec<_> = (0..n)
        .map(|i| json!({"id":format!("m{i}"),"type":"user","content":format!("text {i}")}))
        .collect();
    format!(
        "{}\n{}\n",
        json!({"sessionId":"synthetic","projectHash":"fixture","messages":rows}),
        json!({"$patch":{"orderIds":order}})
    )
}
fn check(order: &[Value], n: usize) {
    let data = journal(order, n);
    let mut expected: Vec<_> = (0..n).map(|i| format!("m{i}")).collect();
    let mut tail = Vec::new();
    for id in order {
        if let Some(i) = expected
            .iter()
            .position(|s| Some(s.as_str()) == id.as_str())
        {
            tail.push(expected.remove(i));
        }
    }
    expected.extend(tail);
    let result =
        import_session_from(Agent::GeminiCli, data.as_bytes(), &ReadOptions::default()).unwrap();
    assert!(result.summary.is_supported());
    let messages: Vec<_> = result
        .events
        .iter()
        .filter_map(|event| match &event.value {
            Event::Message(m) => Some((m.text.as_str(), &event.sources)),
            _ => None,
        })
        .collect();
    assert_eq!(messages.len(), n);
    for ((text, sources), id) in messages.iter().zip(expected) {
        assert_eq!(*text, format!("text {}", &id[1..]));
        assert_eq!(sources.len(), 1);
    }
}

#[test]
fn order_ids_preserve_survivors_first_requested_occurrence_and_sources() {
    for a in ["m0", "m1", "m2", "missing"] {
        for b in ["m0", "m1", "m2", "missing"] {
            for c in ["m0", "m1", "m2", "missing"] {
                check(&[json!(a), json!(b), json!(c)], 3);
                let mut batch = vec![json!(a), json!(b), json!(c)];
                batch.extend(std::iter::repeat_n(json!("missing"), 6));
                check(&batch, 3);
            }
        }
    }
    check(&[], 3);
    check(&[json!("m1")], 3);
    check(&[json!("missing")], 3);
    check(&[json!("m1"), json!("m1")], 0);
    let mut bad_batch = vec![json!("m1"); 10];
    bad_batch.push(json!(7));
    for bad in [journal(&[json!("m1"), json!(7)], 3), journal(&bad_batch, 3)] {
        assert!(
            import_session_from(Agent::GeminiCli, bad.as_bytes(), &ReadOptions::default())
                .unwrap_err()
                .to_string()
                .contains("orderIds")
        );
    }
}

#[test]
fn large_order_ids_keep_exact_message_order() {
    let mut order: Vec<_> = (0..20_000).map(|i| json!(format!("missing{i}"))).collect();
    order.extend((0..1500).rev().step_by(2).map(|i| json!(format!("m{i}"))));
    order.extend([json!("m1499"), json!("m1497")]);
    let data = journal(&order, 1500);
    let mut durations = Vec::new();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let result =
            import_session_from(Agent::GeminiCli, data.as_bytes(), &ReadOptions::default())
                .unwrap();
        durations.push(start.elapsed().as_micros());
        assert!(result.summary.is_supported());
        assert_eq!(
            result
                .events
                .iter()
                .filter(|e| matches!(e.value, Event::Message(_)))
                .count(),
            1500
        );
    }
    durations.sort_unstable();
    eprintln!(
        "batch reorder whole import median {} us: {:?}",
        durations[2], durations
    );
    check(&order, 1500);
}
