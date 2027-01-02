//! Actual Git-produced type-6 packs plus carefully sealed adversarial
//! disposable byte fixtures. No live repository or product route is used.
use super::*;
use flate2::{Compression, write::ZlibEncoder};
use packed_index::tests::{git, oid_from};
use std::{fs, io::Write};

struct RealPack {
    _root: tempfile::TempDir,
    pack: Vec<u8>,
    index: Vec<u8>,
    oid: tree::Oid,
    objects: Vec<tree::Oid>,
}
impl RealPack {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "-q", "--object-format=sha1"], "");
        let base=(0..1000).map(|i|format!("fixture-row-{i:04}: same repetitive retained object material same repetitive payload\n")).collect::<String>();
        let objects = (0..4)
            .map(|i| {
                let value = if i == 0 {
                    base.clone()
                } else {
                    base.replace(
                        &format!("fixture-row-{:04}", i * 111),
                        &format!("fixture-VAR-{:04}", i * 111),
                    )
                };
                oid_from(&git(root.path(), &["hash-object", "-w", "--stdin"], &value))
            })
            .collect::<Vec<_>>();
        let prefix = root.path().join(".git/objects/pack/pack");
        let list = objects
            .iter()
            .map(|oid| format!("{}\n", hex::encode(oid)))
            .collect::<String>();
        let oid = oid_from(&git(
            root.path(),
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
        let name = format!("pack-{}", hex::encode(oid));
        let pack = fs::read(
            root.path()
                .join(".git/objects/pack")
                .join(format!("{name}.pack")),
        )
        .unwrap();
        let index = fs::read(
            root.path()
                .join(".git/objects/pack")
                .join(format!("{name}.idx")),
        )
        .unwrap();
        Self {
            _root: root,
            pack,
            index,
            oid,
            objects,
        }
    }
    fn catalog(&self) -> Catalog {
        Catalog::parse(&self.pack, &self.index, &self.oid, &mut || true).unwrap()
    }
}

#[test]
fn r2976_real_git_ofs_delta_verifies_exact_typed_base_and_selected_objects_privately() {
    let f = RealPack::new();
    assert!(
        packed_index::Catalog::parse(&f.pack, &f.index, &f.oid, &mut || true).is_err(),
        "legacy direct parser remains direct-only"
    );
    let c = f.catalog();
    assert_eq!(c.entries.len(), f.objects.len());
    let (&target, delta) = c
        .entries
        .iter()
        .find(|(_, e)| e.base.is_some())
        .expect("real Git type-6 delta");
    let closure = c
        .select(&BTreeMap::from([(target, Kind::Blob)]), &mut || true)
        .unwrap();
    assert!(closure.kinds().contains_key(&delta.base.unwrap()));
    assert_eq!(closure.kinds()[&target], Kind::Blob);
    assert!(closure.members.len() > 1);
    let stamp = closure.fingerprint().unwrap();
    assert_eq!(
        stamp,
        f.catalog()
            .select(&BTreeMap::from([(target, Kind::Blob)]), &mut || true)
            .unwrap()
            .fingerprint()
            .unwrap()
    );
    closure.verify(&f.pack, &mut || true).unwrap();
    c.select(
        &f.objects.iter().map(|&id| (id, Kind::Blob)).collect(),
        &mut || true,
    )
    .unwrap()
    .verify(&f.pack, &mut || true)
    .unwrap();
    assert!(
        c.select(&BTreeMap::from([(target, Kind::Tree)]), &mut || true)
            .is_err()
    );
    let (&base, _) = c.entries.iter().find(|(_, e)| e.base.is_none()).unwrap();
    assert!(
        c.select(&BTreeMap::from([(base, Kind::Blob)]), &mut || true)
            .is_err(),
        "direct-only selection does not claim OFS provenance"
    );
    let mut changed = f.pack.clone();
    changed[delta.offset + delta.header] ^= 1;
    assert!(closure.verify(&changed, &mut || true).is_err());
}

fn seal_index(index: &mut [u8]) {
    let end = index.len() - 20;
    let sha = Sha1::digest(&index[..end]);
    index[end..].copy_from_slice(&sha);
}
fn reseal(pack: &mut [u8], index: &mut [u8]) -> tree::Oid {
    let n = u32::from_be_bytes(pack[8..12].try_into().unwrap()) as usize;
    let crc = 8 + 256 * 4 + n * 20;
    let off = crc + n * 4;
    let mut offsets = (0..n)
        .map(|i| {
            (
                u32::from_be_bytes(index[off + i * 4..off + i * 4 + 4].try_into().unwrap())
                    as usize,
                i,
            )
        })
        .collect::<Vec<_>>();
    offsets.sort();
    let end = pack.len() - 20;
    for (i, &(offset, row)) in offsets.iter().enumerate() {
        let next = offsets.get(i + 1).map_or(end, |r| r.0);
        index[crc + row * 4..crc + row * 4 + 4]
            .copy_from_slice(&crc32fast::hash(&pack[offset..next]).to_be_bytes());
    }
    let id: tree::Oid = Sha1::digest(&pack[..end]).into();
    pack[end..].copy_from_slice(&id);
    let at = index.len() - 40;
    index[at..at + 20].copy_from_slice(&id);
    seal_index(index);
    id
}

#[test]
fn r2977_exact_frames_reject_ref_delta_and_wrong_offset_and_typed_base_or_target_identity() {
    let f = RealPack::new();
    let c = f.catalog();
    let (&target, e) = c.entries.iter().find(|(_, e)| e.base.is_some()).unwrap();
    for change in ["ref", "interior"] {
        let mut pack = f.pack.clone();
        let mut index = f.index.clone();
        if change == "ref" {
            pack[e.offset] = (pack[e.offset] & 0x8f) | (7 << 4);
        } else {
            pack[e.offset + e.header - 1] ^= 1;
        }
        let id = reseal(&mut pack, &mut index);
        assert!(
            Catalog::parse(&pack, &index, &id, &mut || true).is_err(),
            "{change}: checksums cannot authorize another encoding or interior base offset"
        );
    }
    // A structurally valid self-checksummed idx can lie about an OID. Both
    // the actual direct base and selected derived bytes must hash to it.
    for id in [e.base.unwrap(), target] {
        let mut index = f.index.clone();
        let start = 8 + 256 * 4;
        let n = c.entries.len();
        let position = (0..n)
            .find(|&i| index[start + i * 20..start + (i + 1) * 20] == id)
            .unwrap();
        let mut forged = id;
        forged[19] ^= 1;
        index[start + position * 20..start + (position + 1) * 20].copy_from_slice(&forged);
        seal_index(&mut index);
        let altered = Catalog::parse(&f.pack, &index, &f.oid, &mut || true).unwrap();
        let selected = if id == target { forged } else { target };
        let proof = altered
            .select(&BTreeMap::from([(selected, Kind::Blob)]), &mut || true)
            .unwrap();
        assert!(
            proof.verify(&f.pack, &mut || true).is_err(),
            "typed identity not proved by index checksum"
        );
    }
    let mut bad = f.index.clone();
    bad[8] ^= 1;
    assert!(Catalog::parse(&f.pack, &bad, &f.oid, &mut || true).is_err());
    assert!(distance(&[0], 2894).is_err());
    assert!(distance(&[0x80], 2894).is_err());
    assert!(distance(&[0xff, 0xff, 0xff, 0xff, 0x7f], 2894).is_err());
    assert_eq!(distance(&[0x80, 0], 200).unwrap(), (128, 2));
}

#[test]
fn r2978_delta_instructions_reconstruct_exact_bounded_output_and_reject_malformed_programs() {
    let base = b"abcdef";
    let valid = [6, 7, 0x90, 3, 4, b'W', b'X', b'Y', b'Z'];
    assert_eq!(
        &*apply_delta(base, &valid, &mut 0, &mut || true).unwrap(),
        b"abcWXYZ"
    );
    // A zero-size copy instruction denotes a fixed 64-KiB copy in Git.
    let large = vec![b'a'; 65536];
    let copy = [0x80, 0x80, 0x04, 0x80, 0x80, 0x04, 0x80];
    assert_eq!(
        &*apply_delta(&large, &copy, &mut 0, &mut || true).unwrap(),
        &large
    );
    for raw in [
        vec![5, 7, 0x90, 3, 4, b'W', b'X', b'Y', b'Z'], // wrong original base size
        vec![0x86, 0, 1, 1, b'x'],                      // nonminimal varint
        vec![6, 0x80],                                  // truncated length
        vec![6, 0xff, 0xff, 0x7f],                      // excessive target size
        vec![6, 1, 0],                                  // invalid opcode
        vec![6, 1, 0x91, 6, 1],                         // copy outside base
        vec![6, 1, 0x90, 7],                            // copy beyond both bounds
        vec![6, 2, 3, b'x'],                            // truncated literal
        vec![6, 2, 1, b'x'],                            // short result
        vec![6, 1, 1, b'x', 1, b'y'],                   // trailing additional instruction
        vec![6, 1, 0x80],                               // default copy exceeds base
    ] {
        assert!(
            apply_delta(base, &raw, &mut 0, &mut || true).is_err(),
            "{raw:?}"
        );
    }
    assert!(apply_delta(base, &valid, &mut (MAX_TOTAL - 1), &mut || true).is_err());
    assert!(matches!(
        apply_delta(base, &valid, &mut 0, &mut || false),
        Err(Issue::Interrupted)
    ));
}

fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(bytes).unwrap();
    z.finish().unwrap()
}
fn blob_oid(body: &[u8]) -> tree::Oid {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", body.len()));
    h.update(body);
    h.finalize().into()
}
fn write_pack(records: &[(tree::Oid, Vec<u8>)]) -> (Vec<u8>, Vec<u8>, tree::Oid) {
    let mut pack = b"PACK".to_vec();
    pack.extend(2u32.to_be_bytes());
    pack.extend((records.len() as u32).to_be_bytes());
    let mut rows = Vec::new();
    for (id, raw) in records {
        rows.push((*id, pack.len() as u32, crc32fast::hash(raw)));
        pack.extend(raw);
    }
    let oid: tree::Oid = Sha1::digest(&pack).into();
    pack.extend(oid);
    rows.sort_by_key(|r| r.0);
    let mut idx = b"\xfftOc".to_vec();
    idx.extend(2u32.to_be_bytes());
    for prefix in 0..=255 {
        idx.extend((rows.iter().filter(|r| r.0[0] <= prefix).count() as u32).to_be_bytes());
    }
    for r in &rows {
        idx.extend(r.0);
    }
    for r in &rows {
        idx.extend(r.2.to_be_bytes());
    }
    for r in &rows {
        idx.extend(r.1.to_be_bytes());
    }
    idx.extend(oid);
    let digest = Sha1::digest(&idx);
    idx.extend(digest);
    (pack, idx, oid)
}
fn chain(depth: usize) -> (Vec<u8>, Vec<u8>, tree::Oid, tree::Oid) {
    let root = b"a";
    let mut raw = vec![0x31];
    raw.extend(zlib(root));
    let mut previous_offset = 12usize;
    let mut records = vec![(blob_oid(root), raw)];
    for i in 0..depth {
        let body = [b'b' + i as u8];
        let target = 12 + records.iter().map(|r| r.1.len()).sum::<usize>();
        let back = target - previous_offset;
        assert!(back < 128);
        let delta = [1, 1, 1, body[0]];
        let mut raw = vec![0x64, back as u8];
        raw.extend(zlib(&delta));
        records.push((blob_oid(&body), raw));
        previous_offset = target;
    }
    let target = records.last().unwrap().0;
    let (pack, index, id) = write_pack(&records);
    (pack, index, id, target)
}

#[test]
fn r2979_same_pack_nested_chains_obey_depth_budget_and_revocation() {
    for depth in [1, 2, 4] {
        let (pack, index, id, target) = chain(depth);
        let c = Catalog::parse(&pack, &index, &id, &mut || true).unwrap();
        let closure = c
            .select(&BTreeMap::from([(target, Kind::Blob)]), &mut || true)
            .unwrap();
        assert_eq!(closure.members.len(), depth + 1);
        closure.verify(&pack, &mut || true).unwrap();
        let mut checks = 0;
        closure
            .verify(&pack, &mut || {
                checks += 1;
                true
            })
            .unwrap();
        for limit in 0..checks {
            let mut seen = 0;
            assert!(matches!(
                closure.verify(&pack, &mut || {
                    seen += 1;
                    seen <= limit
                }),
                Err(Issue::Interrupted)
            ));
        }
    }
    let (pack, index, id, _) = chain(5);
    assert!(matches!(
        Catalog::parse(&pack, &index, &id, &mut || true),
        Err(Issue::Limit)
    ));
    let (pack, index, id, _) = chain(1);
    let c = Catalog::parse(&pack, &index, &id, &mut || true).unwrap();
    let too_many = (0..=MAX_MEMBERS)
        .map(|i| {
            let mut id = [0; 20];
            id[..8].copy_from_slice(&(i as u64).to_be_bytes());
            (id, Kind::Blob)
        })
        .collect();
    assert!(matches!(
        c.select(&too_many, &mut || true),
        Err(Issue::Limit)
    ));
    // 129 small genuine base/target pairs: selected count within bound,
    // but the independently verified closure would contain 258 objects.
    let mut records = Vec::new();
    let mut selected = BTreeMap::new();
    for i in 0..129u32 {
        let base = i.to_be_bytes();
        let target = (i + 256).to_be_bytes();
        let mut direct = vec![0x34];
        direct.extend(zlib(&base));
        let distance = direct.len();
        records.push((blob_oid(&base), direct));
        let delta = [4, 4, 4, target[0], target[1], target[2], target[3]];
        let mut raw = vec![0x67, distance as u8];
        raw.extend(zlib(&delta));
        let oid = blob_oid(&target);
        records.push((oid, raw));
        selected.insert(oid, Kind::Blob);
    }
    let (pack, index, id) = write_pack(&records);
    let c = Catalog::parse(&pack, &index, &id, &mut || true).unwrap();
    assert!(matches!(
        c.select(&selected, &mut || true),
        Err(Issue::Limit)
    ));

    // Whole decoded/instruction budget independent of per-object and
    // closure counts. Each original typed blob is exactly 128 KiB.
    let mut records = Vec::new();
    let mut selected = BTreeMap::new();
    for n in 0..129u32 {
        let mut body = vec![b'a'; DECODED];
        body[..4].copy_from_slice(&n.to_be_bytes());
        let mut raw = vec![0xb0, 0x80, 0x40]; // direct blob, 131072-byte size
        raw.extend(zlib(&body));
        let oid = blob_oid(&body);
        records.push((oid, raw));
        selected.insert(oid, Kind::Blob);
    }
    let mut small = vec![0x31];
    small.extend(zlib(b"x"));
    let back = small.len();
    records.push((blob_oid(b"x"), small));
    let mut delta = vec![0x64, back as u8];
    delta.extend(zlib(&[1, 1, 1, b'y']));
    let oid = blob_oid(b"y");
    records.push((oid, delta));
    selected.insert(oid, Kind::Blob);
    let (pack, index, id) = write_pack(&records);
    let c = Catalog::parse(&pack, &index, &id, &mut || true).unwrap();
    assert!(matches!(
        c.select(&selected, &mut || true),
        Err(Issue::Limit)
    ));
    // Small compressed delta declarations do not exempt the cumulative
    // reconstruction budget: 129 exact 128 KiB targets share one direct root.
    let base = vec![b'a'; DECODED];
    let mut raw = vec![0xb0, 0x80, 0x40];
    raw.extend(zlib(&base));
    let mut records = vec![(blob_oid(&base), raw)];
    let mut selected = BTreeMap::new();
    for n in 0..129u32 {
        let mut target = base.clone();
        target[..4].copy_from_slice(&n.to_be_bytes());
        let mut delta = vec![0x80, 0x80, 0x08, 0x80, 0x80, 0x08, 4];
        delta.extend_from_slice(&n.to_be_bytes());
        // offset 4, length 131068 = 0x1fffc via all three size bytes.
        delta.extend([0xf1, 4, 0xfc, 0xff, 0x01]);
        assert_eq!(delta.len(), 16);
        let mut back = records.iter().map(|r| r.1.len()).sum::<usize>();
        let mut encoded = vec![(back & 127) as u8];
        back >>= 7;
        while back != 0 {
            back -= 1;
            encoded.push(((back & 127) as u8) | 128);
            back >>= 7;
        }
        encoded.reverse();
        let mut raw = vec![0xe0, 0x01];
        raw.extend(encoded);
        raw.extend(zlib(&delta));
        let oid = blob_oid(&target);
        records.push((oid, raw));
        selected.insert(oid, Kind::Blob);
    }
    let (pack, index, id) = write_pack(&records);
    let c = Catalog::parse(&pack, &index, &id, &mut || true).unwrap();
    let closure = c.select(&selected, &mut || true).unwrap();
    assert!(
        matches!(closure.verify(&pack, &mut || true), Err(Issue::Limit)),
        "total target decode, not just declarations, is bounded"
    );
}

#[test]
fn r2980_exact_zlib_extent_and_size_are_not_replaced_by_a_valid_crc() {
    let raw = zlib(b"abcdef");
    assert_eq!(&*inflate(&raw, 6, &mut || true).unwrap(), b"abcdef");
    assert!(inflate(&raw, 5, &mut || true).is_err());
    assert!(inflate(&raw, 7, &mut || true).is_err());
    let mut extra = raw.clone();
    extra.push(0);
    assert!(inflate(&extra, 6, &mut || true).is_err());
    assert!(inflate(&raw[..raw.len() - 1], 6, &mut || true).is_err());
    assert!(inflate(&raw, DECODED + 1, &mut || true).is_err());
    assert!(inflate(&vec![0; WIRE as usize + 1], 6, &mut || true).is_err());
    // Capture validates the compressed frame, not reconstructed target bytes.
    // Give a valid checksum and a wrong program result size to the delta.
    let base = blob_oid(b"a");
    let target = blob_oid(b"b");
    let mut direct = vec![0x31];
    direct.extend(zlib(b"a"));
    let back = direct.len() as u8;
    let mut delta = vec![0x64, back];
    delta.extend(zlib(&[1, 2, 1, b'b']));
    let (pack, index, id) = write_pack(&[(base, direct), (target, delta)]);
    let c = Catalog::parse(&pack, &index, &id, &mut || true).unwrap();
    let captured = c
        .select(&BTreeMap::from([(target, Kind::Blob)]), &mut || true)
        .unwrap();
    assert!(captured.verify(&pack, &mut || true).is_err());
}
