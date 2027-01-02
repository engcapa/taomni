//! Real Git worktree/unmerged-index OFS location and two-publication
//! witness regressions. All mutation belongs only to disposable fixtures.
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

struct OfsFixture {
    fixture: Fixture,
    extra: tree::Oid,
}
impl OfsFixture {
    fn new() -> Self {
        let base = (0..1000).map(|i| format!(
            "fixture-row-{i:04}: same repetitive retained object material same repetitive payload\n"
        )).collect::<String>();
        let theirs = base.replace("fixture-row-0111", "fixture-VAR-0111");
        let ours = base.replace("fixture-row-0222", "fixture-VAR-0222");
        let fixture = Fixture::contents([&base, &theirs, &ours]);
        let extra = oid_from(&git(
            &fixture.repo,
            &["hash-object", "-w", "--stdin"],
            &(base + &"extra original unselected base material\n".repeat(40)),
        ));
        assert!(!fixture.kind.contains_key(&extra));
        Self { fixture, extra }
    }
    fn loose_path(&self, id: tree::Oid) -> PathBuf {
        let encoded = hex::encode(id);
        self.fixture
            .common()
            .join("objects")
            .join(&encoded[..2])
            .join(&encoded[2..])
    }
    fn pack_dir(&self) -> PathBuf {
        self.fixture.common().join("objects/pack")
    }
    fn make_ofs(&self) -> (String, Vec<(PathBuf, Vec<u8>)>) {
        let ids = self
            .fixture
            .kind
            .keys()
            .copied()
            .chain([self.extra])
            .collect::<Vec<_>>();
        let prefix = self.pack_dir().join("pack");
        let list = ids
            .iter()
            .map(|v| format!("{}\n", hex::encode(v)))
            .collect::<String>();
        let id = oid_from(&git(
            &self.fixture.repo,
            &[
                "pack-objects",
                "--window=16",
                "--depth=4",
                "--delta-base-offset",
                "--no-reuse-delta",
                "--no-reuse-object",
                prefix.to_str().unwrap(),
            ],
            &list,
        ));
        let mut copied = Vec::new();
        for oid in ids {
            let path = self.loose_path(oid);
            copied.push((path.clone(), fs::read(&path).unwrap()));
            fs::remove_file(path).unwrap();
        }
        (format!("pack-{}", hex::encode(id)), copied)
    }
    fn capture(&self, publication: Option<(&str, &str)>) -> (IndexWitness, Option<String>) {
        IndexWitness::capture_for(
            &self.fixture.repo,
            &self.fixture.checkout,
            BRANCH,
            &mut || true,
            publication,
        )
        .unwrap()
    }
    fn publish(&self) -> (IndexWitness, Option<String>) {
        let tree = hex::encode(self.fixture.tree);
        git(&self.fixture.repo, &["update-ref", ARTIFACT, &tree, ""], "");
        self.capture(Some((ARTIFACT, &tree)))
    }
}

#[test]
fn r3001_original_ofs_location_pairs_exact_publication_and_private_redacted_readback() {
    let f = OfsFixture::new();
    let (old_loose, _) = f.capture(None);
    assert!(!old_loose.packed_conflicts());
    let (name, _) = f.make_ofs();
    let original = f.fixture.objects().unwrap();
    assert!(original.packed() && original.ofs());
    original.verify(&f.fixture.probe(), &mut || true).unwrap();
    let (mut witness, _) = f.capture(None);
    assert!(witness.packed_conflicts() && witness.ofs_conflicts());
    let json = serde_json::to_value(&witness).unwrap();
    assert_eq!(json["conflicts"]["packed"], true);
    assert_eq!(json["conflicts"]["ofs"], true);
    assert_eq!(witness.conflict_scope().unwrap()["storage"], "packedOfs");
    let (after, seal) = f.publish();
    assert!(witness.pair(&after, seal.clone()));
    let durable =
        serde_json::to_vec(&serde_json::json!({"proof":witness,"seal":"a".repeat(64)})).unwrap();
    assert!(durable.len() <= 512, "{}", durable.len());
    let witness: IndexWitness =
        serde_json::from_value(serde_json::to_value(&witness).unwrap()).unwrap();
    assert!(witness.conflict_slot(ConflictSide::Ours).is_none());
    let tree = hex::encode(f.fixture.tree);
    let index = f.fixture.common().join("worktrees/checkout/index");
    let file = f.fixture.checkout.join("sample.txt");
    let pack = f.pack_dir().join(format!("{name}.pack"));
    let idx = f.pack_dir().join(format!("{name}.idx"));
    let paths = [index, file, pack, idx];
    let contents = paths
        .iter()
        .map(|p| fs::read(p).unwrap())
        .collect::<Vec<_>>();
    f.fixture.with_anchor(|a| {
        let probe = a.verify(&mut || true).unwrap();
        assert!(witness.valid(a).unwrap());
        let inspected = probe
            .inspect_ofs_origin(a, &witness, ARTIFACT, &tree, &mut || true)
            .unwrap();
        inspected.recheck(&probe).unwrap();
        assert!(
            probe
                .verify_conflicts(a, &witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            probe
                .verify_packed_conflicts(a, &witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        let measured = probe
            .verify_ofs_conflicts(a, &witness, ARTIFACT, &tree, &mut || true)
            .unwrap();
        assert_eq!(measured.sample.tree.as_deref(), Some(tree.as_str()));
        assert_eq!(measured.sample.omitted, 0);
        assert_eq!(measured.details[0]["role"], "unmerged");
        assert_eq!(measured.details[0]["ours"], "unchanged");
        measured.recheck(&probe).unwrap();
        assert!(
            measured
                .recover_side(
                    &probe,
                    &witness,
                    seal.as_deref().unwrap(),
                    ConflictSide::Ours,
                    1,
                    &mut || true
                )
                .is_err()
        );
    });
    for (p, expected) in paths.iter().zip(contents) {
        assert_eq!(fs::read(p).unwrap(), expected);
    }
    let mut old_loose = old_loose;
    assert!(!old_loose.pair(&after, seal));
}

#[test]
fn r3002_ofs_original_descriptor_cannot_be_replaced_even_by_same_bytes_or_aliases() {
    let f = OfsFixture::new();
    let (name, _) = f.make_ofs();
    let mut current = f.fixture.objects().unwrap();
    let (mut original, _) = f.capture(None);
    let (after, seal) = f.publish();
    assert!(original.pair(&after, seal));
    let tree = hex::encode(f.fixture.tree);
    for suffix in ["pack", "idx"] {
        let path = f.pack_dir().join(format!("{name}.{suffix}"));
        let bytes = fs::read(&path).unwrap();
        let outside = f.fixture._dir.path().join("outside");
        fs::hard_link(&path, &outside).unwrap();
        assert!(f.fixture.objects().is_err());
        fs::remove_file(&outside).unwrap();
        fs::rename(&path, &outside).unwrap();
        symlink(&outside, &path).unwrap();
        assert!(f.fixture.objects().is_err());
        fs::remove_file(&path).unwrap();
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        fs::remove_file(&outside).unwrap();
        assert!(current.verify(&f.fixture.probe(), &mut || true).is_err());
        f.fixture.with_anchor(|a| {
            let p = a.verify(&mut || true).unwrap();
            assert!(
                p.inspect_ofs_origin(a, &original, ARTIFACT, &tree, &mut || true)
                    .is_err()
            );
            assert!(
                p.verify_ofs_conflicts(a, &original, ARTIFACT, &tree, &mut || true)
                    .is_err()
            );
        });
        let replacement = f.fixture.objects().unwrap();
        assert!(replacement.ofs());
        assert_ne!(
            current.fingerprint().unwrap(),
            replacement.fingerprint().unwrap()
        );
        replacement
            .verify(&f.fixture.probe(), &mut || true)
            .unwrap();
        current = replacement;
    }
    for extra in [
        format!("{name}.promisor"),
        format!("{name}.rev"),
        format!("{name}.keep"),
        "multi-pack-index".into(),
        format!("{}.idx", name.to_uppercase()),
    ] {
        let p = f.pack_dir().join(extra);
        fs::write(&p, b"fixture").unwrap();
        assert!(f.fixture.objects().is_err());
        fs::remove_file(&p).unwrap();
    }
    let p = f.fixture.common().join("objects/info/alternates");
    fs::write(&p, b"/missing-fixture-only\n").unwrap();
    assert!(f.fixture.objects().is_err());
}

#[test]
fn r3003_ofs_closure_requires_absence_of_even_an_unselected_base_and_pending_loose_lock() {
    let f = OfsFixture::new();
    let (_, copies) = f.make_ofs();
    let witness = f.fixture.objects().unwrap();
    let Storage::PackedOfs(location) = &witness.storage else {
        panic!("expected OFS")
    };
    assert!(
        location.test_members().contains_key(&f.extra),
        "real Git must use the extra unselected base"
    );
    let loose = f.loose_path(f.extra);
    assert!(!loose.exists());
    let bytes = &copies.iter().find(|v| v.0 == loose).unwrap().1;
    let lock = loose.with_extension("lock");
    fs::write(&lock, b"pending").unwrap();
    assert!(f.fixture.objects().is_err());
    assert!(witness.recheck(&f.fixture.probe()).is_err());
    fs::remove_file(&lock).unwrap();
    fs::write(&loose, bytes).unwrap();
    fs::set_permissions(&loose, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(f.fixture.objects().is_err());
    assert!(witness.verify(&f.fixture.probe(), &mut || true).is_err());
    fs::remove_file(&loose).unwrap();
    let fresh = f.fixture.objects().unwrap();
    fresh.verify(&f.fixture.probe(), &mut || true).unwrap();
    // Replacing the empty-of-required-object fanout with its same
    // contents does not preserve the original absence descriptor.
    let folder = loose.parent().unwrap();
    let outside = f.fixture._dir.path().join("old-fanout");
    fs::rename(folder, &outside).unwrap();
    fs::create_dir(folder).unwrap();
    fs::set_permissions(folder, fs::metadata(&outside).unwrap().permissions()).unwrap();
    for entry in fs::read_dir(&outside).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
    }
    let replacement = f.fixture.objects().unwrap();
    assert_ne!(
        fresh.fingerprint().unwrap(),
        replacement.fingerprint().unwrap()
    );
    assert!(fresh.verify(&f.fixture.probe(), &mut || true).is_err());
    replacement
        .verify(&f.fixture.probe(), &mut || true)
        .unwrap();
    let selected = &copies.iter().find(|v| v.0 != loose).unwrap();
    fs::write(&selected.0, &selected.1).unwrap();
    fs::set_permissions(&selected.0, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(f.fixture.objects().is_err());
}

#[test]
fn r3004_direct_and_loose_origins_stay_byte_compatible_and_cannot_be_reinterpreted() {
    let f = OfsFixture::new();
    let (name, copies) = f.fixture.make_pack();
    let (mut before, _) = f.capture(None);
    assert!(before.packed_conflicts() && !before.ofs_conflicts());
    let (direct_after, seal) = f.publish();
    assert!(before.pair(&direct_after, seal));
    let value = serde_json::to_value(&before).unwrap();
    assert!(value["conflicts"].get("ofs").is_none());
    let roundtrip: IndexWitness = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(roundtrip).unwrap(), value);
    for suffix in ["pack", "idx"] {
        fs::remove_file(f.pack_dir().join(format!("{name}.{suffix}"))).unwrap();
    }
    for (path, bytes) in copies {
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o444)).unwrap();
    }
    f.make_ofs();
    let tree = hex::encode(f.fixture.tree);
    let (mut ofs, _) = f.capture(None);
    let (after, seal) = f.capture(Some((ARTIFACT, &tree)));
    assert!(ofs.pair(&after, seal));
    let mut forged = serde_json::to_value(&ofs).unwrap();
    forged["conflicts"]["packed"] = false.into();
    let forged: IndexWitness = serde_json::from_value(forged).unwrap();
    f.fixture.with_anchor(|a| {
        let p = a.verify(&mut || true).unwrap();
        assert!(!forged.valid(a).unwrap());
        assert!(
            p.verify_ofs_conflicts(a, &before, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.verify_packed_conflicts(a, &before, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        assert!(
            p.verify_packed_conflicts(a, &ofs, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        let mut downgrade = serde_json::to_value(&ofs).unwrap();
        downgrade["conflicts"]
            .as_object_mut()
            .unwrap()
            .remove("ofs");
        let downgrade: IndexWitness = serde_json::from_value(downgrade).unwrap();
        assert!(
            p.verify_packed_conflicts(a, &downgrade, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
    });
}

#[test]
fn r3005_ofs_location_cancellation_and_index_checksum_do_not_yield_partial_witness() {
    let f = OfsFixture::new();
    let (name, _) = f.make_ofs();
    let probe = f.fixture.probe();
    let original = f.fixture.objects().unwrap();
    let mut calls = 0;
    original
        .verify(&probe, &mut || {
            calls += 1;
            true
        })
        .unwrap();
    assert!(calls > 10);
    for cut in [0, 1, calls / 2, calls - 1] {
        let mut count = 0;
        assert!(matches!(
            original.verify(&probe, &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut calls = 0;
    assert!(matches!(
        Objects::capture(
            &probe,
            &f.fixture.stages,
            &f.fixture.commits,
            Some(f.fixture.tree),
            &mut || {
                calls += 1;
                calls <= 8
            }
        ),
        Err(Issue::Interrupted)
    ));
    let idx = f.pack_dir().join(format!("{name}.idx"));
    let mut bytes = fs::read(&idx).unwrap();
    bytes[8] ^= 1;
    fs::remove_file(&idx).unwrap();
    fs::write(&idx, bytes).unwrap();
    fs::set_permissions(&idx, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(f.fixture.objects().is_err());
    assert!(original.verify(&f.fixture.probe(), &mut || true).is_err());
}
