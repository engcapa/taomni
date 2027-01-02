//! Real linked disposable Git checkouts and same-pack REF location
//! witnesses only. No product route, authority or checkout mutation.
use super::*;
use crate::orchestration::git_branch_read::retained::staging::public::conflicts::ref_index::tests::{
    delta, direct, literal, write_pack,
};
use ref_location::RefPacked;
use sha1::Sha1;
use std::os::unix::fs::{PermissionsExt, symlink};

fn loose_path(f: &Fixture, id: tree::Oid) -> PathBuf {
    let text = hex::encode(id);
    f.common().join("objects").join(&text[..2]).join(&text[2..])
}
fn pack_dir(f: &Fixture) -> PathBuf {
    f.common().join("objects/pack")
}
fn pair_paths(f: &Fixture, id: tree::Oid) -> [PathBuf; 2] {
    let stem = format!("pack-{}", hex::encode(id));
    ["pack", "idx"].map(|suffix| pack_dir(f).join(format!("{stem}.{suffix}")))
}
fn immutable(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o444)).unwrap();
}
fn remove_loose(
    f: &Fixture,
    objects: impl IntoIterator<Item = tree::Oid>,
) -> BTreeMap<tree::Oid, Vec<u8>> {
    objects
        .into_iter()
        .map(|id| {
            let path = loose_path(f, id);
            let data = fs::read(&path).unwrap();
            fs::remove_file(path).unwrap();
            (id, data)
        })
        .collect()
}
fn put_object(f: &Fixture, text: &str) -> tree::Oid {
    oid_from(&git(&f.repo, &["hash-object", "-w", "--stdin"], text))
}
fn install_pair(f: &Fixture, pack: &[u8], index: &[u8], id: tree::Oid) {
    let [p, i] = pair_paths(f, id);
    immutable(&p, pack);
    immutable(&i, index);
}
fn remove_pair(f: &Fixture, id: tree::Oid) {
    for path in pair_paths(f, id) {
        fs::remove_file(path).unwrap();
    }
}
fn capture(f: &Fixture, selected: &BTreeMap<tree::Oid, Kind>) -> Result<RefPacked> {
    RefPacked::capture(&f.probe(), selected.clone(), &mut || true)
}

// Independently verify packed bytes using actual Git, in a completely
// empty repo. No --fix-thin, external base, alternate or original loose
// object allowed. The original receiver's actual index becomes evidence.
fn strict_index(pack: &[u8], id: tree::Oid, objects: &[tree::Oid]) -> Vec<u8> {
    let receiver = tempfile::tempdir().unwrap();
    git(receiver.path(), &["init", "-q", "--object-format=sha1"], "");
    let stem = format!("pack-{}", hex::encode(id));
    let p = receiver
        .path()
        .join(".git/objects/pack")
        .join(format!("{stem}.pack"));
    fs::write(&p, pack).unwrap();
    let written = oid_from(&git(
        receiver.path(),
        &["index-pack", "--strict", p.to_str().unwrap()],
        "",
    ));
    assert_eq!(written, id);
    for id in objects {
        // With no loose files, the receiver must reconstruct from this pair.
        git(receiver.path(), &["cat-file", "-e", &hex::encode(id)], "");
    }
    fs::read(p.with_extension("idx")).unwrap()
}

struct Generated {
    f: Fixture,
    extra: tree::Oid,
    previous_loose: Objects,
    previous_index: IndexWitness,
    id: tree::Oid,
}
impl Generated {
    fn new(forward: bool, ofs: bool) -> Self {
        let base = (0..1000).map(|i| format!(
            "fixture-row-{i:04}: same repetitive retained object material same repetitive payload\n"
        )).collect::<String>();
        let theirs = base.replace("fixture-row-0111", "fixture-VAR-0111");
        let ours = base.replace("fixture-row-0222", "fixture-VAR-0222");
        let f = Fixture::contents([&base, &theirs, &ours]);
        let extra = put_object(
            &f,
            &(base + &"additional unselected base material\n".repeat(40)),
        );
        assert!(!f.kind.contains_key(&extra));
        let previous_loose = f.objects().unwrap();
        let previous_index =
            IndexWitness::capture_for(&f.repo, &f.checkout, BRANCH, &mut || true, None)
                .unwrap()
                .0;
        // Include the full reachable commit/tree graph as well as the
        // extra unselected root so the empty Git receiver can use --strict.
        let listed =
            String::from_utf8(git(&f.repo, &["rev-list", "--objects", "--all"], "")).unwrap();
        let objects = listed
            .lines()
            .map(|v| oid_from(v.split_whitespace().next().unwrap().as_bytes()))
            .chain([extra])
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let list = objects
            .iter()
            .map(|v| format!("{}\n", hex::encode(v)))
            .collect::<String>();
        let prefix = pack_dir(&f).join("pack");
        let id = oid_from(&git(
            &f.repo,
            &[
                "pack-objects",
                "--window=16",
                "--depth=4",
                if ofs {
                    "--delta-base-offset"
                } else {
                    "--no-delta-base-offset"
                },
                "--no-reuse-delta",
                "--no-reuse-object",
                prefix.to_str().unwrap(),
            ],
            &list,
        ));
        if forward {
            assert!(!ofs);
            let [p, i] = pair_paths(&f, id);
            let original = fs::read(p).unwrap();
            let index = fs::read(i).unwrap();
            let rows = packed_index::indexed_rows(&original, &index, &id, &mut || true).unwrap();
            let mut records = rows
                .iter()
                .enumerate()
                .map(|(at, &(offset, _, _))| {
                    let end = rows.get(at + 1).map_or(original.len() - 20, |r| r.0);
                    (offset, &original[offset..end])
                })
                .collect::<Vec<_>>();
            assert!(records.iter().any(|(_, raw)| raw[0] >> 4 & 7 == 7));
            // Move actual Git REF frames ahead of every direct base, not
            // just a synthetic delta header. Git verifies the new ordering.
            records.sort_by_key(|(offset, raw)| (raw[0] >> 4 & 7 != 7, *offset));
            let mut pack = original[..12].to_vec();
            for (_, raw) in records {
                pack.extend_from_slice(raw);
            }
            let forwarded: tree::Oid = Sha1::digest(&pack).into();
            pack.extend(forwarded);
            assert_ne!(id, forwarded);
            let index = strict_index(&pack, forwarded, &objects);
            remove_pair(&f, id);
            install_pair(&f, &pack, &index, forwarded);
            remove_loose(&f, objects);
            return Self {
                f,
                extra,
                previous_loose,
                previous_index,
                id: forwarded,
            };
        }
        remove_loose(&f, objects);
        Self {
            f,
            extra,
            previous_loose,
            previous_index,
            id,
        }
    }
    fn capture(&self) -> Result<RefPacked> {
        capture(&self.f, &self.f.kind)
    }
}

// A genuine forward multi-depth chain, authored with bounded literal
// deltas, then indexed and decoded by Git in an empty receiver. The
// selected conflict-stage blob needs two unselected protected ancestors.
struct Nested {
    f: Fixture,
    selected: BTreeMap<tree::Oid, Kind>,
    root: tree::Oid,
    intermediate: tree::Oid,
    target: tree::Oid,
    records: Vec<(tree::Oid, Vec<u8>)>,
    loose: BTreeMap<tree::Oid, Vec<u8>>,
    id: tree::Oid,
}
impl Nested {
    fn new() -> Self {
        let f = Fixture::new();
        let target = put_object(&f, "ours\n");
        assert!(f.stages.contains(&target));
        let root = put_object(&f, "root base\n");
        let intermediate = put_object(&f, "intermediate base\n");
        let records = vec![
            (
                target,
                delta(
                    intermediate,
                    &literal("intermediate base\n".len(), b"ours\n"),
                ),
            ),
            (
                intermediate,
                delta(root, &literal("root base\n".len(), b"intermediate base\n")),
            ),
            (root, direct(Kind::Blob, b"root base\n")),
        ];
        let (pack, index, id) = write_pack(&records);
        let actual = strict_index(&pack, id, &[root, intermediate, target]);
        assert_eq!(actual, index);
        install_pair(&f, &pack, &actual, id);
        let loose = remove_loose(&f, [root, intermediate, target]);
        let selected = BTreeMap::from([(target, Kind::Blob)]);
        Self {
            f,
            selected,
            root,
            intermediate,
            target,
            records,
            loose,
            id,
        }
    }
    fn capture(&self) -> Result<RefPacked> {
        capture(&self.f, &self.selected)
    }
}

#[test]
fn r3051_ref_original_real_git_forward_pair_full_typed_closure_and_old_routes_still_deny() {
    for forward in [false, true] {
        let g = Generated::new(forward, false);
        let probe = g.f.probe();
        let original = g.capture().unwrap();
        assert!(!g.f.kind.contains_key(&g.extra));
        assert!(
            original.test_members().contains_key(&g.extra),
            "Git uses the actual unselected root"
        );
        for (oid, kind) in &g.f.kind {
            assert_eq!(original.test_members().get(oid), Some(kind));
        }
        let before = original.fingerprint().unwrap();
        assert_eq!(before, g.capture().unwrap().fingerprint().unwrap());
        assert_ne!(before, g.previous_loose.fingerprint().unwrap());
        assert!(g.previous_loose.verify(&probe, &mut || true).is_err());
        original.recheck(&probe).unwrap();
        original.verify(&probe, &mut || true).unwrap();
        // The old object reader remains denied. Only the actual original
        // staging/publication entry may now capture distinct REF evidence;
        // no pre-existing inspect/compare/restore route can use it.
        assert!(g.f.objects().is_err());
        let (fresh, _) =
            IndexWitness::capture_for(&g.f.repo, &g.f.checkout, BRANCH, &mut || true, None)
                .unwrap();
        assert!(fresh.ref_conflicts() && fresh.packed_conflicts() && !fresh.ofs_conflicts());
        let paths = pair_paths(&g.f, g.id);
        let data = paths.each_ref().map(|p| fs::read(p).unwrap());
        original.verify(&g.f.probe(), &mut || true).unwrap();
        for (path, bytes) in paths.iter().zip(data) {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }
}

#[test]
fn r3052_ref_original_pair_and_root_replacement_aliases_cannot_retrofit_proof() {
    let g = Generated::new(true, false);
    let mut original = g.capture().unwrap();
    for path in pair_paths(&g.f, g.id) {
        let bytes = fs::read(&path).unwrap();
        let outside = g.f._dir.path().join("outside");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(g.capture().is_err());
        assert!(original.recheck(&g.f.probe()).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        fs::hard_link(&path, &outside).unwrap();
        assert!(g.capture().is_err());
        assert!(original.recheck(&g.f.probe()).is_err());
        fs::remove_file(&outside).unwrap();
        fs::rename(&path, &outside).unwrap();
        symlink(&outside, &path).unwrap();
        assert!(g.capture().is_err());
        assert!(original.verify(&g.f.probe(), &mut || true).is_err());
        fs::remove_file(&path).unwrap();
        immutable(&path, &bytes);
        fs::remove_file(&outside).unwrap();
        let replacement = g.capture().unwrap();
        assert_ne!(
            original.fingerprint().unwrap(),
            replacement.fingerprint().unwrap()
        );
        assert!(original.verify(&g.f.probe(), &mut || true).is_err());
        replacement.verify(&g.f.probe(), &mut || true).unwrap();
        original = replacement;
    }
    // Move the entire protected object root and install a symlink: no
    // same-bytes path traversal, even from the original checkout Probe.
    let probe = g.f.probe();
    let objects = g.f.common().join("objects");
    let outside = g.f._dir.path().join("outside-objects");
    fs::rename(&objects, &outside).unwrap();
    symlink(&outside, &objects).unwrap();
    assert!(RefPacked::capture(&probe, g.f.kind.clone(), &mut || true).is_err());
    assert!(original.recheck(&probe).is_err());
    fs::remove_file(&objects).unwrap();
    fs::create_dir(&objects).unwrap();
    for entry in fs::read_dir(&outside).unwrap() {
        let entry = entry.unwrap();
        fs::rename(entry.path(), objects.join(entry.file_name())).unwrap();
    }
    let replacement = g.capture().unwrap();
    assert_ne!(
        replacement.fingerprint().unwrap(),
        original.fingerprint().unwrap()
    );
    assert!(original.verify(&g.f.probe(), &mut || true).is_err());
    replacement.verify(&g.f.probe(), &mut || true).unwrap();
    // Replace only the original common Git directory; move its existing
    // children intact, including pack/index, object root and fanouts. A
    // newly verified checkout can be observed, but not the old identity.
    let common = g.f.common();
    let outside = g.f._dir.path().join("outside-common");
    fs::rename(&common, &outside).unwrap();
    fs::create_dir(&common).unwrap();
    for entry in fs::read_dir(&outside).unwrap() {
        let entry = entry.unwrap();
        fs::rename(entry.path(), common.join(entry.file_name())).unwrap();
    }
    let current = g.capture().unwrap();
    assert_ne!(
        current.fingerprint().unwrap(),
        replacement.fingerprint().unwrap()
    );
    assert!(replacement.verify(&g.f.probe(), &mut || true).is_err());
    current.verify(&g.f.probe(), &mut || true).unwrap();
}

#[test]
fn r3053_ref_each_selected_and_unselected_intermediate_root_requires_original_loose_absence() {
    let n = Nested::new();
    let mut original = n.capture().unwrap();
    assert_eq!(
        original.test_members(),
        &BTreeMap::from([
            (n.root, Kind::Blob),
            (n.intermediate, Kind::Blob),
            (n.target, Kind::Blob),
        ])
    );
    original.verify(&n.f.probe(), &mut || true).unwrap();
    for id in [n.target, n.intermediate, n.root] {
        let path = loose_path(&n.f, id);
        let lock = path.with_extension("lock");
        fs::write(&lock, b"pending").unwrap();
        assert!(n.capture().is_err());
        assert!(original.recheck(&n.f.probe()).is_err());
        fs::remove_file(lock).unwrap();
        let uppercase_lock = path.with_file_name(format!(
            "{}.LOCK",
            path.file_name().unwrap().to_str().unwrap().to_uppercase()
        ));
        fs::write(&uppercase_lock, b"pending").unwrap();
        assert!(n.capture().is_err());
        fs::remove_file(uppercase_lock).unwrap();
        // Even a dangling alias is not absence of an original loose site.
        symlink(n.f._dir.path().join("missing-fixture-object"), &path).unwrap();
        assert!(n.capture().is_err());
        fs::remove_file(&path).unwrap();
        immutable(&path, &n.loose[&id]);
        assert!(n.capture().is_err());
        assert!(original.verify(&n.f.probe(), &mut || true).is_err());
        fs::remove_file(&path).unwrap();
        original = n.capture().unwrap();
        original.verify(&n.f.probe(), &mut || true).unwrap();
    }
    // Original *absence* descriptor of the unselected intermediate is
    // part of the witness even when its fanout is now empty.
    let path = loose_path(&n.f, n.intermediate);
    let fan = path.parent().unwrap();
    let old = n.f._dir.path().join("outside-fan");
    fs::rename(fan, &old).unwrap();
    fs::create_dir(fan).unwrap();
    for e in fs::read_dir(&old).unwrap() {
        let e = e.unwrap();
        fs::rename(e.path(), fan.join(e.file_name())).unwrap();
    }
    let replacement = n.capture().unwrap();
    assert_ne!(
        replacement.fingerprint().unwrap(),
        original.fingerprint().unwrap()
    );
    assert!(original.verify(&n.f.probe(), &mut || true).is_err());
    replacement.verify(&n.f.probe(), &mut || true).unwrap();
}

#[test]
fn r3054_ref_rejects_alternate_promisor_extra_pack_thin_and_other_storage_modes() {
    let n = Nested::new();
    for leaf in [
        "alternates",
        "http-alternates",
        "alternates.lock",
        "http-alternates.lock",
        "HTTP-ALTERNATES.LOCK",
    ] {
        let p = n.f.common().join("objects/info").join(leaf);
        let prior = n.capture().unwrap();
        fs::write(&p, b"fixture-only\n").unwrap();
        assert!(n.capture().is_err(), "{leaf}");
        assert!(prior.verify(&n.f.probe(), &mut || true).is_err());
        fs::remove_file(p).unwrap();
    }
    let stem = format!("pack-{}", hex::encode(n.id));
    for leaf in [
        format!("{stem}.promisor"),
        format!("{stem}.keep"),
        format!("{stem}.rev"),
        format!("{stem}.pack.lock"),
        "multi-pack-index".into(),
        format!("{}.idx", stem.to_uppercase()),
    ] {
        let p = pack_dir(&n.f).join(leaf);
        let prior = n.capture().unwrap();
        fs::write(&p, b"fixture-only").unwrap();
        assert!(n.capture().is_err());
        assert!(prior.recheck(&n.f.probe()).is_err());
        fs::remove_file(p).unwrap();
    }
    // Missing ancestor has valid loose bytes and then even another pack:
    // neither another object database nor a self-sealed thin index works.
    remove_pair(&n.f, n.id);
    let (thin, ti, tid) = write_pack(&n.records[..2]);
    install_pair(&n.f, &thin, &ti, tid);
    immutable(&loose_path(&n.f, n.root), &n.loose[&n.root]);
    assert!(n.capture().is_err());
    fs::remove_file(loose_path(&n.f, n.root)).unwrap();
    let (base, bi, bid) = write_pack(&n.records[2..]);
    install_pair(&n.f, &base, &bi, bid);
    assert!(n.capture().is_err());
    remove_pair(&n.f, bid);
    remove_pair(&n.f, tid);
    let mut mixed = n.records.clone();
    mixed[1].1[0] = (mixed[1].1[0] & 0x8f) | 0x60;
    let (data, idx, id) = write_pack(&mixed);
    install_pair(&n.f, &data, &idx, id);
    assert!(n.capture().is_err());
    let d = Fixture::new();
    assert!(capture(&d, &d.kind).is_err()); // entirely loose
    d.make_pack();
    assert!(d.objects().unwrap().packed());
    assert!(capture(&d, &d.kind).is_err()); // direct-only original
    let ofs = Generated::new(false, true);
    assert!(ofs.f.objects().unwrap().ofs());
    assert!(ofs.capture().is_err()); // valid OFS remains a distinct mode
}

#[test]
fn r3055_ref_capture_and_private_reparse_cancel_or_detect_live_mutation_without_partial_proof() {
    let n = Nested::new();
    let probe = n.f.probe();
    let mut calls = 0;
    let original = RefPacked::capture(&probe, n.selected.clone(), &mut || {
        calls += 1;
        true
    })
    .unwrap();
    assert!(calls > 10);
    for cut in [0, 1, calls / 2, calls - 1] {
        let mut count = 0;
        assert!(matches!(
            RefPacked::capture(&probe, n.selected.clone(), &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut verify_calls = 0;
    original
        .verify(&probe, &mut || {
            verify_calls += 1;
            true
        })
        .unwrap();
    for cut in [0, 1, verify_calls / 2, verify_calls - 1] {
        let mut count = 0;
        assert!(matches!(
            original.verify(&probe, &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let lock = loose_path(&n.f, n.intermediate).with_extension("lock");
    let mut count = 0;
    assert!(
        RefPacked::capture(&probe, n.selected.clone(), &mut || {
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
    let mut count = 0;
    assert!(
        original
            .verify(&probe, &mut || {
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
    let [_, idx] = pair_paths(&n.f, n.id);
    let mut bytes = fs::read(&idx).unwrap();
    bytes[8] ^= 1;
    fs::remove_file(&idx).unwrap();
    immutable(&idx, &bytes);
    assert!(n.capture().is_err());
    assert!(original.verify(&n.f.probe(), &mut || true).is_err());
    // A valid outer seal and exact protected location can observe a
    // declared graph during *capture*, but cannot prove a falsely indexed
    // object. The actual private reconstruction must reject its SHA-1.
    remove_pair(&n.f, n.id);
    let mut forged = n.records.clone();
    let fake = [0xfe; 20];
    forged[0].0 = fake;
    let (data, index, id) = write_pack(&forged);
    install_pair(&n.f, &data, &index, id);
    let location = capture(&n.f, &BTreeMap::from([(fake, Kind::Blob)])).unwrap();
    assert!(location.verify(&n.f.probe(), &mut || true).is_err());
    assert!(original.verify(&n.f.probe(), &mut || true).is_err());
    // No unbounded caller-selected namespace scan before a parser limit.
    let over = (0..=256u16)
        .map(|n| {
            let mut id = [0u8; 20];
            id[..2].copy_from_slice(&n.to_be_bytes());
            (id, Kind::Blob)
        })
        .collect();
    assert!(matches!(
        RefPacked::capture(&probe, over, &mut || true),
        Err(Issue::Limit)
    ));
}

#[path = "git_retained_ref_publication_tests.rs"]
mod publication;
