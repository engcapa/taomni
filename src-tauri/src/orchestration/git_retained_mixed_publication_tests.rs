//! Actual fresh original mixed publication: no owner comparison or
//! decoded product capability. Real disposable Git pairs and index.
use super::*;
use serde_json::{Value, json};
use sha1::Sha1;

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
    let mut proof = before(f);
    let (post, seal) = publish(f);
    assert!(proof.pair(&post, seal));
    proof
}
fn canonical(proof: &IndexWitness) -> Value {
    json!({"proof":proof,"seal":"a".repeat(64)})
}
fn valid(f: &Fixture, proof: &IndexWitness) -> bool {
    f.with_anchor(|a| proof.valid(a).unwrap())
}
fn deny_old(f: &Fixture, proof: &IndexWitness) {
    let tree = hex::encode(f.tree);
    f.with_anchor(|a| {
        let p = a.verify(&mut || true).unwrap();
        assert!(
            p.verify_conflicts(a, proof, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.verify_packed_conflicts(a, proof, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.verify_ofs_conflicts(a, proof, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.inspect_ofs_origin(a, proof, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.verify_ref_conflicts(a, proof, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.inspect_ref_origin(a, proof, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
    });
    assert!(proof.recovery_slot().is_none());
    for side in [ConflictSide::Base, ConflictSide::Ours, ConflictSide::Theirs] {
        assert!(proof.conflict_slot(side).is_none());
    }
}

#[test]
fn r3091_mixed_new_original_two_boundaries_location_only_and_all_old_storage_routes_denied() {
    let n = LinkedMixed::new();
    let f = &n.f;
    let original_bytes = pair_paths(f, n.id).each_ref().map(|p| fs::read(p).unwrap());
    f.with_anchor(|a| {
        let p = a.verify(&mut || true).unwrap();
        let captured =
            Objects::capture_publication(&p, a, &f.stages, &f.commits, Some(f.tree), &mut || true)
                .unwrap();
        assert!(captured.packed() && captured.mixed() && !captured.ofs() && !captured.ref_delta());
        captured.recheck_publication(&p, a, &mut || true).unwrap();
        assert!(captured.recheck(&p).is_err());
        assert!(captured.verify(&p, &mut || true).is_err());
        assert!(captured.verify_ref(&p, &mut || true).is_err());
        assert!(
            Objects::capture_ref(&p, &f.stages, &f.commits, Some(f.tree), &mut || true).is_err()
        );
    });
    assert!(f.objects().is_err());
    let first = before(f);
    assert!(first.mixed_conflicts() && !first.mixed_receipt_ready());
    assert!(!valid(f, &first));
    let witness = bound(f);
    assert!(witness.mixed_receipt_ready() && witness.conflicted() && witness.packed_conflicts());
    assert!(!witness.ofs_conflicts() && !witness.ref_conflicts());
    assert!(valid(f, &witness));
    let raw = canonical(&witness);
    let origin = &raw["proof"]["conflicts"];
    assert_eq!(origin["mixed"], true);
    for field in ["packed", "ofs", "ref", "sides"] {
        assert!(origin.get(field).is_none());
    }
    assert_eq!(witness.conflict_scope().unwrap()["storage"], "packedMixed");
    assert!(raw.to_string().len() <= 512);
    let roundtrip: IndexWitness = serde_json::from_value(raw["proof"].clone()).unwrap();
    assert_eq!(canonical(&roundtrip), raw);
    deny_old(f, &roundtrip);
    for (p, bytes) in pair_paths(f, n.id).iter().zip(original_bytes) {
        assert_eq!(fs::read(p).unwrap(), bytes);
    }
}

#[test]
fn r3092_mixed_exclusive_marker_cannot_downgrade_upgrade_or_borrow_old_receipts() {
    let n = LinkedMixed::new();
    let f = &n.f;
    let proof = bound(f);
    let raw = serde_json::to_value(&proof).unwrap();
    for mode in [
        "removed",
        "false",
        "direct",
        "ofs",
        "ref",
        "mixedAndPacked",
        "mixedAndOfs",
        "mixedAndRef",
        "mixedAndSide",
        "missingPublication",
    ] {
        let mut forged = raw.clone();
        let o = forged["conflicts"].as_object_mut().unwrap();
        match mode {
            "removed" => {
                o.remove("mixed");
            }
            "false" => {
                o.insert("mixed".into(), json!(false));
            }
            "direct" => {
                o.remove("mixed");
                o.insert("packed".into(), json!(true));
            }
            "ofs" => {
                o.remove("mixed");
                o.insert("packed".into(), json!(true));
                o.insert("ofs".into(), json!(true));
            }
            "ref" => {
                o.remove("mixed");
                o.insert("ref".into(), json!(true));
            }
            "mixedAndPacked" => {
                o.insert("packed".into(), json!(true));
            }
            "mixedAndOfs" => {
                o.insert("ofs".into(), json!(true));
            }
            "mixedAndRef" => {
                o.insert("ref".into(), json!(true));
            }
            "mixedAndSide" => {
                o.insert("sides".into(), json!([1, 7]));
            }
            "missingPublication" => {
                o.insert("publication".into(), Value::Null);
            }
            _ => unreachable!(),
        }
        let forged: IndexWitness = serde_json::from_value(forged).unwrap();
        assert!(!valid(f, &forged), "{mode}");
        deny_old(f, &forged);
    }
    // Actual old loose/direct/OFS/REF originals keep their own exact
    // representation/validity and cannot become mixed by flag editing.
    let loose = Fixture::new();
    let old = bound(&loose);
    let check_upgrade = |fixture: &Fixture, prior: &IndexWitness| {
        assert!(valid(fixture, prior));
        let mut raw = serde_json::to_value(prior).unwrap();
        assert!(raw["conflicts"].get("mixed").is_none());
        let old: IndexWitness = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(&old).unwrap(), raw);
        let o = raw["conflicts"].as_object_mut().unwrap();
        for name in ["packed", "ofs", "ref"] {
            o.remove(name);
        }
        o.insert("mixed".into(), json!(true));
        let fake: IndexWitness = serde_json::from_value(raw).unwrap();
        assert!(!valid(fixture, &fake));
        deny_old(fixture, &fake);
    };
    check_upgrade(&loose, &old);
    let pure = ["direct", "ofs", "ref"].map(|mode| n.pure(mode));
    remove(f, n.id);
    for (i, (pack, index, id)) in pure.into_iter().enumerate() {
        install(f, &pack, &index, id);
        // Each distinct old original fixture gets its own real creation
        // boundary, not a second create of the already-published ref.
        git(
            &f.repo,
            &["update-ref", "-d", ARTIFACT, &hex::encode(f.tree)],
            "",
        );
        let old = bound(f);
        assert!(old.packed_conflicts() && !old.mixed_conflicts());
        assert_eq!(old.ofs_conflicts(), i == 1);
        assert_eq!(old.ref_conflicts(), i == 2);
        check_upgrade(f, &old);
        remove(f, id);
    }
}

#[test]
fn r3093_mixed_unmatched_old_or_replaced_original_anchor_and_pair_never_supply_publication() {
    let n = LinkedMixed::new();
    let f = &n.f;
    let mut initial = before(f);
    // Actual reference is missing before publish; no completion seal.
    let tree = hex::encode(f.tree);
    assert!(
        IndexWitness::capture_for(
            &f.repo,
            &f.checkout,
            BRANCH,
            &mut || true,
            Some((ARTIFACT, &tree))
        )
        .is_err()
    );
    let (post, seal) = publish(f);
    let mut legacy = n.previous_index.clone();
    assert!(!legacy.pair(&post, seal.clone()));
    assert!(!valid(f, &post));
    assert!(initial.pair(&post, seal));
    assert!(valid(f, &initial));

    let mut original = before(f);
    let [_, idx] = pair_paths(f, n.id);
    let bytes = fs::read(&idx).unwrap();
    let old = f._dir.path().join("old-index");
    fs::rename(&idx, &old).unwrap();
    immutable(&idx, &bytes);
    let (replacement, seal) = after(f);
    assert!(!original.pair(&replacement, seal));
    assert!(!original.mixed_receipt_ready());
    // Same valid child common/pair/checkout bytes, new root identity.
    let mut original = before(f);
    let moved = f._dir.path().join("old-repo");
    fs::rename(&f.repo, &moved).unwrap();
    fs::create_dir(&f.repo).unwrap();
    for e in fs::read_dir(&moved).unwrap() {
        let e = e.unwrap();
        fs::rename(e.path(), f.repo.join(e.file_name())).unwrap();
    }
    fs::remove_dir(moved).unwrap();
    let (replacement, seal) = after(f);
    assert!(!original.pair(&replacement, seal));
    assert!(!original.mixed_receipt_ready());
    let mut fresh = before(f);
    let (same, seal) = after(f);
    assert!(fresh.pair(&same, seal));
    assert!(valid(f, &fresh));
    deny_old(f, &fresh);
    // Selected original mixed chain must be wholly protected; the
    // unselected original intermediate cannot reappear as loose.
    let ancestor = n.objects[1];
    immutable(&loose_path(f, ancestor), &n.loose[&ancestor]);
    assert!(IndexWitness::capture_for(&f.repo, &f.checkout, BRANCH, &mut || true, None).is_err());
}

#[test]
fn r3094_mixed_actual_maximum_dirc4_multi_merge_auto_receipt_fits_canonical_limit() {
    let mixed = RealMixed::new();
    let f = Fixture::new();
    for (oid, body) in mixed.objects.iter().zip(&mixed.bodies) {
        assert_eq!(
            oid_from(&binary_git(
                &f.repo,
                &["hash-object", "-w", "--stdin"],
                body.as_bytes()
            )),
            *oid
        );
    }
    let body = "fixture common repeated blob content\n".repeat(60);
    let mut selected = Vec::new();
    let mut rows = String::new();
    for i in 0..64 {
        let name = format!("sample-{i:03}.txt");
        for stage in [2, 3] {
            let oid = if i == 0 {
                mixed.objects[if stage == 2 { 2 } else { 4 }]
            } else {
                let (expected, text) = (0..65536u32)
                    .find_map(|nonce| {
                        let text = format!("{body}unique-{i:03}-{stage}-{nonce}\n");
                        let mut sha = Sha1::new();
                        sha.update(format!("blob {}\0", text.len()));
                        sha.update(text.as_bytes());
                        let id: tree::Oid = sha.finalize().into();
                        (id[0] == 0xab).then_some((id, text))
                    })
                    .expect("bounded fixture fanout");
                let actual = oid_from(&binary_git(
                    &f.repo,
                    &["hash-object", "-w", "--stdin"],
                    text.as_bytes(),
                ));
                assert_eq!(actual, expected);
                actual
            };
            selected.push(oid);
            rows.push_str(&format!("100644 {} {stage}\t{name}\n", hex::encode(oid)));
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
        let oid = oid_from(&git(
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
        heads.push_str(&format!("{}\n", hex::encode(oid)));
        selected.push(oid);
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
    let listed = String::from_utf8(git(&f.repo, &["rev-list", "--objects", "--all"], "")).unwrap();
    let all = listed
        .lines()
        .map(|s| oid_from(s.split_whitespace().next().unwrap().as_bytes()))
        .chain(selected)
        .chain(mixed.objects)
        .collect::<BTreeSet<_>>();
    let mut raw = records(&mixed.pack, &mixed.index, &mixed.id);
    for oid in all.iter().filter(|oid| !mixed.objects.contains(oid)) {
        let text = hex::encode(oid);
        let typ = git(&f.repo, &["cat-file", "-t", &text], "");
        let kind = match typ.as_slice() {
            b"blob\n" => Kind::Blob,
            b"commit\n" => Kind::Commit,
            b"tree\n" => Kind::Tree,
            _ => panic!("unexpected fixture type"),
        };
        let bytes = binary_git(&f.repo, &["cat-file", kind.name(), &text], b"");
        raw.push((*oid, direct(kind, &bytes)));
    }
    let (pack, index, id) = write_pack(&raw);
    let receiver = tempfile::tempdir().unwrap();
    git(receiver.path(), &["init", "-q", "--object-format=sha1"], "");
    binary_git(
        receiver.path(),
        &["index-pack", "--strict", "--stdin"],
        &pack,
    );
    let stem = format!("pack-{}", hex::encode(id));
    let dir = receiver.path().join(".git/objects/pack");
    assert_eq!(fs::read(dir.join(format!("{stem}.pack"))).unwrap(), pack);
    assert_eq!(fs::read(dir.join(format!("{stem}.idx"))).unwrap(), index);
    install(&f, &pack, &index, id);
    for oid in all {
        fs::remove_file(loose_path(&f, oid)).unwrap();
    }
    let witness = bound(&f);
    assert!(valid(&f, &witness));
    let value = canonical(&witness);
    assert_eq!(value["proof"]["format"], "dirc4");
    let origin = &value["proof"]["conflicts"];
    assert_eq!(origin["records"], 128);
    assert_eq!(origin["groups"], 64);
    assert_eq!(origin["blobs"], 128);
    assert_eq!(origin["heads"], 8);
    assert_eq!(origin["mode"], "multiMergeAuto");
    assert_eq!(origin["mixed"], true);
    assert_eq!(value.to_string().len(), 509);
    deny_old(&f, &witness);
}
