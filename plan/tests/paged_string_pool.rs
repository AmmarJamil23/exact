use exact_plan::{
    builder::PlanBuilder, input::PlanInput, table_id::ALL_MASK, LocalesRow, Plan, PlanError, StrId,
    TextsRange, TextsRow, TypeKind,
};

fn build_large_localized_plan() -> Plan {
    let mut b = PlanBuilder::new(1, 1);
    let str_ty = b.primitive(TypeKind::String);
    let init = b.constant(&exact_plan::Value::str("en"));
    let locale_slot = b.slot("locale", str_ty, init);
    let mut plan = b.finish().unwrap();
    plan.locale = Some(locale_slot);

    let locale_name = StrId(plan.strings.len() as u32);
    plan.strings.push("en");
    let empty = StrId(plan.strings.len() as u32);
    plan.strings.push("");

    let start = plan.texts.len() as u32;
    for i in 0..2500usize {
        let key = StrId(plan.strings.len() as u32);
        plan.strings.push(format!("k.{i:05}"));
        let text = StrId(plan.strings.len() as u32);
        if i % 64 == 0 {
            plan.strings.push(format!(
                "Long message #{i} for {{name}}: {}",
                "localized copy block ".repeat(10)
            ));
        } else {
            plan.strings
                .push(format!("Message #{i} for {{name}} in section {}", i / 16));
        }
        plan.texts.push(TextsRow { key, text });
    }
    plan.locales.push(LocalesRow {
        name: locale_name,
        rtl: false,
        format: empty,
        texts: TextsRange { start, len: 2500 },
    });
    plan.validate().unwrap();
    plan
}

#[test]
fn owned_large_plan_defaults_to_flat_and_pages_when_opted_in() {
    let plan = build_large_localized_plan();
    let bytes = plan.encode();

    let default_input = PlanInput::decode::<ALL_MASK>(&bytes).unwrap();
    let default_decoded = default_input.plan();
    let (default_paged, default_pages, default_mat, _) = default_decoded.strings.storage_stats();
    assert!(!default_paged && default_pages == 0 && default_mat == 0);
    assert_eq!(default_decoded.encode(), bytes);

    let input = PlanInput::decode_paged_strings::<ALL_MASK>(&bytes).unwrap();
    let decoded = input.plan();
    let (is_paged, pages, materialized, retained) = decoded.strings.storage_stats();
    assert!(is_paged && pages >= 4);
    assert_eq!(
        materialized, 0,
        "decode and validate_texts must not pin cold pages"
    );
    let raw_text: usize = plan.strings.iter().map(str::len).sum();
    assert!(
        retained < raw_text / 2,
        "retained={retained} raw={raw_text}"
    );

    assert!(decoded.strings.contains("k.02499"));
    assert!(!decoded.strings.contains("copyText"));
    assert_eq!(decoded.encode(), bytes);
    assert_eq!(decoded.strings.storage_stats().2, 0);

    assert_eq!(
        decoded.localized("en", "k.01234"),
        plan.localized("en", "k.01234")
    );
    assert!(decoded.strings.storage_stats().2 > 0);
    assert!(decoded.strings.storage_stats().2 < pages);
}

#[test]
fn owned_paged_working_set_sweep_retains_served_pages_and_is_idempotent() {
    let plan = build_large_localized_plan();
    let bytes = plan.encode();
    let flat_bytes: usize =
        plan.strings.iter().map(str::len).sum::<usize>() + plan.strings.len() * 4;

    let input = PlanInput::decode_paged_strings::<ALL_MASK>(&bytes).unwrap();
    let decoded = input.plan();
    let n = decoded.strings.len();
    let (is_paged, pages, cold_loaded, cold_retained) = decoded.strings.storage_stats();
    assert!(is_paged && pages > 0 && cold_loaded == 0);
    assert!(cold_retained < flat_bytes);

    // Traverse an increasing prefix of string IDs to simulate growing working sets.
    let mut prev_loaded = cold_loaded;
    let mut prev_retained = cold_retained;
    for pct in [10usize, 25, 50, 100] {
        let limit = (n * pct) / 100;
        for id in 0..limit {
            assert_eq!(decoded.strings.get(id), Some(plan.str(StrId(id as u32))));
        }
        let (_, total_pages, loaded, retained) = decoded.strings.storage_stats();
        assert_eq!(total_pages, pages);
        assert!(loaded >= prev_loaded && loaded <= pages);
        assert!(retained >= prev_retained);
        if pct <= 50 {
            assert!(
                retained < flat_bytes,
                "pct={pct} retained={retained} flat={flat_bytes}"
            );
        }
        prev_loaded = loaded;
        prev_retained = retained;
    }
    assert_eq!(prev_loaded, pages);

    // A second full traversal reuses already materialized pages with identical counters.
    for id in 0..n {
        assert_eq!(decoded.strings.get(id), Some(plan.str(StrId(id as u32))));
    }
    assert_eq!(
        decoded.strings.storage_stats(),
        (true, pages, pages, prev_retained)
    );
}

#[test]
fn owned_paged_decoder_refuses_corrupted_utf8_before_later_truncation() {
    let plan = build_large_localized_plan();
    let mut bad = plan.encode();
    let needle = b"k.01500";
    let at = bad.windows(needle.len()).position(|w| w == needle).unwrap();
    bad[at] = 0xff;

    assert_eq!(
        PlanInput::decode_paged_strings::<ALL_MASK>(&bad).err(),
        Some(PlanError::BadUtf8)
    );
    assert_eq!(
        PlanInput::decode_paged_strings::<ALL_MASK>(&bad[..at + needle.len() + 2]).err(),
        Some(PlanError::BadUtf8)
    );
}
