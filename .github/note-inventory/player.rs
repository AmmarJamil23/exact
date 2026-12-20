//! Seed count errors in a copy of Player's real admission result.
#[path = "census/by_total.rs"]
mod by_total;
#[path = "census/audit.rs"]
mod named;
#[path = "census/original.rs"]
mod original;

use exact_core_plan::Counts;
use exact_plan::Plan;
use serde_json::Value;
use std::{panic::catch_unwind, path::Path};

type Audit = fn(&Plan, &[u8], &Counts, &Value);

#[test]
fn player_counts_two_videos_and_one_audio_flag() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let schema = std::fs::read(root.join("plan/tables/format.json")).unwrap();
    let schema = serde_json::from_slice(&schema).unwrap();
    let bytes = contract::compile_path(&root.join("apps/player/app.contract"))
        .unwrap()
        .encode();
    let plan = Plan::decode(&bytes).unwrap();
    let counts = exact_core_link::admit(&plan).unwrap().used;
    let accepts = |check: Audit, usage: &Counts| {
        catch_unwind(|| check(&plan, &bytes, usage, &schema)).is_ok()
    };
    let n = plan.nodes.len();
    let node_sum: usize = counts
        .iter()
        .filter(|(k, _)| k.starts_with("node."))
        .map(|(_, n)| n)
        .sum();
    println!("Player has {n} wire nodes. Its counts, including flags, sum to {node_sum}.");
    assert_eq!((n, node_sum), (39, 40));
    assert_eq!((counts["node.Video"], counts["node.Audio"]), (2, 1));
    assert!(!accepts(original::check, &counts));
    assert!(accepts(by_total::check, &counts));
    assert!(accepts(named::check, &counts));

    // Two wrong names can cancel out in a total.
    for prefix in ["node.", "prop.", "style.", "table.", "opcode."] {
        let mut keys = counts.keys().filter(|k| {
            k.strip_prefix(prefix).is_some_and(|name| {
                !name.contains('.') && !matches!(name, "Video" | "Audio" | "UnsupportedVideo")
            })
        });
        let (from, to) = (keys.next().unwrap(), keys.next().unwrap());
        let mut seed = counts.clone();
        *seed.get_mut(from).unwrap() -= 1;
        *seed.get_mut(to).unwrap() += 1;
        if matches!(prefix, "node." | "prop." | "style.") {
            assert!(accepts(by_total::check, &seed));
        }
        assert!(!accepts(named::check, &seed));
        println!("Caught one {from} counted as {to}.");
    }
    for (flag, row) in [
        ("node.UnsupportedVideo", "node.Video"),
        ("prop.text.non-text-node", "prop.text"),
        ("prop.imageSource.non-image-node", "prop.imageSource"),
    ] {
        let mut seed = counts.clone();
        let too_many = counts.get(row).copied().unwrap_or(0) + 1;
        seed.insert(flag.into(), too_many);
        assert!(!accepts(named::check, &seed));
        println!("Caught more {flag} flags than {row} rows.");
    }
}
