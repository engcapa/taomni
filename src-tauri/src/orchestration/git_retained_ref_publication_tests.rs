//! Actual original staging/publication boundaries for the distinct REF
//! receipt. No retained owner observation or recovery operation.
use super::*;
use serde_json::{Value, json};

fn before(f: &Fixture) -> IndexWitness {
    IndexWitness::capture_for(&f.repo, &f.checkout, BRANCH, &mut || true, None)
        .unwrap()
        .0
}
fn after(f: &Fixture) -> (IndexWitness, Option<String>) {
    let tree = hex::encode(f.tree);
    IndexWitness::capture_for(
        &f.repo,
        &f.checkout,
        BRANCH,
        &mut || true,
        Some((ARTIFACT, &tree)),
    )
    .unwrap()
}
fn publish(f: &Fixture) -> (IndexWitness, Option<String>) {
    git(
        &f.repo,
        &["update-ref", ARTIFACT, &hex::encode(f.tree), ""],
        "",
    );
    after(f)
}
fn bound(f: &Fixture) -> IndexWitness {
    let mut witness = before(f);
    let (post, seal) = publish(f);
    assert!(witness.pair(&post, seal));
    witness
}
fn canonical(witness: &IndexWitness) -> Value {
    json!({"proof":witness,"seal":"a".repeat(64)})
}
fn validate(f: &Fixture, witness: &IndexWitness) -> bool {
    f.with_anchor(|a| witness.valid(a).unwrap())
}
fn no_old_owner_routes(f: &Fixture, witness: &IndexWitness) {
    let tree = hex::encode(f.tree);
    f.with_anchor(|anchor| {
        let p = anchor.verify(&mut || true).unwrap();
        assert!(
            p.verify_conflicts(anchor, witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.verify_packed_conflicts(anchor, witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.verify_ofs_conflicts(anchor, witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.inspect_ofs_origin(anchor, witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
    });
    assert!(witness.conflict_slot(ConflictSide::Ours).is_none());
    assert!(witness.recovery_slot().is_none());
}

#[test]
fn r3056_ref_original_two_boundary_receipt_is_exact_location_only_and_generic_decoding_denied() {
    for forward in [false, true] {
        let g = Generated::new(forward, false);
        assert!(g.f.objects().is_err());
        let probe = g.f.probe();
        let captured = g.f.with_anchor(|anchor| {
            Objects::capture_publication(
                &probe,
                anchor,
                &g.f.stages,
                &g.f.commits,
                Some(g.f.tree),
                &mut || true,
            )
            .unwrap()
        });
        assert!(captured.packed() && captured.ref_delta() && !captured.ofs());
        assert!(captured.verify(&probe, &mut || true).is_err()); // no generic REF owner decode
        let initial = before(&g.f);
        assert!(initial.ref_conflicts() && !initial.ref_receipt_ready());
        let witness = bound(&g.f);
        assert!(witness.ref_receipt_ready());
        assert!(
            witness.conflicted()
                && witness.packed_conflicts()
                && witness.ref_conflicts()
                && !witness.ofs_conflicts()
        );
        assert!(validate(&g.f, &witness));
        let raw = canonical(&witness);
        let origin = &raw["proof"]["conflicts"];
        assert_eq!(origin["ref"], true);
        for old in ["packed", "ofs", "sides"] {
            assert!(origin.get(old).is_none());
        }
        assert_eq!(witness.conflict_scope().unwrap()["storage"], "packedRef");
        assert!(raw.to_string().len() <= 512);
        let roundtrip: IndexWitness = serde_json::from_value(raw["proof"].clone()).unwrap();
        assert_eq!(canonical(&roundtrip), raw);
        no_old_owner_routes(&g.f, &roundtrip);
    }
}

#[test]
fn r3057_ref_marker_downgrade_upgrade_and_contradictory_flags_cannot_validate_old_provenance() {
    let g = Generated::new(false, false);
    let proof = bound(&g.f);
    let raw = serde_json::to_value(&proof).unwrap();
    for mode in [
        "removed",
        "false",
        "direct",
        "ofs",
        "refAndPacked",
        "refAndOfs",
        "refAndPublicSide",
        "missingPublication",
    ] {
        let mut forged = raw.clone();
        let origin = forged["conflicts"].as_object_mut().unwrap();
        match mode {
            "removed" => {
                origin.remove("ref");
            }
            "false" => {
                origin.insert("ref".into(), json!(false));
            }
            "direct" => {
                origin.remove("ref");
                origin.insert("packed".into(), json!(true));
            }
            "ofs" => {
                origin.remove("ref");
                origin.insert("packed".into(), json!(true));
                origin.insert("ofs".into(), json!(true));
            }
            "refAndPacked" => {
                origin.insert("packed".into(), json!(true));
            }
            "refAndOfs" => {
                origin.insert("ofs".into(), json!(true));
            }
            "refAndPublicSide" => {
                origin.insert("sides".into(), json!([1, 7]));
            }
            "missingPublication" => {
                origin.insert("publication".into(), Value::Null);
            }
            _ => unreachable!(),
        }
        let forged: IndexWitness = serde_json::from_value(forged).unwrap();
        assert!(!validate(&g.f, &forged), "{mode}");
        no_old_owner_routes(&g.f, &forged);
    }
    // Actual old loose, direct and OFS witnesses still have their exact
    // original old shape and validate before marker forgery.
    let loose = Fixture::new();
    let direct = Fixture::new();
    direct.make_pack();
    let ofs = Generated::new(false, true);
    for f in [&loose, &direct, &ofs.f] {
        let old = bound(f);
        let old_raw = serde_json::to_value(&old).unwrap();
        assert!(old_raw["conflicts"].get("ref").is_none());
        assert!(validate(f, &old));
        let mut forged = old_raw.clone();
        let origin = forged["conflicts"].as_object_mut().unwrap();
        origin.remove("packed");
        origin.remove("ofs");
        origin.insert("ref".into(), json!(true));
        let forged: IndexWitness = serde_json::from_value(forged).unwrap();
        assert!(!validate(f, &forged));
        no_old_owner_routes(f, &forged);
    }
}

#[test]
fn r3058_ref_original_pair_cannot_be_added_after_loose_or_replaced_same_bytes() {
    let mut g = Generated::new(true, false);
    let mut original = before(&g.f);
    let (post, seal) = publish(&g.f);
    assert!(!g.previous_index.pair(&post, seal.clone()));
    assert!(!validate(&g.f, &post)); // one capture without matched original is not a receipt
    let [_, idx] = pair_paths(&g.f, g.id);
    let bytes = fs::read(&idx).unwrap();
    let old = g.f._dir.path().join("old-original-index");
    fs::rename(&idx, &old).unwrap();
    immutable(&idx, &bytes);
    let (replacement, seal) = after(&g.f);
    assert!(!original.pair(&replacement, seal));
    let mut fresh = before(&g.f);
    let (same, seal) = after(&g.f);
    assert!(fresh.pair(&same, seal));
    assert!(validate(&g.f, &fresh));
    no_old_owner_routes(&g.f, &fresh);
    // An actual partial index cannot be admitted by capturing only a
    // readable REF-selected subset from a different storage family.
    let partial = Nested::new();
    assert!(
        IndexWitness::capture_for(
            &partial.f.repo,
            &partial.f.checkout,
            BRANCH,
            &mut || true,
            None
        )
        .is_err()
    );
}

#[test]
fn r3059_ref_actual_maximum_dirc4_multi_merge_auto_receipt_fits_canonical_limit() {
    let f = Fixture::new();
    let body = "fixture common repeated blob content\n".repeat(60);
    let mut selected = Vec::new();
    let mut rows = String::new();
    for i in 0..64 {
        let name = format!("sample-{i:03}.txt");
        for stage in [2, 3] {
            // Exercise the maximum receipt shape without weakening the
            // independent bounded directory spelling scan. Concentrate
            // these actual distinct SHA-1 blobs in a single fanout.
            let (expected, text) = (0..65536u32)
                .find_map(|nonce| {
                    let text = format!("{body}unique-{i:03}-{stage}-{nonce}\n");
                    let mut sha = Sha1::new();
                    sha.update(format!("blob {}\0", text.len()));
                    sha.update(text.as_bytes());
                    let id: tree::Oid = sha.finalize().into();
                    (id[0] == 0xab).then_some((id, text))
                })
                .expect("bounded generated fixture fanout");
            let id = put_object(&f, &text);
            assert_eq!(id, expected);
            selected.push(id);
            rows.push_str(&format!("100644 {} {stage}\t{name}\n", hex::encode(id)));
        }
    }
    assert_eq!(selected.iter().copied().collect::<BTreeSet<_>>().len(), 128);
    git(&f.checkout, &["read-tree", "--empty"], "");
    git(&f.checkout, &["update-index", "--index-info"], &rows);
    git(
        &f.checkout,
        &[
            "-c",
            "index.threads=1",
            "-c",
            "index.recordOffsetTable=false",
            "-c",
            "index.recordEndOfIndexEntries=false",
            "update-index",
            "--index-version=4",
        ],
        "",
    );
    let mut heads = String::new();
    let tree = hex::encode(f.tree);
    for i in 0..8 {
        let id = oid_from(&git(
            &f.repo,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@taomni.invalid",
                "commit-tree",
                &tree,
                "-p",
                &f.head,
            ],
            &format!("incoming {i}\n"),
        ));
        heads.push_str(&format!("{}\n", hex::encode(id)));
        selected.push(id);
    }
    selected.push(oid_from(f.head.as_bytes()));
    selected.push(f.tree);
    let admin = f.common().join("worktrees/checkout");
    for (name, value) in [
        ("MERGE_HEAD", heads),
        ("ORIG_HEAD", format!("{}\n", f.head)),
        ("MERGE_MODE", "no-ff\n".into()),
        ("MERGE_MSG", "fixture merge only\n".into()),
        ("AUTO_MERGE", format!("{tree}\n")),
    ] {
        immutable(&admin.join(name), value.as_bytes());
    }
    let prefix = pack_dir(&f).join("pack");
    let list = selected
        .iter()
        .map(|v| format!("{}\n", hex::encode(v)))
        .collect::<String>();
    git(
        &f.repo,
        &[
            "pack-objects",
            "--window=16",
            "--depth=4",
            "--no-delta-base-offset",
            "--no-reuse-delta",
            "--no-reuse-object",
            prefix.to_str().unwrap(),
        ],
        &list,
    );
    remove_loose(&f, selected);
    let witness = bound(&f);
    assert!(validate(&f, &witness));
    let value = canonical(&witness);
    assert_eq!(value["proof"]["format"], "dirc4");
    let origin = &value["proof"]["conflicts"];
    assert_eq!(origin["records"], 128);
    assert_eq!(origin["groups"], 64);
    assert_eq!(origin["blobs"], 128);
    assert_eq!(origin["heads"], 8);
    assert_eq!(origin["mode"], "multiMergeAuto");
    assert_eq!(origin["ref"], true);
    assert_eq!(value.to_string().len(), 507);
}

#[path = "git_retained_ref_observation_tests.rs"]
mod observation;
