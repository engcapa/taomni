//! Literal DIRC records only. No repository or Git invocation.
use super::*;

const SKIP: u16 = 0x4000;
const INTENT: u16 = 0x2000;
const FILE: u32 = 0o100644;
const EXEC: u32 = 0o100755;

fn blob(data: &[u8]) -> tree::Oid {
    let mut id = tree::blob(data.len() as u64);
    id.update(data);
    id.finalize().into()
}

fn body(rows: &[(&str, u32, &[u8], Option<u16>)]) -> Vec<u8> {
    let mut bytes = b"DIRC\0\0\0\x03".to_vec();
    bytes.extend_from_slice(&(rows.len() as u32).to_be_bytes());
    for (path, mode, payload, extra) in rows {
        let offset = bytes.len();
        bytes.resize(offset + 24, 0);
        bytes.extend_from_slice(&mode.to_be_bytes());
        bytes.extend_from_slice(&[0u8; 12]);
        bytes.extend_from_slice(&blob(payload));
        let flags = (path.len() as u16) | if extra.is_some() { 0x4000 } else { 0 };
        bytes.extend_from_slice(&flags.to_be_bytes());
        if let Some(word) = extra {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(path.as_bytes());
        bytes.push(0);
        while !(bytes.len() - offset).is_multiple_of(8) {
            bytes.push(0);
        }
    }
    bytes
}

fn finish(mut raw: Vec<u8>) -> Vec<u8> {
    let sum = Sha1::digest(&raw);
    raw.extend_from_slice(&sum);
    raw
}
fn parse3(raw: Vec<u8>) -> Result<Parsed> {
    parse_v3(&finish(raw), &mut || true)
}
fn section(mut raw: Vec<u8>, code: &[u8; 4], data: &[u8]) -> Vec<u8> {
    raw.extend_from_slice(code);
    raw.extend_from_slice(&(data.len() as u32).to_be_bytes());
    raw.extend_from_slice(data);
    raw
}

#[test]
fn r806_v3_decodes_mixed_headers_and_treats_intent_as_a_name_without_staged_content() {
    let data = body(&[
        ("empty", FILE, b"", Some(INTENT)),
        ("guide.txt", FILE, b"original", Some(SKIP)),
        ("older/deeper", EXEC, b"", Some(INTENT)),
    ]);
    assert!(parse(&finish(data.clone()), &mut || true).is_err());
    let stage = parse3(data).unwrap();
    assert!(stage.v3());
    assert_eq!(stage.tree, "6252e4923f0e750bbcea93ead2d5b5115adade99");
    assert_eq!(stage.entries.len(), 1);
    assert!(stage.compare(&Rows::new()).is_err());
    let mut files = Rows::new();
    files.insert("guide.txt".into(), (FILE, blob(b"altered")));
    files.insert("empty".into(), (FILE, blob(b"")));
    files.insert("extra".into(), (FILE, blob(b"ordinary")));
    let coverage = stage.coverage(&files).unwrap();
    assert_eq!(coverage["intentPresent"], 1);
    assert_eq!(coverage["intentMissing"], 1);
    assert_eq!(coverage["diskOnly"], 1);
    assert_eq!(coverage["skipped"]["contentOnly"], 1);
    assert_eq!(coverage["ordinary"]["unchanged"], 0);
}

#[test]
fn r806_semantic_evidence_separates_skip_intent_real_empty_blob_and_plain_v2() {
    let plain = body(&[("a", FILE, b"", None)]);
    let v3 = parse3(plain.clone()).unwrap();
    let mut v2 = plain;
    v2[7] = 2;
    assert!(parse3(v2.clone()).is_err());
    let legacy = parse(&finish(v2), &mut || true).unwrap();
    let skipped = parse3(body(&[("a", FILE, b"", Some(SKIP))])).unwrap();
    let pending = parse3(body(&[("a", FILE, b"", Some(INTENT))])).unwrap();
    let executable = parse3(body(&[("a", EXEC, b"", Some(INTENT))])).unwrap();
    assert_eq!(legacy.tree, v3.tree);
    assert_eq!(skipped.tree, v3.tree);
    assert_ne!(skipped.tree, pending.tree);
    assert_eq!(pending.tree, executable.tree);
    assert_eq!(pending.tree, "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
    assert_eq!(
        legacy.semantic().unwrap(),
        hash(&("retained.index.rows.v1", &legacy.entries)).unwrap()
    );
    let all = [v3, legacy, skipped, pending, executable]
        .into_iter()
        .map(|v| v.semantic().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(all.len(), 5);
}

#[test]
fn r806_every_skip_worktree_disk_outcome_is_counted_independently_of_ordinary_rows() {
    let raw = body(&[
        ("a", FILE, b"original", None),
        ("b", FILE, b"before", Some(SKIP)),
        ("c", FILE, b"before", Some(SKIP)),
        ("d", EXEC, b"before", Some(SKIP)),
        ("e", EXEC, b"before", Some(SKIP)),
        ("f", EXEC, b"before", Some(SKIP)),
        ("g", FILE, b"", Some(INTENT)),
    ]);
    let stage = parse3(raw).unwrap();
    let mut disk = Rows::new();
    for (name, content) in [
        ("a", "original"),
        ("b", "before"),
        ("c", "other"),
        ("d", "before"),
        ("e", "other"),
    ] {
        disk.insert(name.into(), (FILE, blob(content.as_bytes())));
    }
    let result = stage.coverage(&disk).unwrap();
    assert_eq!(result["ordinary"]["unchanged"], 1);
    assert_eq!(
        result["skipped"],
        json!({"unchanged":1,"contentOnly":1,"modeOnly":1,"contentAndMode":1,"indexOnly":1})
    );
    assert_eq!(result["intentMissing"], 1);
    assert_eq!(result["diskOnly"], 0);
    disk.insert("G".into(), (FILE, blob(b"other")));
    assert!(stage.coverage(&disk).is_err());
}

#[test]
fn r806_invalid_v3_flags_modes_opaque_oids_or_nonempty_intents_never_gain_an_entry() {
    for extra in [0, 1, 2, 8, 0x1fff, 0x2001, 0x4001, 0x6000, 0x8000, 0xffff] {
        assert!(parse3(body(&[("a", FILE, b"", Some(extra))])).is_err());
    }
    for flags in [0x4000u16, 0x5001, 0x6001, 0x7001, 0x8001, 0xc001, 0x4fff] {
        let mut bytes = body(&[("a", FILE, b"", Some(SKIP))]);
        bytes[72..74].copy_from_slice(&flags.to_be_bytes());
        assert!(parse3(bytes).is_err());
    }
    for mode in [0, 0o040000, 0o100664, 0o120000, 0o160000] {
        assert!(parse3(body(&[("a", mode, b"", Some(SKIP))])).is_err());
    }
    let mut zero = body(&[("a", FILE, b"data", Some(SKIP))]);
    zero[52..72].fill(0);
    assert!(parse3(zero).is_err());
    assert!(parse3(body(&[("a", FILE, b"not empty", Some(INTENT))])).is_err());
    for version in [1, 2, 4, 255] {
        let mut raw = body(&[("a", FILE, b"", Some(INTENT))]);
        raw[7] = version;
        assert!(parse3(raw.clone()).is_err());
        assert!(parse(&finish(raw), &mut || true).is_err());
    }
}

#[test]
fn r806_ordinary_cache_must_match_and_intent_cannot_validate_a_placeholder_object() {
    let raw = body(&[("guide.txt", FILE, b"original", Some(SKIP))]);
    let mut cache = b"\x001 0\n".to_vec();
    cache.extend_from_slice(&hex::decode("6252e4923f0e750bbcea93ead2d5b5115adade99").unwrap());
    assert!(parse3(section(raw.clone(), b"TREE", &cache)).is_ok());
    cache[6] ^= 1;
    assert!(parse3(section(raw.clone(), b"TREE", &cache)).is_err());
    for code in [
        b"link", b"sdir", b"REUC", b"FSMN", b"UNTR", b"IEOT", b"EOIE", b"TEST",
    ] {
        assert!(parse3(section(raw.clone(), code, b"")).is_err());
    }
    let intent = body(&[("a/f", FILE, b"", Some(INTENT))]);
    let invalid = b"\0-1 1\na\0-1 0\n";
    assert!(parse3(section(intent.clone(), b"TREE", invalid)).is_ok());
    let fake = body(&[("a/f", FILE, b"", None)]);
    let entry = parse3(fake).unwrap();
    let mut false_cache = b"\x001 1\n".to_vec();
    false_cache.extend_from_slice(&hex::decode(entry.tree).unwrap());
    false_cache.extend_from_slice(b"a\x001 0\n");
    false_cache.extend_from_slice(&build(&entry.entries).unwrap().children["a"].oid);
    assert!(parse3(section(intent.clone(), b"TREE", &false_cache)).is_err());
    assert!(parse3(section(section(intent, b"TREE", invalid), b"TREE", invalid)).is_err());
}

#[test]
fn r806_extended_indices_reject_truncation_aliases_bad_padding_and_interrupted_reads() {
    for (x, y) in [
        ("a", "a"),
        ("z", "a"),
        ("A", "a"),
        ("a", "a/b"),
        ("A", "a/b"),
        ("a/..", "b"),
        (".git/x", "b"),
    ] {
        assert!(
            parse3(body(&[
                (x, FILE, b"", Some(INTENT)),
                (y, FILE, b"b", Some(SKIP))
            ]))
            .is_err()
        );
    }
    let raw = body(&[
        ("aaaaaaaa", FILE, b"", Some(SKIP)),
        ("bbbbbb", FILE, b"", None),
    ]);
    let valid = finish(raw.clone());
    assert!(parse_v3(&valid, &mut || true).is_ok());
    for end in 0..raw.len() {
        assert!(parse3(raw[..end].to_vec()).is_err(), "{end}");
    }
    for offset in [0, 4, 11, 45, 74, 75, 90, valid.len() - 1] {
        let mut changed = valid.clone();
        changed[offset] ^= 1;
        assert!(parse_v3(&changed, &mut || true).is_err());
    }
    for pad in [84, 91, 160, 163] {
        let mut bad = raw.clone();
        bad[pad] = 1;
        assert!(parse3(bad).is_err());
    }
    for stop in 1..=3 {
        let mut n = 0;
        assert!(matches!(
            parse_v3(&valid, &mut || {
                n += 1;
                n != stop
            }),
            Err(Issue::Interrupted)
        ));
    }
    let mut huge = raw;
    huge[8..12].copy_from_slice(&129u32.to_be_bytes());
    assert!(matches!(parse3(huge), Err(Issue::Limit)));
    assert!(matches!(
        parse_v3(&vec![0; MAX_INDEX_BYTES + 1], &mut || true),
        Err(Issue::Limit)
    ));
}
