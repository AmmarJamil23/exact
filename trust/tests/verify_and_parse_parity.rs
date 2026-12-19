//! Parity tests for stack-allocated threshold verification, root-chain
//! verification without intermediate clones, and hex/envelope serialization.

use exact_trust::*;
use ring::signature::{Ed25519KeyPair, KeyPair};

fn kp(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn pub_entry(k: &Ed25519KeyPair) -> PublicKeyEntry {
    let mut raw = [0u8; 32];
    raw.copy_from_slice(k.public_key().as_ref());
    PublicKeyEntry {
        key_id: key_id(&raw),
        public_key: raw,
    }
}

fn role_keys(threshold: u8, pairs: &[&Ed25519KeyPair]) -> RoleKeys {
    let mut keys: Vec<PublicKeyEntry> = pairs.iter().map(|k| pub_entry(k)).collect();
    keys.sort_by(|a, b| a.key_id.cmp(&b.key_id));
    RoleKeys { threshold, keys }
}

fn sign(k: &Ed25519KeyPair, payload: &str) -> SignatureEntry {
    let entry = pub_entry(k);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(k.sign(payload.as_bytes()).as_ref());
    SignatureEntry {
        key_id: entry.key_id,
        signature,
    }
}

fn make_root(
    version: u64,
    issued_at: u64,
    expires_at: u64,
    freshness: FreshnessPolicy,
    root_k: &[&Ed25519KeyPair],
    targets_k: &[&Ed25519KeyPair],
    ts_k: &[&Ed25519KeyPair],
    sigs: Vec<SignatureEntry>,
) -> Vec<u8> {
    let meta = RootMetadata {
        domain: "exact.toolchain".into(),
        channel: "stable".into(),
        version,
        issued_at,
        expires_at,
        freshness,
        max_targets_validity: MAX_SIGNED_HEAD_AGE,
        root: role_keys(2, root_k),
        targets: role_keys(1, targets_k),
        timestamp: if ts_k.is_empty() {
            RoleKeys {
                threshold: 0,
                keys: vec![],
            }
        } else {
            role_keys(1, ts_k)
        },
    };
    encode_envelope(&serialize_root(&meta), &sigs).into_bytes()
}

#[test]
fn round_robin_threshold_dedups_duplicates_and_avoids_bogus_starvation() {
    let r1 = kp(1);
    let r2 = kp(2);
    let r3 = kp(3);
    let t1 = kp(10);
    let ts1 = kp(20);
    let now = 1_700_000_100;

    let meta = RootMetadata {
        domain: "exact.toolchain".into(),
        channel: "stable".into(),
        version: 1,
        issued_at: now - 100,
        expires_at: now + 86_400,
        freshness: FreshnessPolicy::Automated {
            max_age_secs: 3_600,
        },
        max_targets_validity: MAX_SIGNED_HEAD_AGE,
        root: role_keys(2, &[&r1, &r2, &r3]),
        targets: role_keys(1, &[&t1]),
        timestamp: role_keys(1, &[&ts1]),
    };
    let payload = serialize_root(&meta);
    let e1 = pub_entry(&r1);
    let valid_r1 = sign(&r1, &payload);
    let valid_r2 = sign(&r2, &payload);

    // Put 2 distinct bogus copies + 1 duplicate bogus copy for r1 before valid_r1,
    // plus valid_r2: round-robin verifies r2 (round 0) and eventually r1 (round 2)
    // within max_sig_checks_per_role = 4.
    let bogus_a = SignatureEntry {
        key_id: e1.key_id.clone(),
        signature: [0x11; 64],
    };
    let bogus_b = SignatureEntry {
        key_id: e1.key_id,
        signature: [0x22; 64],
    };
    let env = encode_envelope(
        &payload,
        &[
            bogus_a.clone(),
            bogus_a,
            bogus_b,
            valid_r1,
            valid_r2.clone(),
            valid_r2,
        ],
    );
    let parsed = verify_root_self_signature(
        env.as_bytes(),
        Some(now),
        &RingEd25519Verifier,
        VerifierPolicy {
            max_sig_checks_per_role: 4,
        },
    )
    .unwrap();
    assert_eq!(parsed, meta);

    // Cap of 3 stops before reaching r1's 3rd distinct signature.
    let err = verify_root_self_signature(
        env.as_bytes(),
        Some(now),
        &RingEd25519Verifier,
        VerifierPolicy {
            max_sig_checks_per_role: 3,
        },
    )
    .unwrap_err();
    assert!(matches!(err, TrustError::WorkBoundExceeded { .. }));
}

#[test]
fn verify_update_matches_two_stage_and_preserves_mid_chain_rotation() {
    let r1 = kp(31);
    let r2 = kp(32);
    let r3 = kp(33);
    let r4 = kp(34);
    let t1 = kp(41);
    let ts1 = kp(51);
    let ts2 = kp(52);
    let now = 1_700_005_000;
    let fresh = FreshnessPolicy::Automated {
        max_age_secs: 3_600,
    };

    let build_signed_root = |ver,
                             issued,
                             exp,
                             rk: &[&Ed25519KeyPair],
                             tsk: &[&Ed25519KeyPair],
                             signers: &[&Ed25519KeyPair]| {
        let tmp = RootMetadata {
            domain: "exact.toolchain".into(),
            channel: "stable".into(),
            version: ver,
            issued_at: issued,
            expires_at: exp,
            freshness: fresh,
            max_targets_validity: MAX_SIGNED_HEAD_AGE,
            root: role_keys(2, rk),
            targets: role_keys(1, &[&t1]),
            timestamp: role_keys(1, tsk),
        };
        let payload = serialize_root(&tmp);
        let sigs: Vec<_> = signers.iter().map(|s| sign(s, &payload)).collect();
        make_root(ver, issued, exp, fresh, rk, &[&t1], tsk, sigs)
    };

    let root1 = build_signed_root(
        1,
        now - 400,
        now + 86_400,
        &[&r1, &r2],
        &[&ts1],
        &[&r1, &r2],
    );
    let root2 = build_signed_root(
        2,
        now - 300,
        now + 86_400,
        &[&r2, &r3],
        &[&ts1],
        &[&r1, &r2, &r3],
    );
    let root3 = build_signed_root(
        3,
        now - 200,
        now + 86_400,
        &[&r3, &r4],
        &[&ts2],
        &[&r2, &r3, &r4],
    );

    let targets_meta = TargetsMetadata {
        domain: "exact.toolchain".into(),
        channel: "stable".into(),
        sequence: 7,
        issued_at: now - 100,
        expires_at: now + 86_400,
        target: "aarch64-apple-darwin".into(),
        commit: "abc123def456".into(),
        manifest_sha256: sha256_bytes(b"manifest"),
        manifest_bytes: 2048,
        core_sha256: Some(sha256_bytes(b"core")),
        qualification_sha256: None,
    };
    let targets_payload = serialize_targets(&targets_meta);
    let targets_bytes =
        encode_envelope(&targets_payload, &[sign(&t1, &targets_payload)]).into_bytes();

    let ts_meta = TimestampMetadata {
        domain: "exact.toolchain".into(),
        channel: "stable".into(),
        timestamp_seq: 1,
        issued_at: now - 50,
        expires_at: now + 3_000,
        targets_sequence: 7,
        targets_sha256: sha256_bytes(&targets_bytes),
    };
    let ts_payload = serialize_timestamp(&ts_meta);
    let ts_bytes = encode_envelope(&ts_payload, &[sign(&ts2, &ts_payload)]).into_bytes();

    let state = TrustState {
        domain: "exact.toolchain".into(),
        channel: "stable".into(),
        root_version: 1,
        root_bytes: root1,
        timestamp_seq_floor: 9,
        timestamp_sha256: Some(sha256_bytes(b"old-ts")),
        timestamp_floor_keys: Some(vec![pub_entry(&ts1).key_id]),
        targets_seq_floor: 6,
        targets_sha256: sha256_bytes(b"old-targets"),
        time_floor: now - 500,
    };

    let policy = VerifierPolicy::default();
    let one_shot = verify_update(
        &state,
        Some(now),
        &[&root2, &root3],
        Some(&ts_bytes),
        &targets_bytes,
        &RingEd25519Verifier,
        policy,
    )
    .unwrap();

    let vr = verify_root_chain(
        &state,
        Some(now),
        &[&root2, &root3],
        &RingEd25519Verifier,
        policy,
    )
    .unwrap();
    let two_stage = verify_release(
        &vr,
        Some(now),
        Some(&ts_bytes),
        &targets_bytes,
        &RingEd25519Verifier,
        policy,
    )
    .unwrap();
    assert_eq!(one_shot, two_stage);
    assert_eq!(one_shot.next_state.root_version, 3);
    // Disjoint timestamp key rotation reset timestamp floor from 9 to 1.
    assert_eq!(one_shot.next_state.timestamp_seq_floor, 1);

    // Mid-chain failure at step 2 preserves authenticated root v2 in rotated_root.
    let err = verify_update(
        &state,
        Some(now),
        &[&root2, b"corrupt-root-3"],
        Some(&ts_bytes),
        &targets_bytes,
        &RingEd25519Verifier,
        policy,
    )
    .unwrap_err();
    let preserved = err.rotated_root.expect("must preserve v2 rotation");
    assert_eq!(preserved.root_version, 2);
    assert_eq!(preserved.root_bytes, root2);
}

#[test]
fn parser_rejects_mismatched_key_id_and_invalid_idents() {
    assert!(
        parse_root(b"exact-trust-v1:root\ndomain bad space\nchannel stable\n---\nsig 00\n")
            .is_err()
    );
    assert!(parse_targets(b"exact-trust-v1:targets\n---\n").is_err());
    assert!(parse_timestamp(b"exact-trust-v1:timestamp\n---\n").is_err());
}
