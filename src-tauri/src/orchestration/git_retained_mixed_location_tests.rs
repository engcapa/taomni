//! Real protected mixed pack/index in a disposable linked checkout. The
//! production helper never invokes Git or modifies a repository.
use super::*;
use crate::orchestration::git_branch_read::retained::staging::public::conflicts::{
    mixed_index::tests::RealMixed,
    ref_index::tests::{direct, git as binary_git, write_pack},
};
use mixed_location::MixedPacked;
use std::os::unix::fs::{PermissionsExt, symlink};

fn capture(
    f: &Fixture,
    selected: BTreeMap<tree::Oid, Kind>,
    check: &mut impl FnMut() -> bool,
) -> Result<MixedPacked> {
    f.with_anchor(|anchor| MixedPacked::capture(anchor, selected, check))
}
fn verify(f: &Fixture, proof: &MixedPacked, check: &mut impl FnMut() -> bool) -> Result<()> {
    f.with_anchor(|anchor| proof.verify(anchor, check))
}
fn recheck(f: &Fixture, proof: &MixedPacked) -> Result<()> {
    f.with_anchor(|anchor| proof.recheck(anchor, &mut || true))
}

fn loose_path(f: &Fixture, oid: tree::Oid) -> PathBuf {
    let text = hex::encode(oid);
    f.common().join("objects").join(&text[..2]).join(&text[2..])
}

fn immutable(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o444)).unwrap();
}

fn pair_paths(f: &Fixture, oid: tree::Oid) -> [PathBuf; 2] {
    let stem = format!("pack-{}", hex::encode(oid));
    ["pack", "idx"].map(|suffix| {
        f.common()
            .join("objects/pack")
            .join(format!("{stem}.{suffix}"))
    })
}
fn install(f: &Fixture, pack: &[u8], index: &[u8], id: tree::Oid) {
    let [p, i] = pair_paths(f, id);
    immutable(&p, pack);
    immutable(&i, index);
}
fn remove(f: &Fixture, id: tree::Oid) {
    for path in pair_paths(f, id) {
        fs::remove_file(path).unwrap();
    }
}

fn records(pack: &[u8], index: &[u8], id: &tree::Oid) -> Vec<(tree::Oid, Vec<u8>)> {
    let rows = packed_index::indexed_rows(pack, index, id, &mut || true).unwrap();
    rows.iter()
        .enumerate()
        .map(|(n, &(at, oid, crc))| {
            let end = rows.get(n + 1).map_or(pack.len() - 20, |v| v.0);
            let raw = pack[at..end].to_vec();
            assert_eq!(crc32fast::hash(&raw), crc);
            (oid, raw)
        })
        .collect()
}

struct LinkedMixed {
    f: Fixture,
    id: tree::Oid,
    objects: [tree::Oid; 5],
    records: Vec<(tree::Oid, Vec<u8>)>,
    loose: BTreeMap<tree::Oid, Vec<u8>>,
    previous: Objects,
    previous_index: IndexWitness,
}
impl LinkedMixed {
    fn new() -> Self {
        let m = RealMixed::new();
        let [a, b, c, d, e] = m.objects;
        // C and E are actual stage tips; B and D are the protected
        // unselected intermediate bases, not unrelated pack entries.
        let f = Fixture::contents([&m.bodies[0], &m.bodies[2], &m.bodies[4]]);
        assert_eq!(f.stages, BTreeSet::from([a, c, e]));
        for n in [1, 3] {
            assert_eq!(
                oid_from(&binary_git(
                    &f.repo,
                    &["hash-object", "-w", "--stdin"],
                    m.bodies[n].as_bytes()
                )),
                m.objects[n]
            );
        }
        let previous = f.objects().unwrap();
        let previous_index =
            IndexWitness::capture_for(&f.repo, &f.checkout, BRANCH, &mut || true, None)
                .unwrap()
                .0;
        let mut records = records(&m.pack, &m.index, &m.id);
        // Append actual complete linked checkout commit/tree graph after
        // all mixed frames; all original OFS distances remain unchanged.
        let listed =
            String::from_utf8(git(&f.repo, &["rev-list", "--objects", "--all"], "")).unwrap();
        let all = listed
            .lines()
            .map(|s| oid_from(s.split_whitespace().next().unwrap().as_bytes()))
            .chain([b, d])
            .collect::<BTreeSet<_>>();
        assert!(m.objects.iter().all(|oid| all.contains(oid)));
        for oid in all.iter().filter(|oid| !m.objects.contains(oid)) {
            let hex = hex::encode(oid);
            let k = git(&f.repo, &["cat-file", "-t", &hex], "");
            let kind = match k.as_slice() {
                b"commit\n" => Kind::Commit,
                b"tree\n" => Kind::Tree,
                _ => panic!("unexpected linked fixture object kind"),
            };
            let body = binary_git(&f.repo, &["cat-file", kind.name(), &hex], b"");
            records.push((*oid, direct(kind, &body)));
        }
        let (pack, index, id) = write_pack(&records);
        let receiver = tempfile::tempdir().unwrap();
        git(receiver.path(), &["init", "-q", "--object-format=sha1"], "");
        // Empty strict receiver: Git must actually reconstruct both
        // mixed directions with no loose/external object or thin fix.
        binary_git(
            receiver.path(),
            &["index-pack", "--strict", "--stdin"],
            &pack,
        );
        let stem = format!("pack-{}", hex::encode(id));
        let dir = receiver.path().join(".git/objects/pack");
        assert_eq!(fs::read(dir.join(format!("{stem}.pack"))).unwrap(), pack);
        let actual = fs::read(dir.join(format!("{stem}.idx"))).unwrap();
        assert_eq!(actual, index);
        for (n, oid) in m.objects.iter().enumerate() {
            assert_eq!(
                binary_git(
                    receiver.path(),
                    &["cat-file", "blob", &hex::encode(oid)],
                    b""
                ),
                m.bodies[n].as_bytes()
            );
        }
        install(&f, &pack, &actual, id);
        let loose = all
            .into_iter()
            .map(|oid| {
                let path = loose_path(&f, oid);
                let bytes = fs::read(&path).unwrap();
                fs::remove_file(path).unwrap(); // fixture only
                (oid, bytes)
            })
            .collect();
        Self {
            f,
            id,
            objects: m.objects,
            records,
            loose,
            previous,
            previous_index,
        }
    }
    fn capture(&self) -> Result<MixedPacked> {
        capture(&self.f, self.f.kind.clone(), &mut || true)
    }
    fn pure(&self, mode: &str) -> (Vec<u8>, Vec<u8>, tree::Oid) {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("pack");
        let input = self
            .loose
            .keys()
            .map(|oid| format!("{}\n", hex::encode(oid)))
            .collect::<String>();
        let mut args = vec![
            "pack-objects",
            "--window=16",
            "--depth=4",
            "--no-reuse-delta",
            "--no-reuse-object",
        ];
        match mode {
            "direct" => args.extend(["--window=0", "--depth=0"]),
            "ofs" => args.push("--delta-base-offset"),
            "ref" => args.push("--no-delta-base-offset"),
            _ => panic!("invalid fixture mode"),
        }
        args.push(dest.to_str().unwrap());
        let id = oid_from(&git(&self.f.repo, &args, &input));
        let stem = tmp.path().join(format!("pack-{}", hex::encode(id)));
        (
            fs::read(stem.with_extension("pack")).unwrap(),
            fs::read(stem.with_extension("idx")).unwrap(),
            id,
        )
    }
}

#[test]
fn r3086_mixed_original_real_git_linked_conflict_and_complete_unselected_closure_legacy_denied() {
    let n = LinkedMixed::new();
    let [a, b, c, d, e] = n.objects;
    let probe = n.f.probe();
    let original = n.capture().unwrap();
    let mut expected = n.f.kind.clone();
    assert!(expected.insert(b, Kind::Blob).is_none());
    assert!(expected.insert(d, Kind::Blob).is_none());
    assert_eq!(original.test_members(), &expected);
    for selected in [a, c, e] {
        assert_eq!(original.test_members()[&selected], Kind::Blob);
    }
    let mark = original.fingerprint().unwrap();
    assert_eq!(mark, n.capture().unwrap().fingerprint().unwrap());
    assert_ne!(mark, n.previous.fingerprint().unwrap());
    assert!(n.previous.verify(&probe, &mut || true).is_err());
    assert!(n.previous_index.conflicted() && !n.previous_index.packed_conflicts());
    recheck(&n.f, &original).unwrap();
    verify(&n.f, &original, &mut || true).unwrap();

    let files = pair_paths(&n.f, n.id);
    let index = n.f.common().join("worktrees/checkout/index");
    let work = n.f.checkout.join("sample.txt");
    let paths = [&files[0], &files[1], &index, &work];
    let before = paths.map(|p| fs::read(p).unwrap());
    // No upgrade through existing/legacy or REF-only object readers.
    // Only a new original staging boundary may now classify mixed.
    assert!(n.f.objects().is_err());
    assert!(
        Objects::capture_ref(
            &probe,
            &n.f.stages,
            &n.f.commits,
            Some(n.f.tree),
            &mut || true
        )
        .is_err()
    );
    let (fresh, _) =
        IndexWitness::capture_for(&n.f.repo, &n.f.checkout, BRANCH, &mut || true, None).unwrap();
    assert!(
        fresh.mixed_conflicts()
            && fresh.packed_conflicts()
            && !fresh.ofs_conflicts()
            && !fresh.ref_conflicts()
    );
    assert!(!fresh.mixed_receipt_ready());
    assert!(capture(&n.f, BTreeMap::from([(b, Kind::Blob)]), &mut || true).is_err());
    assert!(capture(&n.f, BTreeMap::from([(d, Kind::Blob)]), &mut || true).is_err());
    assert!(capture(&n.f, BTreeMap::from([(c, Kind::Tree)]), &mut || true).is_err());
    verify(&n.f, &original, &mut || true).unwrap();
    for (path, data) in paths.into_iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), data);
    }
}

#[test]
fn r3087_mixed_original_immutable_pair_and_directory_replacements_are_not_original_proof() {
    let n = LinkedMixed::new();
    let mut original = n.capture().unwrap();
    for path in pair_paths(&n.f, n.id) {
        let bytes = fs::read(&path).unwrap();
        let outside = n.f._dir.path().join("outside-file");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(n.capture().is_err());
        assert!(recheck(&n.f, &original).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        fs::hard_link(&path, &outside).unwrap();
        assert!(n.capture().is_err());
        fs::remove_file(&outside).unwrap();
        fs::rename(&path, &outside).unwrap();
        symlink(&outside, &path).unwrap();
        assert!(n.capture().is_err());
        assert!(verify(&n.f, &original, &mut || true).is_err());
        fs::remove_file(&path).unwrap();
        immutable(&path, &bytes);
        fs::remove_file(&outside).unwrap();
        let replacement = n.capture().unwrap();
        assert_ne!(
            original.fingerprint().unwrap(),
            replacement.fingerprint().unwrap()
        );
        assert!(verify(&n.f, &original, &mut || true).is_err());
        verify(&n.f, &replacement, &mut || true).unwrap();
        original = replacement;
    }
    // Replace individual protected directories with same-byte children.
    // A new verified observation can capture new identity, never old.
    for dir in [
        n.f.common().join("objects/pack"),
        n.f.common().join("objects/info"),
        n.f.common().join("objects"),
        n.f.common(),
        n.f.repo.clone(),
        n.f.checkout.clone(),
    ] {
        let outside = n.f._dir.path().join("outside-dir");
        n.f.with_anchor(|anchor| {
            fs::rename(&dir, &outside).unwrap();
            // In the repository-ancestor case the old Probe's common
            // descriptor still names the original inode; it is NOT
            // evidence that the registered original path is current.
            assert!(original.verify(anchor, &mut || true).is_err());
            symlink(&outside, &dir).unwrap();
            assert!(original.verify(anchor, &mut || true).is_err());
            fs::remove_file(&dir).unwrap();
            fs::create_dir(&dir).unwrap();
            for entry in fs::read_dir(&outside).unwrap() {
                let e = entry.unwrap();
                fs::rename(e.path(), dir.join(e.file_name())).unwrap();
            }
            fs::remove_dir(&outside).unwrap();
            assert!(original.verify(anchor, &mut || true).is_err());
        });
        let current = n.capture().unwrap();
        assert_ne!(
            original.fingerprint().unwrap(),
            current.fingerprint().unwrap()
        );
        assert!(verify(&n.f, &original, &mut || true).is_err());
        verify(&n.f, &current, &mut || true).unwrap();
        original = current;
    }
    let parent = n.f.checkout.parent().unwrap();
    let outside = parent.with_extension("moved-parent");
    assert!(!outside.exists());
    n.f.with_anchor(|anchor| {
        fs::rename(parent, &outside).unwrap();
        assert!(original.verify(anchor, &mut || true).is_err());
        fs::create_dir(parent).unwrap();
        for entry in fs::read_dir(&outside).unwrap() {
            let e = entry.unwrap();
            fs::rename(e.path(), parent.join(e.file_name())).unwrap();
        }
        fs::remove_dir(&outside).unwrap();
        assert!(original.verify(anchor, &mut || true).is_err());
    });
    let current = n.capture().unwrap();
    assert_ne!(
        original.fingerprint().unwrap(),
        current.fingerprint().unwrap()
    );
    assert!(verify(&n.f, &original, &mut || true).is_err());
    verify(&n.f, &current, &mut || true).unwrap();
}

#[test]
fn r3088_mixed_original_every_selected_root_and_both_unselected_base_locations_require_absence() {
    let n = LinkedMixed::new();
    let mut original = n.capture().unwrap();
    for oid in n.objects {
        let path = loose_path(&n.f, oid);
        let lock = path.with_extension("lock");
        fs::write(&lock, b"pending").unwrap();
        assert!(n.capture().is_err());
        assert!(recheck(&n.f, &original).is_err());
        fs::remove_file(lock).unwrap();
        let alias = path.with_file_name(format!(
            "{}.LOCK",
            path.file_name().unwrap().to_str().unwrap().to_uppercase()
        ));
        fs::write(&alias, b"pending").unwrap();
        assert!(n.capture().is_err());
        fs::remove_file(alias).unwrap();
        let alias = path.with_file_name(path.file_name().unwrap().to_str().unwrap().to_uppercase());
        immutable(&alias, &n.loose[&oid]);
        assert!(n.capture().is_err());
        fs::remove_file(alias).unwrap();
        symlink(n.f._dir.path().join("missing-loose-object"), &path).unwrap();
        assert!(n.capture().is_err());
        fs::remove_file(&path).unwrap();
        immutable(&path, &n.loose[&oid]);
        assert!(n.capture().is_err());
        assert!(verify(&n.f, &original, &mut || true).is_err());
        fs::remove_file(&path).unwrap();
        original = n.capture().unwrap();
        verify(&n.f, &original, &mut || true).unwrap();
    }
    for oid in [n.objects[1], n.objects[3]] {
        let path = loose_path(&n.f, oid);
        let fan = path.parent().unwrap();
        let old = n.f._dir.path().join("outside-fan");
        fs::rename(fan, &old).unwrap();
        fs::create_dir(fan).unwrap();
        for entry in fs::read_dir(&old).unwrap() {
            let e = entry.unwrap();
            fs::rename(e.path(), fan.join(e.file_name())).unwrap();
        }
        fs::remove_dir(old).unwrap();
        let current = n.capture().unwrap();
        assert_ne!(
            original.fingerprint().unwrap(),
            current.fingerprint().unwrap()
        );
        assert!(verify(&n.f, &original, &mut || true).is_err());
        verify(&n.f, &current, &mut || true).unwrap();
        original = current;
    }
}

#[test]
fn r3089_mixed_original_alternates_promisor_extra_pair_thin_and_pure_modes_fail_closed() {
    let n = LinkedMixed::new();
    for name in [
        "alternates",
        "http-alternates",
        "alternates.lock",
        "http-alternates.lock",
        "HTTP-ALTERNATES.LOCK",
    ] {
        let path = n.f.common().join("objects/info").join(name);
        let prior = n.capture().unwrap();
        fs::write(&path, b"fixture-only\n").unwrap();
        assert!(n.capture().is_err(), "{name}");
        assert!(verify(&n.f, &prior, &mut || true).is_err());
        fs::remove_file(path).unwrap();
    }
    let stem = format!("pack-{}", hex::encode(n.id));
    for name in [
        format!("{stem}.promisor"),
        format!("{stem}.keep"),
        format!("{stem}.rev"),
        format!("{stem}.idx.lock"),
        "multi-pack-index".into(),
        format!("{}.idx", stem.to_uppercase()),
    ] {
        let path = n.f.common().join("objects/pack").join(name);
        let prior = n.capture().unwrap();
        fs::write(&path, b"fixture-only").unwrap();
        assert!(n.capture().is_err());
        assert!(recheck(&n.f, &prior).is_err());
        fs::remove_file(path).unwrap();
    }
    let pure = ["direct", "ofs", "ref"].map(|mode| n.pure(mode));
    // A second independently valid Git pair never fulfills an earlier
    // original proof or supplies a dependency.
    let (pack, index, id) = &pure[0];
    install(&n.f, pack, index, *id);
    assert!(n.capture().is_err());
    remove(&n.f, *id);
    remove(&n.f, n.id);
    for (i, (pack, index, id)) in pure.iter().enumerate() {
        install(&n.f, pack, index, *id);
        match i {
            0 => assert!(packed_index::Catalog::parse(pack, index, id, &mut || true).is_ok()),
            1 => assert!(ofs_index::Catalog::parse(pack, index, id, &mut || true).is_ok()),
            2 => assert!(ref_index::Catalog::parse(pack, index, id, &mut || true).is_ok()),
            _ => unreachable!(),
        }
        assert!(n.capture().is_err());
        remove(&n.f, *id);
    }
    // Preserve physical offsets while substituting an absent REF base
    // OID in the first selected record. No external lookup can repair it.
    let mut thin = n.records.clone();
    let leaf = n.objects[2];
    let target = thin.iter_mut().find(|r| r.0 == leaf).unwrap();
    let outside = oid_from(&git(
        &n.f.repo,
        &["hash-object", "-w", "--stdin"],
        "outside base\n",
    ));
    let (_, header) = packed_index::record_size(&target.1).unwrap();
    assert_eq!((target.1[0] >> 4) & 7, 7);
    target.1[header..header + 20].copy_from_slice(&outside);
    let (pack, index, id) = write_pack(&thin);
    install(&n.f, &pack, &index, id);
    assert!(n.capture().is_err());
    fs::remove_file(loose_path(&n.f, outside)).unwrap();
    let (base, bi, bid) = write_pack(&[(outside, direct(Kind::Blob, b"outside base\n"))]);
    install(&n.f, &base, &bi, bid);
    assert!(n.capture().is_err());
    remove(&n.f, bid);
    remove(&n.f, id);
    let loose = Fixture::new();
    assert!(capture(&loose, loose.kind.clone(), &mut || true).is_err());
}

#[test]
fn r3090_mixed_original_capture_and_verify_cancel_or_detect_live_source_drift_and_false_typed_index()
 {
    let n = LinkedMixed::new();
    let mut calls = 0;
    let original = capture(&n.f, n.f.kind.clone(), &mut || {
        calls += 1;
        true
    })
    .unwrap();
    assert!(calls > 10);
    for cut in [0, 1, calls / 2, calls - 1] {
        let mut count = 0;
        assert!(matches!(
            capture(&n.f, n.f.kind.clone(), &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut verify_calls = 0;
    verify(&n.f, &original, &mut || {
        verify_calls += 1;
        true
    })
    .unwrap();
    for cut in [0, 1, verify_calls / 2, verify_calls - 1] {
        let mut count = 0;
        assert!(matches!(
            verify(&n.f, &original, &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let lock = loose_path(&n.f, n.objects[1]).with_extension("lock");
    let mut count = 0;
    assert!(
        capture(&n.f, n.f.kind.clone(), &mut || {
            count += 1;
            if count == calls {
                fs::write(&lock, b"pending").unwrap();
            }
            true
        })
        .is_err()
    );
    assert!(lock.exists());
    fs::remove_file(&lock).unwrap();
    let original = n.capture().unwrap();
    let lock = loose_path(&n.f, n.objects[3]).with_extension("lock");
    let mut count = 0;
    assert!(
        verify(&n.f, &original, &mut || {
            count += 1;
            if count == verify_calls {
                fs::write(&lock, b"pending").unwrap();
            }
            true
        })
        .is_err()
    );
    assert!(lock.exists());
    fs::remove_file(&lock).unwrap();
    let original = n.capture().unwrap();
    // At the final verified-boundary callback (after private decode),
    // moving only the repo ancestor must not let a detached common
    // descriptor release success at the old registered path.
    let outside = n.f._dir.path().join("detached-repo");
    n.f.with_anchor(|anchor| {
        let mut count = 0;
        assert!(
            original
                .verify(anchor, &mut || {
                    count += 1;
                    if count == verify_calls {
                        fs::rename(&n.f.repo, &outside).unwrap();
                    }
                    true
                })
                .is_err()
        );
    });
    assert!(outside.exists());
    fs::rename(&outside, &n.f.repo).unwrap();
    assert!(verify(&n.f, &original, &mut || true).is_err());
    let original = n.capture().unwrap();
    let [_, idx] = pair_paths(&n.f, n.id);
    let mut bytes = fs::read(&idx).unwrap();
    bytes[8] ^= 1;
    fs::remove_file(&idx).unwrap();
    immutable(&idx, &bytes);
    assert!(n.capture().is_err());
    assert!(verify(&n.f, &original, &mut || true).is_err());
    remove(&n.f, n.id);

    // Original graph/location capture is NOT a typed body proof. A
    // resealed false leaf index cannot pass bounded private decode.
    let mut forged = n.records.clone();
    let fake = [0xfe; 20];
    forged.iter_mut().find(|v| v.0 == n.objects[2]).unwrap().0 = fake;
    let (pack, index, id) = write_pack(&forged);
    install(&n.f, &pack, &index, id);
    let mut selected = n.f.kind.clone();
    selected.remove(&n.objects[2]);
    selected.insert(fake, Kind::Blob);
    let location = capture(&n.f, selected, &mut || true).unwrap();
    assert!(verify(&n.f, &location, &mut || true).is_err());
    assert!(verify(&n.f, &original, &mut || true).is_err());
    let over = (0..=256u16)
        .map(|n| {
            let mut id = [0u8; 20];
            id[..2].copy_from_slice(&n.to_be_bytes());
            (id, Kind::Blob)
        })
        .collect();
    assert!(matches!(
        capture(&n.f, over, &mut || true),
        Err(Issue::Limit)
    ));
}

#[path = "git_retained_mixed_publication_tests.rs"]
mod publication;
