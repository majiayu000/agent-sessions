use agent_sessions::*;
use serde_json::json;
use std::{collections::BTreeMap, io::Cursor};

fn reference_tally(map: &mut BTreeMap<String, u64>, key: &str) {
    if let Some(count) = map.get_mut(key) {
        *count += 1;
        return;
    }
    let key: String = key.chars().take(96).collect();
    let key = if map.len() >= 128 && !map.contains_key(&key) {
        "<other>".into()
    } else {
        key
    };
    *map.entry(key).or_default() += 1;
}

#[test]
fn unknown_label_counts_preserve_unicode_prefix_collision_and_overflow() {
    let prefixes: Vec<_> = ["x", "中", "🦀", "é"]
        .into_iter()
        .flat_map(|s| [95, 96, 97].into_iter().map(move |n| s.repeat(n)))
        .collect();
    for cap in [0, 116, 128, 133] {
        let mut labels = (0..cap).map(|i| format!("unknown-{i}")).collect::<Vec<_>>();
        for repeat in 0..3 {
            for prefix in &prefixes {
                labels.extend([prefix.clone(), format!("{prefix}a"), format!("{prefix}🦀")]);
            }
            labels.extend(["".into(), "<other>".into(), format!("future-{repeat}")]);
        }
        let mut expected = BTreeMap::new();
        let input = labels
            .iter()
            .map(|label| {
                reference_tally(&mut expected, label);
                json!({"type":label}).to_string()
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut reader = read_from(
            Agent::ClaudeCode,
            Cursor::new(&input),
            &ReadOptions::default(),
        )
        .unwrap();
        assert!(reader.next().is_none());
        let summary = reader.finish();
        assert_eq!(summary.status, ReadStatus::Complete);
        assert_eq!(summary.last_complete_byte, input.len() as u64);
        assert_eq!(summary.lines, labels.len() as u64);
        assert_eq!(summary.unknown_types, expected);
        assert!(summary.ignored_types.is_empty());
    }
}
