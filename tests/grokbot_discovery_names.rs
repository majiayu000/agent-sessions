use agent_sessions::{Agent, DiscoverFilter, discover_directory};
use std::fs;

fn base32(bytes: &[u8]) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let mut bits = 0_u32;
    let mut count = 0;
    for &b in bytes {
        bits = bits << 8 | u32::from(b);
        count += 8;
        while count >= 5 {
            count -= 5;
            out.push(alphabet[((bits >> count) & 31) as usize] as char);
        }
        bits &= (1 << count) - 1;
    }
    if count != 0 {
        out.push(alphabet[((bits << (5 - count)) & 31) as usize] as char);
    }
    out
}

#[test]
fn grokbot_discovery_keeps_only_valid_utf8_transcript_replica_keys() {
    let root = tempfile::tempdir().unwrap();
    let mut accepted = vec![];
    let mut rejected = vec![];
    for (n, valid) in [
        ("a.transcript.replicas.session", true),
        ("雪.transcript.replicas.été", true),
        ("a.transcript.replicas", false),
        ("a.transcript.replica.session", false),
        ("A.TRANSCRIPT.REPLICAS.x", false),
        (".transcript.replicas.", true),
        ("a.settings", false),
    ] {
        let encoded = base32(n.as_bytes());
        let name = format!("{encoded}.blob");
        if valid {
            accepted.push(name);
        } else {
            rejected.push(name);
        }
    }
    // 25 input bytes end exactly on an eight-symbol boundary. One, three
    // or six more symbols can never encode a whole number of bytes.
    let aligned = base32(b"head.transcript.replicas.");
    assert_eq!(aligned.len() % 8, 0);
    for tail in ["A", "AAA", "AAAAAA"] {
        rejected.push(format!("{aligned}{tail}.blob"));
    }
    // Each partial final group permits only zero fill bits. Flip the least
    // significant bit without changing any decoded bytes.
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    for n in 1..=4 {
        let key = format!("head.transcript.replicas.{}", "x".repeat(n));
        let mut alias = base32(key.as_bytes());
        accepted.push(format!("{alias}.blob"));
        let last = alias.pop().unwrap() as u8;
        let i = alphabet.iter().position(|&b| b == last).unwrap();
        alias.push(char::from(alphabet[i ^ 1]));
        rejected.push(format!("{alias}.blob"));
    }
    let max_key = format!("{}.transcript.replicas.", "é".repeat(67));
    accepted.push(format!(
        "{}.blob",
        base32(max_key.as_bytes()).to_ascii_lowercase()
    ));
    let mut malformed = b".transcript.replicas.payload".to_vec();
    malformed.push(0xff);
    rejected.push(format!("{}.blob", base32(&malformed)));
    rejected.push(format!("{}0.blob", base32(b".transcript.replicas.tail")));
    rejected.push(format!("{}.txt", base32(b".transcript.replicas.tail")));
    for n in accepted.iter().chain(&rejected) {
        fs::write(root.path().join(n), "{}").unwrap();
    }
    accepted.sort();
    let out = discover_directory(Agent::GrokBot, root.path(), &DiscoverFilter::default());
    assert!(out.errors.is_empty());
    assert_eq!(
        out.files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        accepted
    );
}
