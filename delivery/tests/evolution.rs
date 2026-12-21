use exact_delivery::{
    check_beta_ota_evolution, CollectionEvolutionEntry, EvolutionManifest, EvolutionRefusal,
    OtaEvolutionVerdict, VersionRange,
};
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
use exact_delivery::{check_ga_ota_evolution, SafeModeRefusal};
use std::collections::BTreeMap;

fn notes_manifest(
    shape_digest: u64,
    shape_ver: u32,
    op_ver: u32,
    store_ver: u32,
) -> EvolutionManifest {
    let mut collections = BTreeMap::new();
    collections.insert(
        "notes".into(),
        CollectionEvolutionEntry {
            sourced: true,
            shape_digest,
            shape: VersionRange::new(1, shape_ver),
            outbox_ops: Some(VersionRange::new(1, op_ver)),
        },
    );
    EvolutionManifest {
        collections,
        byte_store: VersionRange::new(2, store_ver),
        game_save: Some(VersionRange::new(3, 3)),
    }
}

#[test]
fn beta_ota_accepts_unchanged_sourced_collection_shape_and_ops() {
    let base = notes_manifest(0x1111, 1, 1, 2);
    let cand = notes_manifest(0x1111, 1, 1, 2);
    assert_eq!(
        check_beta_ota_evolution(&base, &cand),
        Ok(OtaEvolutionVerdict::RollbackSafe)
    );
}

#[test]
fn seeded_beta_ota_refuses_sourced_collection_shape_or_op_change() {
    let base = notes_manifest(0x1111, 1, 1, 2);
    let changed_digest = notes_manifest(0x2222, 1, 1, 2);
    assert_eq!(
        check_beta_ota_evolution(&base, &changed_digest),
        Err(EvolutionRefusal::BetaSourcedCollectionChange {
            collection: "notes".into()
        })
    );
    let changed_ops = notes_manifest(0x1111, 1, 2, 2);
    assert_eq!(
        check_beta_ota_evolution(&base, &changed_ops),
        Err(EvolutionRefusal::BetaSourcedCollectionChange {
            collection: "notes".into()
        })
    );
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[test]
fn ga_ota_requires_pre_staged_compatible_recovery_for_irreversible_migration() {
    let v1 = notes_manifest(0x1111, 1, 1, 2);
    let v2 = notes_manifest(0x2222, 2, 2, 2);
    assert_eq!(
        check_ga_ota_evolution(None, &v1, &v2),
        Err(EvolutionRefusal::RequiresStagedRecovery {
            surface: "collection.notes.shape".into(),
            recovery_max_reader: 1,
            candidate_written: 2,
        })
    );
    // Bridge generation staged on disk reads both v1 and v2.
    let mut bridge = notes_manifest(0x2222, 2, 2, 2);
    bridge.collections.get_mut("notes").unwrap().shape = VersionRange::new(1, 2);
    bridge.collections.get_mut("notes").unwrap().outbox_ops = Some(VersionRange::new(1, 2));
    assert_eq!(
        check_ga_ota_evolution(Some(&bridge), &v1, &v2),
        Ok(OtaEvolutionVerdict::AdmittedWithStagedRecovery)
    );
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[test]
fn safe_mode_refusal_triggers_only_on_e4_invariant_violation() {
    assert!(SafeModeRefusal::check_embedded(2, 1, 2).is_none());
    let refusal = SafeModeRefusal::check_embedded(3, 1, 2).expect("must fail closed");
    assert_eq!(refusal.on_disk_schema, 3);
    assert!(refusal
        .remediation
        .contains("without fetching an online hotfix"));
}

fn assert_refusal(
    recovery: &EvolutionManifest,
    candidate: &EvolutionManifest,
    expected: EvolutionRefusal,
) {
    assert_eq!(
        check_beta_ota_evolution(recovery, candidate).unwrap_err(),
        expected
    );
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    assert_eq!(
        check_ga_ota_evolution(None, recovery, candidate).unwrap_err(),
        expected
    );
}

#[test]
fn evolution_reports_the_first_invalid_range_before_comparing_manifests() {
    let base = notes_manifest(0x1111, 1, 1, 2);
    let mut candidate = notes_manifest(0x1111, 0, 0, 1);
    candidate.game_save = Some(VersionRange::new(0, 1));
    let invalid = |candidate: &EvolutionManifest, surface: &str| {
        assert_refusal(
            &base,
            candidate,
            EvolutionRefusal::InvalidRange {
                surface: surface.into(),
            },
        );
    };
    invalid(&candidate, "byte_store");
    candidate.byte_store = base.byte_store;
    invalid(&candidate, "game_save");
    candidate.game_save = base.game_save;
    invalid(&candidate, "collection.notes.shape");
    candidate.collections.get_mut("notes").unwrap().shape = base.collections["notes"].shape;
    invalid(&candidate, "collection.notes.outbox_ops");
}

#[test]
fn beta_and_ga_evolution_refuse_removed_or_added_game_save_and_outbox_ops() {
    let base = notes_manifest(0x1111, 1, 1, 2);

    // 1. Removing game_save fails closed in both Beta and GA.
    let mut removed_save = base.clone();
    removed_save.game_save = None;
    assert_refusal(
        &base,
        &removed_save,
        EvolutionRefusal::RemovedPersistedSurface {
            surface: "game_save".into(),
        },
    );

    // 2. Adding a new game_save absent from recovery fails closed in both Beta and GA.
    assert_refusal(
        &removed_save,
        &base,
        EvolutionRefusal::RequiresStagedRecovery {
            surface: "game_save".into(),
            recovery_max_reader: 0,
            candidate_written: 3,
        },
    );

    // 3. Non-sourced collections check outbox_ops evolution (add, remove, and version bump).
    let mut local_base = EvolutionManifest {
        collections: BTreeMap::new(),
        byte_store: VersionRange::new(1, 1),
        game_save: None,
    };
    local_base.collections.insert(
        "drafts".into(),
        CollectionEvolutionEntry {
            sourced: false,
            shape_digest: 0xAAAA,
            shape: VersionRange::new(1, 1),
            outbox_ops: Some(VersionRange::new(1, 1)),
        },
    );
    let mut bumped_ops = local_base.clone();
    bumped_ops.collections.get_mut("drafts").unwrap().outbox_ops = Some(VersionRange::new(1, 2));
    assert_refusal(
        &local_base,
        &bumped_ops,
        EvolutionRefusal::RequiresStagedRecovery {
            surface: "collection.drafts.outbox_ops".into(),
            recovery_max_reader: 1,
            candidate_written: 2,
        },
    );

    let mut no_ops = local_base.clone();
    no_ops.collections.get_mut("drafts").unwrap().outbox_ops = None;
    assert_refusal(
        &no_ops,
        &local_base,
        EvolutionRefusal::RequiresStagedRecovery {
            surface: "collection.drafts.outbox_ops".into(),
            recovery_max_reader: 0,
            candidate_written: 1,
        },
    );
    assert_refusal(
        &local_base,
        &no_ops,
        EvolutionRefusal::RemovedPersistedSurface {
            surface: "collection.drafts.outbox_ops".into(),
        },
    );
}
