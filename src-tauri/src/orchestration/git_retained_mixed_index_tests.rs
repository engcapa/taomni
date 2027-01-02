//! Actual mixed same-pack Git frame fixtures, and explicitly constructed
//! self-sealed negative pairs. No user checkout, product route or authority.
use super::*;
use ref_index::tests::{delta, direct, git, literal, write_pack};
use sha1::Sha1;
use std::{fs, path::Path};

fn typed(kind: Kind, body: &[u8]) -> tree::Oid {
    let mut h = Sha1::new();
    h.update(format!("{} {}\0", kind.name(), body.len()));
    h.update(body);
    h.finalize().into()
}
fn blob(body: &[u8]) -> tree::Oid {
    typed(Kind::Blob, body)
}
fn id(raw: &[u8]) -> tree::Oid {
    packed_index::tests::oid_from(raw)
}
fn back_bytes(mut value: usize) -> Vec<u8> {
    let mut bytes = vec![(value & 127) as u8];
    value >>= 7;
    while value != 0 {
        value -= 1;
        bytes.push(128 | (value & 127) as u8);
        value >>= 7;
    }
    bytes.reverse();
    bytes
}
fn converted(ref_frame: &[u8], base: &tree::Oid, back: usize) -> Vec<u8> {
    let (_, header) = record_size(ref_frame).unwrap();
    assert_eq!((ref_frame[0] >> 4) & 7, 7);
    assert_eq!(&ref_frame[header..header + 20], base);
    let mut raw = ref_frame[..header].to_vec();
    raw[0] = (raw[0] & 0x8f) | 0x60;
    raw.extend(back_bytes(back));
    raw.extend_from_slice(&ref_frame[header + 20..]);
    raw
}
fn ofs(base: tree::Oid, back: usize, instruction: &[u8]) -> Vec<u8> {
    converted(&delta(base, instruction), &base, back)
}
fn offset(records: &[(tree::Oid, Vec<u8>)]) -> usize {
    12 + records.iter().map(|v| v.1.len()).sum::<usize>()
}
fn read_pair(dir: &Path, stem: &str) -> (Vec<u8>, Vec<u8>) {
    (
        fs::read(dir.join(format!("{stem}.pack"))).unwrap(),
        fs::read(dir.join(format!("{stem}.idx"))).unwrap(),
    )
}
fn raw_frames(pack: &[u8], index: &[u8], expected: &tree::Oid) -> BTreeMap<tree::Oid, Vec<u8>> {
    let rows = indexed_rows(pack, index, expected, &mut || true).unwrap();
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
pub(in super::super) struct RealMixed {
    pub(in super::super) pack: Vec<u8>,
    pub(in super::super) index: Vec<u8>,
    pub(in super::super) id: tree::Oid,
    pub(in super::super) objects: [tree::Oid; 5],
    pub(in super::super) bodies: [String; 5],
}
impl RealMixed {
    pub(in super::super) fn new() -> Self {
        let source = tempfile::tempdir().unwrap();
        let receiver = tempfile::tempdir().unwrap();
        for dir in [source.path(), receiver.path()] {
            git(dir, &["init", "-q", "--object-format=sha1"], b"");
        }
        let text=(0..800).map(|i|format!("fixture-row-{i:04}: same repetitive retained object material same repetitive payload\n")).collect::<String>();
        let tail = "large root extension material fixture only\n";
        let bodies = [
            text.clone() + &tail.repeat(200),
            text.replace("fixture-row-0111", "fixture-ONE-0111") + &tail.repeat(120),
            text.replace("fixture-row-0111", "fixture-ONE-0111")
                .replace("fixture-row-0222", "fixture-TWO-0222")
                + &tail.repeat(40),
            text.replace("fixture-row-0333", "fixture-THR-0333") + &tail.repeat(110),
            text.replace("fixture-row-0333", "fixture-THR-0333")
                .replace("fixture-row-0444", "fixture-FOR-0444")
                + &tail.repeat(30),
        ];
        let objects = bodies.each_ref().map(|body| {
            let oid = id(&git(
                source.path(),
                &["hash-object", "-w", "--stdin"],
                body.as_bytes(),
            ));
            assert_eq!(oid, blob(body.as_bytes()));
            oid
        });
        let mut actual = BTreeMap::new();
        // Four independently genuine Git delta programs; the base is
        // known exactly, not guessed from target content or order.
        for (n, (base, target)) in [(0, 1), (1, 2), (0, 3), (3, 4)].into_iter().enumerate() {
            let prefix = source.path().join(format!("pair-{n}"));
            let list = format!(
                "{}\n{}\n",
                hex::encode(objects[base]),
                hex::encode(objects[target])
            );
            let packid = id(&git(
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
            let stem = format!("pair-{n}-{}", hex::encode(packid));
            let (pack, index) = read_pair(source.path(), &stem);
            let frames = raw_frames(&pack, &index, &packid);
            let root = &frames[&objects[base]];
            let delta = &frames[&objects[target]];
            assert_eq!((root[0] >> 4) & 7, 3);
            assert_eq!((delta[0] >> 4) & 7, 7);
            let (_, h) = record_size(delta).unwrap();
            assert_eq!(&delta[h..h + 20], &objects[base]);
            if base == 0 {
                if let Some(prior) = actual.get(&0) {
                    assert_eq!(prior, root);
                }
                actual.insert(0, root.clone());
            }
            actual.insert(target, delta.clone());
        }
        // C REF forward→B OFS back→A; E OFS back→D earlier REF
        // forward→A. Preserve all four exact Git delta programs, changing
        // only two encoded base addresses, and re-seal the new test pair.
        let mut pack = b"PACK".to_vec();
        pack.extend(2u32.to_be_bytes());
        pack.extend(5u32.to_be_bytes());
        let mut offsets = BTreeMap::new();
        for n in [2, 3, 0, 1, 4] {
            offsets.insert(n, pack.len());
            let frame = &actual[&n];
            if matches!(n, 1 | 4) {
                let base = if n == 1 { 0 } else { 3 };
                let back = offsets[&n] - offsets[&base];
                let encoded = converted(frame, &objects[base], back);
                let (_, h) = record_size(frame).unwrap();
                assert!(encoded.ends_with(&frame[h + 20..]));
                pack.extend(encoded);
            } else {
                pack.extend_from_slice(frame);
            }
        }
        let packid: tree::Oid = Sha1::digest(&pack).into();
        pack.extend(packid);
        // Receiver is truly empty and has no alternate/loose base. Real
        // Git strict index-pack must resolve both mixed directions itself.
        assert!(
            fs::read_dir(receiver.path().join(".git/objects/pack"))
                .unwrap()
                .next()
                .is_none()
        );
        git(
            receiver.path(),
            &["index-pack", "--strict", "--stdin"],
            &pack,
        );
        let stem = format!("pack-{}", hex::encode(packid));
        let (written, index) = read_pair(&receiver.path().join(".git/objects/pack"), &stem);
        assert_eq!(written, pack);
        for (body, oid) in bodies.iter().zip(objects) {
            assert_eq!(
                git(
                    receiver.path(),
                    &["cat-file", "blob", &hex::encode(oid)],
                    b""
                ),
                body.as_bytes()
            );
        }
        let frames = raw_frames(&pack, &index, &packid);
        for (n, tip) in objects.iter().enumerate() {
            assert_eq!((frames[tip][0] >> 4) & 7, [3, 6, 7, 7, 6][n]);
        }
        Self {
            pack,
            index,
            id: packid,
            objects,
            bodies,
        }
    }
}

#[test]
fn r3081_mixed_real_git_both_dependency_directions_original_pair_and_canonical_selected_closure() {
    let f = RealMixed::new();
    let [a, b, c, d, e] = f.objects;
    let catalog = Catalog::parse(&f.pack, &f.index, &f.id, &mut || true).unwrap();
    assert_eq!(catalog.entries.len(), 5);
    assert!(packed_index::Catalog::parse(&f.pack, &f.index, &f.id, &mut || true).is_err());
    assert!(ofs_index::Catalog::parse(&f.pack, &f.index, &f.id, &mut || true).is_err());
    assert!(ref_index::Catalog::parse(&f.pack, &f.index, &f.id, &mut || true).is_err());
    assert!(matches!(catalog.entries[&c].edge,Some(Edge::Ref{base}) if base==b));
    assert!(matches!(catalog.entries[&e].edge,Some(Edge::Ofs{base,..}) if base==d));
    assert!(catalog.entries[&b].offset > catalog.entries[&c].offset);
    assert!(catalog.entries[&d].offset < catalog.entries[&a].offset);
    for (selected, expected) in [
        (vec![c], vec![a, b, c]),
        (vec![e], vec![a, d, e]),
        (vec![c, e], vec![a, b, c, d, e]),
    ] {
        let typed = selected
            .into_iter()
            .map(|id| (id, Kind::Blob))
            .collect::<BTreeMap<_, _>>();
        let proof = catalog.select(&typed, &mut || true).unwrap();
        assert_eq!(
            proof.kinds(),
            expected.into_iter().map(|id| (id, Kind::Blob)).collect()
        );
        assert!(
            proof
                .members
                .windows(2)
                .all(|w| (w[0].entry.depth, w[0].entry.offset, w[0].oid)
                    < (w[1].entry.depth, w[1].entry.offset, w[1].oid))
        );
        proof.verify(&f.pack, &f.index, &mut || true).unwrap();
        assert_eq!(
            proof.fingerprint().unwrap(),
            Catalog::parse(&f.pack, &f.index, &f.id, &mut || true)
                .unwrap()
                .select(&typed, &mut || true)
                .unwrap()
                .fingerprint()
                .unwrap()
        );
    }
    for tip in [a, b, d] {
        assert!(
            catalog
                .select(&BTreeMap::from([(tip, Kind::Blob)]), &mut || true)
                .is_err()
        );
    }
}

fn reject(records: &[(tree::Oid, Vec<u8>)]) {
    let (p, i, id) = write_pack(records);
    assert!(Catalog::parse(&p, &i, &id, &mut || true).is_err());
}
fn chain(kind: Kind, bodies: &[Vec<u8>]) -> (Vec<(tree::Oid, Vec<u8>)>, tree::Oid) {
    let mut prior = typed(kind, &bodies[0]);
    let mut parent_at = 12;
    let mut rows = vec![(prior, direct(kind, &bodies[0]))];
    for n in 1..bodies.len() {
        let at = offset(&rows);
        let next = typed(kind, &bodies[n]);
        let program = literal(bodies[n - 1].len(), &bodies[n]);
        let raw = if n % 2 == 1 {
            ofs(prior, at - parent_at, &program)
        } else {
            delta(prior, &program)
        };
        rows.push((next, raw));
        prior = next;
        parent_at = at;
    }
    (rows, prior)
}
fn small() -> (Vec<(tree::Oid, Vec<u8>)>, tree::Oid) {
    chain(
        Kind::Blob,
        &[b"root".to_vec(), b"middle".to_vec(), b"tip".to_vec()],
    )
}

#[test]
fn r3082_mixed_entire_graph_rejects_cross_pack_missing_cycle_malformed_edges_and_old_modes() {
    let (valid, tip) = small();
    let a = valid[0].0;
    let b = valid[1].0;
    reject(&valid[..1]);
    reject(&valid[..2]);
    reject(&[valid[0].clone(), (b, delta(a, &literal(4, b"middle")))]);
    // Same-catalog exact REF base cannot be borrowed from another valid
    // original pair, even if the selected OFS subset would decode.
    let other = blob(b"external-only");
    let (p, i, oid) = write_pack(&[(other, direct(Kind::Blob, b"external-only"))]);
    assert!(packed_index::Catalog::parse(&p, &i, &oid, &mut || true).is_ok());
    let mut missing = valid.clone();
    missing[2].1 = delta(other, &literal(13, b"tip"));
    reject(&missing);
    let mut none = valid.clone();
    none[2].1 = delta([0u8; 20], &literal(6, b"tip"));
    reject(&none);
    let mut own = valid.clone();
    own[2].1 = delta(tip, &literal(6, b"tip"));
    reject(&own);
    // REF forward to OFS pointing physically backward to that REF:
    // impossible to detect by assuming OFS physical order equals DAG order.
    let first = delta(b, &literal(6, b"root"));
    let cycle = ofs(a, first.len(), &literal(4, b"middle"));
    reject(&[(a, first), (b, cycle), (tip, direct(Kind::Blob, b"tip"))]);
    // Malformed earlier offset points into root rather than indexed start;
    // zero, truncated and excessive distance are likewise never fallback.
    for back in [0, valid[0].1.len() - 1, valid[0].1.len() + 1, 1 << 28] {
        let mut bad = valid.clone();
        bad[1].1 = ofs(a, back, &literal(4, b"middle"));
        reject(&bad);
    }
    let mut bad = valid.clone();
    bad[1].1 = vec![0x61, 0x80];
    reject(&bad);
    for typ in [0, 4, 5] {
        let mut bad = valid.clone();
        bad[0].1[0] = (bad[0].1[0] & 0x8f) | (typ << 4);
        reject(&bad);
    }
    let mut unrelated = valid.clone();
    unrelated.push((other, delta([4u8; 20], &literal(1, b"external-only"))));
    reject(&unrelated);
}

#[test]
fn r3083_mixed_actual_typed_hash_of_each_selected_intermediate_and_root_not_index_claim() {
    let (valid, tip) = small();
    let a = valid[0].0;
    let b = valid[1].0;
    let fake = [0xfe; 20];
    for member in [0, 1, 2] {
        let mut forged = valid.clone();
        forged[member].0 = fake;
        if member == 1 {
            forged[2].1 = delta(fake, &literal(6, b"tip"));
        }
        let selected = if member == 2 { fake } else { tip };
        let (p, i, oid) = write_pack(&forged);
        let cat = Catalog::parse(&p, &i, &oid, &mut || true).unwrap();
        let proof = cat
            .select(&BTreeMap::from([(selected, Kind::Blob)]), &mut || true)
            .unwrap();
        assert!(proof.verify(&p, &i, &mut || true).is_err());
    }
    let mut bad = valid.clone();
    bad[2].1 = delta(a, &literal(4, b"tip"));
    let (p, i, oid) = write_pack(&bad);
    let cat = Catalog::parse(&p, &i, &oid, &mut || true).unwrap();
    assert!(
        cat.select(&BTreeMap::from([(tip, Kind::Blob)]), &mut || true)
            .is_err()
    ); // pure selected REF subset
    assert!(
        cat.select(
            &BTreeMap::from([(b, Kind::Blob), (tip, Kind::Tree)]),
            &mut || true
        )
        .is_err()
    );
    let trees = (0..3u8)
        .map(|n| {
            let mut raw = format!("100644 file-{n}\0").into_bytes();
            raw.extend([n + 1; 20]);
            raw
        })
        .collect::<Vec<_>>();
    let tree_id = typed(Kind::Tree, &trees[0]);
    let commits=(0..3).map(|n|format!("tree {}\nauthor A <a@invalid> 0 +0000\ncommitter A <a@invalid> 0 +0000\n\nfixture-{n}\n",hex::encode(tree_id)).into_bytes()).collect::<Vec<_>>();
    for (kind, bodies) in [(Kind::Tree, trees), (Kind::Commit, commits)] {
        let (rows, tip) = chain(kind, &bodies);
        let (p, i, oid) = write_pack(&rows);
        let cat = Catalog::parse(&p, &i, &oid, &mut || true).unwrap();
        assert!(
            cat.select(&BTreeMap::from([(tip, Kind::Blob)]), &mut || true)
                .is_err()
        );
        cat.select(&BTreeMap::from([(tip, kind)]), &mut || true)
            .unwrap()
            .verify(&p, &i, &mut || true)
            .unwrap();
    }
    // An exact SHA-1 of malformed typed Git data is not a valid tree.
    // Check both original root and an unselected decoded intermediate.
    let tree = |n: u8| {
        let mut value = format!("100644 object-{n}\0").into_bytes();
        value.extend([n + 1; 20]);
        value
    };
    for invalid_position in [0, 1] {
        let mut bodies = vec![tree(0), tree(1), tree(2)];
        bodies[invalid_position] = b"malformed canonical tree body".to_vec();
        let (rows, tip) = chain(Kind::Tree, &bodies);
        let (p, i, oid) = write_pack(&rows);
        let proof = Catalog::parse(&p, &i, &oid, &mut || true)
            .unwrap()
            .select(&BTreeMap::from([(tip, Kind::Tree)]), &mut || true)
            .unwrap();
        assert!(proof.verify(&p, &i, &mut || true).is_err());
    }
}

#[test]
fn r3084_mixed_total_depth_closure_and_compressed_declared_and_actual_decode_budget() {
    for depth in [2, 4, 5] {
        let bodies = (0..=depth)
            .map(|n| vec![b'a' + n as u8])
            .collect::<Vec<_>>();
        let (rows, tip) = chain(Kind::Blob, &bodies);
        let (p, i, oid) = write_pack(&rows);
        let result = Catalog::parse(&p, &i, &oid, &mut || true);
        if depth == 5 {
            assert!(matches!(result, Err(Issue::Limit)));
        } else {
            let proof = result
                .unwrap()
                .select(&BTreeMap::from([(tip, Kind::Blob)]), &mut || true)
                .unwrap();
            assert_eq!(proof.members.len(), depth + 1);
            proof.verify(&p, &i, &mut || true).unwrap();
        }
    }
    let root = b"root";
    let a = blob(root);
    let mut rows = vec![(a, direct(Kind::Blob, root))];
    let mut selected = BTreeMap::new();
    for n in 0..256u32 {
        let target = n.to_be_bytes();
        let oid = blob(&target);
        let program = literal(root.len(), &target);
        let raw = if n % 2 == 0 {
            ofs(a, offset(&rows) - 12, &program)
        } else {
            delta(a, &program)
        };
        rows.push((oid, raw));
        selected.insert(oid, Kind::Blob);
    }
    let (p, i, oid) = write_pack(&rows);
    let cat = Catalog::parse(&p, &i, &oid, &mut || true).unwrap();
    assert!(matches!(
        cat.select(&selected, &mut || true),
        Err(Issue::Limit)
    ));
    selected.pop_last();
    let proof = cat.select(&selected, &mut || true).unwrap();
    assert_eq!(proof.members.len(), 256);
    proof.verify(&p, &i, &mut || true).unwrap();
    // Each selected stream and root fits individual cap, but combined
    // declared instructions and actual reconstructed bodies are bounded.
    for (count, declared_over) in [(72, false), (144, true)] {
        let mut rows = vec![(a, direct(Kind::Blob, root))];
        let mut selected = BTreeMap::new();
        for n in 0..count as u32 {
            let mut body = vec![b'x'; 120 * 1024];
            body[..4].copy_from_slice(&n.to_be_bytes());
            let oid = blob(&body);
            let program = literal(root.len(), &body);
            let raw = if n % 2 == 0 {
                ofs(a, offset(&rows) - 12, &program)
            } else {
                delta(a, &program)
            };
            rows.push((oid, raw));
            selected.insert(oid, Kind::Blob);
        }
        let (p, i, oid) = write_pack(&rows);
        let cat = Catalog::parse(&p, &i, &oid, &mut || true).unwrap();
        let result = cat.select(&selected, &mut || true);
        if declared_over {
            assert!(matches!(result, Err(Issue::Limit)));
        } else {
            assert!(matches!(
                result.unwrap().verify(&p, &i, &mut || true),
                Err(Issue::Limit)
            ));
        }
    }
    let mut seed = 0x128a_ace0u32;
    let large = (0..20_000)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect::<Vec<_>>();
    for bodies in [
        vec![large.clone(), b"middle".to_vec(), b"tip".to_vec()],
        vec![b"root".to_vec(), large.clone(), b"tip".to_vec()],
        vec![b"root".to_vec(), b"middle".to_vec(), large],
    ] {
        let (rows, tip) = chain(Kind::Blob, &bodies);
        let (p, i, oid) = write_pack(&rows);
        let cat = Catalog::parse(&p, &i, &oid, &mut || true).unwrap();
        assert!(
            cat.select(&BTreeMap::from([(tip, Kind::Blob)]), &mut || true)
                .is_err()
        );
    }
    let (rows, _) = small();
    let (pack, index, id) = write_pack(&rows);
    assert!(Catalog::parse(&vec![0; PACK_BYTES + 1], &index, &id, &mut || true).is_err());
    assert!(Catalog::parse(&pack, &vec![0; INDEX_BYTES + 1], &id, &mut || true).is_err());
    let mut oversized = rows.clone();
    let body = vec![b'z'; DECODED + 1];
    oversized.push((blob(&body), direct(Kind::Blob, &body)));
    reject(&oversized);
    let selected = (0..=MAX_MEMBERS as u32)
        .map(|v| (blob(&v.to_be_bytes()), Kind::Blob))
        .collect::<BTreeMap<_, _>>();
    let catalog = Catalog::parse(&pack, &index, &id, &mut || true).unwrap();
    assert!(matches!(
        catalog.select(&selected, &mut || true),
        Err(Issue::Limit)
    ));
}

#[test]
fn r3085_mixed_original_pair_crc_offset_zlib_delta_and_all_cancel_boundaries() {
    let (rows, tip) = small();
    let (pack, index, id) = write_pack(&rows);
    let kind = BTreeMap::from([(tip, Kind::Blob)]);
    let mut calls = 0;
    let cat = Catalog::parse(&pack, &index, &id, &mut || {
        calls += 1;
        true
    })
    .unwrap();
    for cut in [0, 1, calls / 2, calls - 1] {
        let mut count = 0;
        assert!(matches!(
            Catalog::parse(&pack, &index, &id, &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut calls = 0;
    let proof = cat
        .select(&kind, &mut || {
            calls += 1;
            true
        })
        .unwrap();
    for cut in [0, 1, calls / 2, calls - 1] {
        let mut count = 0;
        assert!(matches!(
            cat.select(&kind, &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut calls = 0;
    proof
        .verify(&pack, &index, &mut || {
            calls += 1;
            true
        })
        .unwrap();
    for cut in [0, 1, calls / 2, calls - 1] {
        let mut count = 0;
        assert!(matches!(
            proof.verify(&pack, &index, &mut || {
                count += 1;
                count <= cut
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut p = pack.clone();
    p[12] ^= 1;
    assert!(proof.verify(&p, &index, &mut || true).is_err());
    let mut i = index.clone();
    i[8] ^= 1;
    assert!(proof.verify(&pack, &i, &mut || true).is_err());
    // Reseal index after tampering actual CRC or duplicate offset; outer
    // pair hashes alone cannot validate the original unique frame extent.
    let n = rows.len();
    let crc = 8 + 256 * 4 + n * 20;
    let offs = crc + n * 4;
    for duplicate in [false, true] {
        let mut i = index.clone();
        if duplicate {
            let off = i[offs..offs + 4].to_vec();
            i[offs + 4..offs + 8].copy_from_slice(&off);
        } else {
            i[crc] ^= 1;
        }
        let end = i.len() - 20;
        let seal = Sha1::digest(&i[..end]);
        i[end..].copy_from_slice(&seal);
        assert!(Catalog::parse(&pack, &i, &id, &mut || true).is_err());
    }
    // Original typed proof cannot validate another self-sealed pack of
    // equivalent bytes with different edge encoding/physical order.
    let root = rows[0].0;
    let middle = rows[1].0;
    let swapped = vec![
        (tip, delta(middle, &literal(6, b"tip"))),
        rows[0].clone(),
        (middle, ofs(root, rows[0].1.len(), &literal(4, b"middle"))),
    ];
    let (p, i, oid) = write_pack(&swapped);
    let c = Catalog::parse(&p, &i, &oid, &mut || true)
        .unwrap()
        .select(&kind, &mut || true)
        .unwrap();
    c.verify(&p, &i, &mut || true).unwrap();
    assert_ne!(c.fingerprint().unwrap(), proof.fingerprint().unwrap());
    assert!(proof.verify(&p, &i, &mut || true).is_err());
    for invalid in [false, true] {
        let mut bad = rows.clone();
        if invalid {
            bad[2].1 = delta(middle, &[6, 3, 0]);
        } else {
            bad[2].1.pop();
        }
        let (p, i, oid) = write_pack(&bad);
        let c = Catalog::parse(&p, &i, &oid, &mut || true)
            .unwrap()
            .select(&kind, &mut || true)
            .unwrap();
        assert!(c.verify(&p, &i, &mut || true).is_err());
    }
}
