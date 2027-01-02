//! Actual local disposable Git REF packs and explicitly authored bounded
//! adversarial frames. These tests neither capture a product checkout nor
//! execute a product owner action. The old OFS/direct tests remain intact.
use super::*;
use flate2::{Compression, write::ZlibEncoder};
use sha1::Sha1;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub(in super::super) fn git(root: &Path, args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new("git")
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "pack.writeReverseIndex=false",
        ])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn typed_oid(kind: Kind, body: &[u8]) -> tree::Oid {
    let mut sha = Sha1::new();
    sha.update(format!("{} {}\0", kind.name(), body.len()));
    sha.update(body);
    sha.finalize().into()
}
fn blob(body: &[u8]) -> tree::Oid {
    typed_oid(Kind::Blob, body)
}

fn zlib(raw: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(raw).unwrap();
    z.finish().unwrap()
}

fn header(typ: u8, mut size: usize) -> Vec<u8> {
    let mut raw = vec![(typ << 4) | (size as u8 & 15)];
    size >>= 4;
    while size != 0 {
        *raw.last_mut().unwrap() |= 128;
        raw.push(size as u8 & 127);
        size >>= 7;
    }
    raw
}
pub(in super::super) fn direct(kind: Kind, body: &[u8]) -> Vec<u8> {
    let mut raw = header(
        match kind {
            Kind::Commit => 1,
            Kind::Tree => 2,
            Kind::Blob => 3,
        },
        body.len(),
    );
    raw.extend(zlib(body));
    raw
}
pub(in super::super) fn delta(base: tree::Oid, instructions: &[u8]) -> Vec<u8> {
    let mut raw = header(7, instructions.len());
    raw.extend(base);
    raw.extend(zlib(instructions));
    raw
}
fn put_size(mut value: usize, data: &mut Vec<u8>) {
    while value >= 128 {
        data.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    data.push(value as u8);
}
pub(in super::super) fn literal(base_size: usize, target: &[u8]) -> Vec<u8> {
    let mut program = Vec::new();
    put_size(base_size, &mut program);
    put_size(target.len(), &mut program);
    for chunk in target.chunks(127) {
        program.push(chunk.len() as u8);
        program.extend_from_slice(chunk);
    }
    program
}

pub(in super::super) fn write_pack(
    records: &[(tree::Oid, Vec<u8>)],
) -> (Vec<u8>, Vec<u8>, tree::Oid) {
    let mut pack = b"PACK".to_vec();
    pack.extend(2u32.to_be_bytes());
    pack.extend((records.len() as u32).to_be_bytes());
    let mut rows = Vec::new();
    for (oid, record) in records {
        rows.push((*oid, pack.len() as u32, crc32fast::hash(record)));
        pack.extend(record);
    }
    let pack_oid: tree::Oid = Sha1::digest(&pack).into();
    pack.extend(pack_oid);
    rows.sort_by_key(|r| r.0);
    let mut idx = b"\xfftOc".to_vec();
    idx.extend(2u32.to_be_bytes());
    for prefix in 0..=255 {
        idx.extend((rows.iter().filter(|v| v.0[0] <= prefix).count() as u32).to_be_bytes());
    }
    for row in &rows {
        idx.extend(row.0);
    }
    for row in &rows {
        idx.extend(row.2.to_be_bytes());
    }
    for row in &rows {
        idx.extend(row.1.to_be_bytes());
    }
    idx.extend(pack_oid);
    let digest = Sha1::digest(&idx);
    idx.extend(digest);
    (pack, idx, pack_oid)
}

fn catalog(records: &[(tree::Oid, Vec<u8>)]) -> Catalog {
    let (pack, index, id) = write_pack(records);
    Catalog::parse(&pack, &index, &id, &mut || true).unwrap()
}
fn rejected(records: &[(tree::Oid, Vec<u8>)]) {
    let (pack, index, id) = write_pack(records);
    assert!(Catalog::parse(&pack, &index, &id, &mut || true).is_err());
}

struct RealPack {
    _source: tempfile::TempDir,
    pack: Vec<u8>,
    index: Vec<u8>,
    id: tree::Oid,
    objects: Vec<tree::Oid>,
}
impl RealPack {
    fn new() -> Self {
        let source = tempfile::tempdir().unwrap();
        git(source.path(), &["init", "-q", "--object-format=sha1"], b"");
        let body=(0..1000).map(|i|format!("fixture-row-{i:04}: same repetitive retained object material same repetitive payload\n")).collect::<String>();
        let bodies = [
            body.clone(),
            body.replace("fixture-row-0111", "fixture-VAR-0111"),
            body.replace("fixture-row-0222", "fixture-VAR-0222"),
            body + &"additional unselected base material\n".repeat(40),
        ];
        let objects = bodies
            .iter()
            .map(|s| {
                let id = packed_index::tests::oid_from(&git(
                    source.path(),
                    &["hash-object", "-w", "--stdin"],
                    s.as_bytes(),
                ));
                assert_eq!(id, blob(s.as_bytes()));
                id
            })
            .collect::<Vec<_>>();
        let prefix = source.path().join(".git/objects/pack/pack");
        let list = objects
            .iter()
            .map(|v| format!("{}\n", hex::encode(v)))
            .collect::<String>();
        let id = packed_index::tests::oid_from(&git(
            source.path(),
            &[
                "pack-objects",
                "--window=16",
                "--depth=4",
                "--no-delta-base-offset",
                "--no-reuse-delta",
                "--no-reuse-object",
                prefix.to_str().unwrap(),
            ],
            list.as_bytes(),
        ));
        let name = format!("pack-{}", hex::encode(id));
        let pack = fs::read(prefix.parent().unwrap().join(format!("{name}.pack"))).unwrap();
        let index = fs::read(prefix.parent().unwrap().join(format!("{name}.idx"))).unwrap();
        Self {
            _source: source,
            pack,
            index,
            id,
            objects,
        }
    }
}

#[test]
fn r3046_real_git_ref_forward_base_and_exact_same_pair_typed_reconstruction() {
    let f = RealPack::new();
    let catalog = Catalog::parse(&f.pack, &f.index, &f.id, &mut || true).unwrap();
    assert_eq!(catalog.entries.len(), 4);
    assert!(packed_index::Catalog::parse(&f.pack, &f.index, &f.id, &mut || true).is_err());
    assert!(ofs_index::Catalog::parse(&f.pack, &f.index, &f.id, &mut || true).is_err());
    let (&target, edge) = catalog
        .entries
        .iter()
        .find(|(_, v)| v.base.is_some())
        .expect("actual Git REF");
    let base = edge.base.unwrap();
    assert_eq!(base, f.objects[3], "actual Git selected unselected root");
    let selected = BTreeMap::from([(target, Kind::Blob)]);
    let proof = catalog.select(&selected, &mut || true).unwrap();
    assert_eq!(
        proof.kinds(),
        BTreeMap::from([(base, Kind::Blob), (target, Kind::Blob)])
    );
    assert!(
        catalog
            .select(&BTreeMap::from([(base, Kind::Blob)]), &mut || true)
            .is_err()
    );
    assert!(
        catalog
            .select(&BTreeMap::from([(target, Kind::Tree)]), &mut || true)
            .is_err()
    );
    proof.verify(&f.pack, &f.index, &mut || true).unwrap();
    let stamp = proof.fingerprint().unwrap();
    assert_eq!(
        stamp,
        Catalog::parse(&f.pack, &f.index, &f.id, &mut || true)
            .unwrap()
            .select(&selected, &mut || true)
            .unwrap()
            .fingerprint()
            .unwrap()
    );

    // REF names base OID, not physical offset: move every actual REF
    // record before the original direct root. Git itself accepts this
    // complete reordered pack in an empty receiver, without --fix-thin
    // or any external/loose base. The new exact proof must also resolve.
    let mut reordered = f.pack[..12].to_vec();
    let mut entries = catalog.entries.iter().collect::<Vec<_>>();
    entries.sort_by_key(|(_, e)| (e.base.is_none(), e.offset));
    for (_, e) in entries {
        reordered.extend_from_slice(&f.pack[e.offset..e.end]);
    }
    let new_id: tree::Oid = Sha1::digest(&reordered).into();
    reordered.extend(new_id);
    let receiver = tempfile::tempdir().unwrap();
    git(
        receiver.path(),
        &["init", "-q", "--object-format=sha1"],
        b"",
    );
    git(
        receiver.path(),
        &["index-pack", "--strict", "--stdin"],
        &reordered,
    );
    let target_dir = receiver.path().join(".git/objects/pack");
    let name = format!("pack-{}", hex::encode(new_id));
    let new_index = fs::read(target_dir.join(format!("{name}.idx"))).unwrap();
    assert_eq!(
        fs::read(target_dir.join(format!("{name}.pack"))).unwrap(),
        reordered
    );
    for id in &f.objects {
        assert_eq!(
            git(receiver.path(), &["cat-file", "-t", &hex::encode(id)], b""),
            b"blob\n"
        );
    }
    let forward = Catalog::parse(&reordered, &new_index, &new_id, &mut || true).unwrap();
    assert!(forward.entries[&target].offset < forward.entries[&base].offset);
    let closure = forward.select(&selected, &mut || true).unwrap();
    assert_eq!(
        closure.members[0].oid, base,
        "dependency before target, not physical offset"
    );
    assert_ne!(
        stamp,
        closure.fingerprint().unwrap(),
        "different original pair"
    );
    assert!(proof.verify(&reordered, &new_index, &mut || true).is_err());
    closure
        .verify(&reordered, &new_index, &mut || true)
        .unwrap();
}

#[test]
fn r3047_ref_rejects_external_missing_self_cycle_and_mixed_encoding_even_with_valid_outer_seals() {
    let a = blob(b"a");
    let b = blob(b"b");
    let c = blob(b"c");
    let original = direct(Kind::Blob, b"a");
    let b_delta = delta(a, &literal(1, b"b"));
    // Valid base in a different pack is not part of this original pair.
    let external = catalog(&[(a, original.clone())]);
    assert!(external.entries.contains_key(&a));
    rejected(&[(b, b_delta.clone())]);
    rejected(&[(a, delta(a, &literal(1, b"a")))]);
    rejected(&[(a, delta(b, &literal(1, b"a"))), (b, b_delta.clone())]);
    // Even an unselected missing edge invalidates the whole family.
    rejected(&[
        (a, original.clone()),
        (b, b_delta.clone()),
        (c, delta([1; 20], &literal(1, b"c"))),
    ]);
    let mut ofs = header(6, 4);
    ofs.push(original.len() as u8);
    ofs.extend(zlib(&[1, 1, 1, b'c']));
    rejected(&[(a, original.clone()), (b, b_delta.clone()), (c, ofs)]);
    let mut tag = header(4, 1);
    tag.extend(zlib(b"c"));
    rejected(&[(a, original.clone()), (b, b_delta.clone()), (c, tag)]);
    // REF header must contain the entire exact hash and a nonempty zlib stream.
    for truncated in [0, 1, 19, 20] {
        let mut bad = header(7, 4);
        bad.extend(&a[..truncated]);
        rejected(&[(a, original.clone()), (b, bad)]);
    }
    rejected(&[(a, original), (b, delta([0; 20], &literal(1, b"b")))]);
    let direct_only = catalog(&[(a, direct(Kind::Blob, b"a"))]);
    assert!(
        direct_only
            .select(&BTreeMap::from([(a, Kind::Blob)]), &mut || true)
            .is_err()
    );
}

#[test]
fn r3048_ref_checks_actual_base_target_type_not_just_a_self_checksummed_index() {
    let a = blob(b"abc");
    let b = blob(b"xyz");
    let forged = [7u8; 20];
    for (base_oid, target_oid) in [(forged, b), (a, forged)] {
        let rec = [
            (base_oid, direct(Kind::Blob, b"abc")),
            (target_oid, delta(base_oid, &literal(3, b"xyz"))),
        ];
        let (p, i, id) = write_pack(&rec);
        let c = Catalog::parse(&p, &i, &id, &mut || true).unwrap();
        let selected = BTreeMap::from([(target_oid, Kind::Blob)]);
        // Location capture does not claim an inflated canonical object.
        let proof = c.select(&selected, &mut || true).unwrap();
        assert!(proof.verify(&p, &i, &mut || true).is_err());
    }

    // Direct typed root (commit/tree) determines derived object's type.
    // Every selected/inherited object has the proper canonical Git hash.
    let tree_a = [b"100644 a\0".as_slice(), &a].concat();
    let tree_b = [b"100644 b\0".as_slice(), &b].concat();
    let tree_id = typed_oid(Kind::Tree, &tree_a);
    let commit_a = format!(
        "tree {}\nauthor A <a@invalid> 0 +0000\ncommitter A <a@invalid> 0 +0000\n\na\n",
        hex::encode(tree_id)
    );
    let commit_b = commit_a.replace("\n\na\n", "\n\nb\n");
    for (kind, base, target) in [
        (Kind::Tree, tree_a.as_slice(), tree_b.as_slice()),
        (Kind::Commit, commit_a.as_bytes(), commit_b.as_bytes()),
    ] {
        let parent = typed_oid(kind, base);
        let next = typed_oid(kind, target);
        let (p, i, id) = write_pack(&[
            (next, delta(parent, &literal(base.len(), target))),
            (parent, direct(kind, base)),
        ]);
        let c = Catalog::parse(&p, &i, &id, &mut || true).unwrap();
        let proof = c
            .select(&BTreeMap::from([(next, kind)]), &mut || true)
            .unwrap();
        assert!(
            c.select(&BTreeMap::from([(next, Kind::Blob)]), &mut || true)
                .is_err()
        );
        proof.verify(&p, &i, &mut || true).unwrap();
    }
}

fn chain(depth: usize) -> (Vec<(tree::Oid, Vec<u8>)>, tree::Oid) {
    let mut previous = blob(b"a");
    let mut records = vec![(previous, direct(Kind::Blob, b"a"))];
    for step in 0..depth {
        let target = [b'b' + step as u8];
        let id = blob(&target);
        records.push((id, delta(previous, &literal(1, &target))));
        previous = id;
    }
    records.reverse(); // Every REF in this chain points forward.
    (records, previous)
}

#[test]
fn r3049_ref_forward_dependency_depth_closure_and_both_declared_and_actual_decode_budgets() {
    for depth in [1, 2, 4] {
        let (records, target) = chain(depth);
        let (p, i, id) = write_pack(&records);
        let c = Catalog::parse(&p, &i, &id, &mut || true).unwrap();
        let proof = c
            .select(&BTreeMap::from([(target, Kind::Blob)]), &mut || true)
            .unwrap();
        assert_eq!(proof.members.len(), depth + 1);
        proof.verify(&p, &i, &mut || true).unwrap();
    }
    rejected(&chain(5).0);
    // 129 selected deltas, 258 unique objects including actual roots.
    let mut records = Vec::new();
    let mut selected = BTreeMap::new();
    for n in 0..129u32 {
        let base = n.to_be_bytes();
        let target = (n + 256).to_be_bytes();
        let base_id = blob(&base);
        let target_id = blob(&target);
        records.push((target_id, delta(base_id, &literal(4, &target))));
        records.push((base_id, direct(Kind::Blob, &base)));
        selected.insert(target_id, Kind::Blob);
    }
    let c = catalog(&records);
    assert!(matches!(
        c.select(&selected, &mut || true),
        Err(Issue::Limit)
    ));
    // A selected REF or transitive root with an oversized compressed
    // extent is denied even when its declared output size is supported.
    let mut random = 0x128a_ace0u32;
    let body = (0..20_000)
        .map(|_| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            random as u8
        })
        .collect::<Vec<_>>();
    let small = b"x";
    let random_id = blob(&body);
    let small_id = blob(small);
    let big_root = direct(Kind::Blob, &body);
    assert!(big_root.len() > WIRE as usize);
    let c = catalog(&[
        (random_id, big_root),
        (small_id, delta(random_id, &literal(body.len(), small))),
    ]);
    assert!(
        c.select(&BTreeMap::from([(small_id, Kind::Blob)]), &mut || true)
            .is_err()
    );
    let big_ref = delta(small_id, &literal(small.len(), &body));
    assert!(big_ref.len() > WIRE as usize);
    let c = catalog(&[(small_id, direct(Kind::Blob, small)), (random_id, big_ref)]);
    assert!(
        c.select(&BTreeMap::from([(random_id, Kind::Blob)]), &mut || true)
            .is_err()
    );

    // Large declared direct roots cannot exhaust the aggregate budget.
    let mut records = Vec::new();
    let mut selected = BTreeMap::new();
    for n in 0..129u32 {
        let mut body = vec![b'a'; DECODED];
        body[..4].copy_from_slice(&n.to_be_bytes());
        let id = blob(&body);
        records.push((id, direct(Kind::Blob, &body)));
        selected.insert(id, Kind::Blob);
    }
    let a = blob(b"a");
    let b = blob(b"b");
    records.push((b, delta(a, &literal(1, b"b"))));
    records.push((a, direct(Kind::Blob, b"a")));
    selected.insert(b, Kind::Blob);
    let c = catalog(&records);
    assert!(matches!(
        c.select(&selected, &mut || true),
        Err(Issue::Limit)
    ));

    // Small compressed instruction streams declare only tiny sizes;
    // the verified reconstruction budget must include actual decoded targets.
    let base = vec![b'a'; DECODED];
    let base_id = blob(&base);
    let mut records = vec![(base_id, direct(Kind::Blob, &base))];
    let mut selected = BTreeMap::new();
    for n in 0..129u32 {
        let position = n.to_be_bytes();
        let mut target = base.clone();
        target[..4].copy_from_slice(&position);
        let target_id = blob(&target);
        let mut program = Vec::new();
        put_size(DECODED, &mut program);
        put_size(DECODED, &mut program);
        program.push(4);
        program.extend(position);
        // Copy 131068 bytes starting at base offset 4.
        program.extend([0xf1, 4, 0xfc, 0xff, 1]);
        records.push((target_id, delta(base_id, &program)));
        selected.insert(target_id, Kind::Blob);
    }
    let (p, i, id) = write_pack(&records);
    let c = Catalog::parse(&p, &i, &id, &mut || true).unwrap();
    let proof = c.select(&selected, &mut || true).unwrap();
    assert!(matches!(
        proof.verify(&p, &i, &mut || true),
        Err(Issue::Limit)
    ));
}

#[test]
fn r3050_ref_checks_exact_pair_crc_zlib_and_cancels_every_private_decode_boundary() {
    let (records, target) = chain(2);
    let (p, i, id) = write_pack(&records);
    let selected = BTreeMap::from([(target, Kind::Blob)]);
    let mut counts = 0;
    let c = Catalog::parse(&p, &i, &id, &mut || {
        counts += 1;
        true
    })
    .unwrap();
    for stop in 0..counts {
        let mut n = 0;
        assert!(matches!(
            Catalog::parse(&p, &i, &id, &mut || {
                n += 1;
                n <= stop
            }),
            Err(Issue::Interrupted)
        ));
    }
    counts = 0;
    let proof = c
        .select(&selected, &mut || {
            counts += 1;
            true
        })
        .unwrap();
    for stop in 0..counts {
        let mut n = 0;
        assert!(matches!(
            c.select(&selected, &mut || {
                n += 1;
                n <= stop
            }),
            Err(Issue::Interrupted)
        ));
    }
    counts = 0;
    proof
        .verify(&p, &i, &mut || {
            counts += 1;
            true
        })
        .unwrap();
    for stop in 0..counts {
        let mut n = 0;
        assert!(matches!(
            proof.verify(&p, &i, &mut || {
                n += 1;
                n <= stop
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut bad = i.clone();
    bad[8] ^= 1;
    assert!(proof.verify(&p, &bad, &mut || true).is_err());
    assert!(Catalog::parse(&p, &bad, &id, &mut || true).is_err());
    // Preserve the pack trailer and reseal the index after independently
    // corrupting CRC or assigning two different OIDs to the same offset.
    let n = records.len();
    let crc = 8 + 256 * 4 + n * 20;
    let offsets = crc + n * 4;
    for case in ["crc", "duplicate_offset"] {
        let mut bad = i.clone();
        if case == "crc" {
            bad[crc] ^= 1;
        } else {
            let first: [u8; 4] = bad[offsets..offsets + 4].try_into().unwrap();
            bad[offsets + 4..offsets + 8].copy_from_slice(&first);
        }
        let trailer = bad.len() - 20;
        let sum = Sha1::digest(&bad[..trailer]);
        bad[trailer..].copy_from_slice(&sum);
        assert!(
            Catalog::parse(&p, &bad, &id, &mut || true).is_err(),
            "{case}"
        );
    }
    assert!(Catalog::parse(&p[..p.len() - 1], &i, &id, &mut || true).is_err());
    let mut changed = p.clone();
    changed[13] ^= 1;
    assert!(proof.verify(&changed, &i, &mut || true).is_err());
    // Valid outer SHA1/CRC cannot prove the zlib extent or delta result.
    let a = blob(b"a");
    let b = blob(b"b");
    for raw in [
        delta(a, &[1, 2, 1, b'b']),    // false declared result length
        delta(a, &[2, 1, 1, b'b']),    // false original base size
        delta(a, &[1, 1, 0]),          // invalid opcode
        delta(a, &[1, 1, 0x91, 1, 1]), // out-of-bounds copy
        {
            let mut d = delta(a, &literal(1, b"b"));
            d.push(0);
            d
        },
        {
            let mut d = delta(a, &literal(1, b"b"));
            d.pop();
            d
        },
    ] {
        let (p, i, id) = write_pack(&[(a, direct(Kind::Blob, b"a")), (b, raw)]);
        let c = Catalog::parse(&p, &i, &id, &mut || true).unwrap();
        let proof = c
            .select(&BTreeMap::from([(b, Kind::Blob)]), &mut || true)
            .unwrap();
        assert!(proof.verify(&p, &i, &mut || true).is_err());
    }
}
