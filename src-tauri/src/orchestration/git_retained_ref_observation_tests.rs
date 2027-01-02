//! Exact, original REF-only location and private comparison helpers over
//! disposable Git, independent of the owner-IPC test and ticket guards.
use super::*;

#[test]
fn r3066_ref_original_scope_binds_private_comparison_and_redacts_every_object() {
    for forward in [false, true] {
        let generated = Generated::new(forward, false);
        let f = &generated.f;
        let witness = bound(f);
        let tree = hex::encode(f.tree);
        let files = pair_paths(f, generated.id);
        let originals = files.each_ref().map(|p| fs::read(p).unwrap());
        f.with_anchor(|anchor| {
            let probe = anchor.verify(&mut || true).unwrap();
            let original = probe
                .inspect_ref_origin(anchor, &witness, ARTIFACT, &tree, &mut || true)
                .unwrap();
            original.recheck(&probe).unwrap();
            let report = probe
                .verify_ref_conflicts(anchor, &witness, ARTIFACT, &tree, &mut || true)
                .unwrap();
            report.recheck(&probe).unwrap();
            assert_eq!(report.sample.tree.as_deref(), Some(tree.as_str()));
            assert_eq!(report.sample.omitted, 0);
            assert_eq!(report.details[0]["position"], 1);
            assert_eq!(report.details[0]["role"], "unmerged");
            assert_eq!(report.details[0]["ours"], "unchanged");
            for hidden in [
                "sample.txt",
                "fixture-row-",
                "pack-",
                &hex::encode(generated.extra),
            ] {
                assert!(!report.details.to_string().contains(hidden));
            }
            assert!(
                report
                    .recover_side(
                        &probe,
                        &witness,
                        "not-a-recovery-seal",
                        ConflictSide::Ours,
                        1,
                        &mut || true
                    )
                    .is_err()
            );
        });
        no_old_owner_routes(f, &witness);
        for (file, bytes) in files.iter().zip(originals) {
            assert_eq!(fs::read(file).unwrap(), bytes);
        }
    }
}

#[test]
fn r3067_ref_observation_denies_old_missing_wrong_publication_replacement_and_cancellation() {
    let g = Generated::new(true, false);
    let f = &g.f;
    let unpaired = before(f);
    let witness = bound(f);
    let tree = hex::encode(f.tree);
    f.with_anchor(|anchor| {
        let probe = anchor.verify(&mut || true).unwrap();
        assert!(
            probe
                .inspect_ref_origin(anchor, &unpaired, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            probe
                .verify_ref_conflicts(anchor, &unpaired, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        for (reference, tree) in [
            ("refs/taomni/artifacts/other/d", tree.as_str()),
            (ARTIFACT, "1111111111111111111111111111111111111111"),
        ] {
            assert!(
                probe
                    .inspect_ref_origin(anchor, &witness, reference, tree, &mut || true)
                    .is_err()
            );
            assert!(
                probe
                    .verify_ref_conflicts(anchor, &witness, reference, tree, &mut || true)
                    .is_err()
            );
        }
        let mut calls = 0;
        probe
            .verify_ref_conflicts(anchor, &witness, ARTIFACT, &tree, &mut || {
                calls += 1;
                true
            })
            .unwrap();
        for cut in [0, 1, calls / 2, calls - 1] {
            let mut count = 0;
            assert!(
                probe
                    .verify_ref_conflicts(anchor, &witness, ARTIFACT, &tree, &mut || {
                        count += 1;
                        count <= cut
                    })
                    .is_err()
            );
        }
        let original = probe
            .inspect_ref_origin(anchor, &witness, ARTIFACT, &tree, &mut || true)
            .unwrap();
        let [_, idx] = pair_paths(f, g.id);
        let raw = fs::read(&idx).unwrap();
        let old = f._dir.path().join("old-original-index");
        fs::rename(&idx, &old).unwrap();
        immutable(&idx, &raw);
        assert!(original.recheck(&probe).is_err());
        assert!(
            probe
                .verify_ref_conflicts(anchor, &witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
    });
    let loose = Fixture::new();
    let direct = Fixture::new();
    direct.make_pack();
    let ofs = Generated::new(false, true);
    for f in [&loose, &direct, &ofs.f] {
        let prior = bound(f);
        f.with_anchor(|anchor| {
            let probe = anchor.verify(&mut || true).unwrap();
            let tree = hex::encode(f.tree);
            assert!(
                probe
                    .inspect_ref_origin(anchor, &prior, ARTIFACT, &tree, &mut || true)
                    .is_err()
            );
            assert!(
                probe
                    .verify_ref_conflicts(anchor, &prior, ARTIFACT, &tree, &mut || true)
                    .is_err()
            );
        });
    }
}
