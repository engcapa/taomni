//! Literal DIRC records only. No current checkout, real Git invocation
//! or production profile is needed to verify the byte grammar.
use super::*;

const FILE: u32 = 0o100644;
const EXEC: u32 = 0o100755;
const SKIP: u16 = 0x4000;
const INTENT: u16 = 0x2000;

fn oid(payload: &[u8]) -> tree::Oid {
    let mut blob = tree::blob(payload.len() as u64);
    blob.update(payload);
    blob.finalize().into()
}

fn body(records: &[(&str, u32, &[u8], Option<u16>)]) -> Vec<u8> {
    let mut raw = b"DIRC\0\0\0\x04".to_vec();
    raw.extend_from_slice(&(records.len() as u32).to_be_bytes());
    let mut previous: &[u8] = &[];
    for &(name, mode, payload, extra) in records {
        let path = name.as_bytes();
        raw.extend_from_slice(&[0; 24]);
        raw.extend_from_slice(&mode.to_be_bytes());
        raw.extend_from_slice(&[0; 12]);
        raw.extend_from_slice(&oid(payload));
        let flags = (path.len() as u16) | if extra.is_some() { 0x4000 } else { 0 };
        raw.extend_from_slice(&flags.to_be_bytes());
        if let Some(bits) = extra {
            raw.extend_from_slice(&bits.to_be_bytes());
        }
        let common = previous
            .iter()
            .zip(path)
            .take_while(|(a, b)| a == b)
            .count();
        let mut n = previous.len() - common;
        let mut width = vec![(n & 127) as u8];
        while n > 127 {
            n = (n >> 7) - 1;
            width.insert(0, 128 | ((n & 127) as u8));
        }
        raw.extend_from_slice(&width);
        raw.extend_from_slice(&path[common..]);
        raw.push(0);
        previous = path;
    }
    raw
}

fn finish(mut raw: Vec<u8>) -> Vec<u8> {
    let signature = Sha1::digest(&raw);
    raw.extend_from_slice(&signature);
    raw
}

fn decode4(raw: Vec<u8>) -> Result<Parsed> {
    parse_v4(&finish(raw), &mut || true)
}

#[test]
fn r826_v4_uses_git_offset_widths_and_full_path_lengths_without_padding() {
    for (n, code) in [
        (0, vec![0]),
        (1, vec![1]),
        (127, vec![127]),
        (128, vec![128, 0]),
        (129, vec![128, 1]),
        (255, vec![128, 127]),
        (256, vec![129, 0]),
        (4094, vec![158, 126]),
    ] {
        let mut bytes = code;
        bytes.extend_from_slice(b"z\0!");
        let mut rest = &bytes[..];
        assert_eq!(path(&"a".repeat(n), 1, &mut rest).unwrap(), "z");
        assert_eq!(rest, b"!");
    }
    for count in [127, 128, 129, 255] {
        let first = "a".repeat(count);
        let raw = body(&[(&first, FILE, b"a", None), ("z", EXEC, b"b", None)]);
        let computed = decode4(raw).unwrap();
        assert_eq!(computed.entries[&first], (FILE, oid(b"a")));
        assert_eq!(computed.entries["z"], (EXEC, oid(b"b")));
    }
    let raw = body(&[
        ("a", FILE, b"A", None),
        ("abc", EXEC, b"B", None),
        ("abd", FILE, b"C", None),
    ]);
    assert_eq!(&raw[74..77], b"\0a\0");
    assert_eq!(&raw[139..143], b"\0bc\0");
    assert_eq!(&raw[205..], b"\x01d\0");
    assert_eq!(decode4(raw).unwrap().entries.len(), 3);
}

#[test]
fn r826_v4_byte_prefix_can_split_a_character_and_must_follow_intent_names() {
    let raw = body(&[
        ("src/一", FILE, b"first", None),
        ("src/丁", FILE, b"", Some(INTENT)),
        ("src/丁a", EXEC, b"hidden", Some(SKIP)),
        ("src/丁b", FILE, b"last", None),
    ]);
    // U+4E00 and U+4E01 differ only in their final UTF-8 byte.
    assert!(raw.windows(3).any(|v| v == [1, 0x81, 0]));
    assert!(raw.windows(3).any(|v| v == [0, b'a', 0]));
    let index = decode4(raw).unwrap();
    assert!(index.v4() && !index.v3());
    assert!(!index.entries.contains_key("src/丁"));
    assert_eq!(index.entries["src/丁a"], (EXEC, oid(b"hidden")));
    assert_eq!(index.entries["src/丁b"], (FILE, oid(b"last")));
    let mut data = &[1, b'z', 0][..];
    assert!(path("一", 3, &mut data).is_err());
}

#[test]
fn r826_v4_projects_separate_ordered_abstract_rows_without_names_or_replacing_missing_blobs() {
    let data = body(&[
        ("aa", FILE, b"x", None),
        ("ab", FILE, b"y", Some(SKIP)),
        ("ac", EXEC, b"z", Some(SKIP)),
        ("ad", FILE, b"", Some(INTENT)),
        ("ae", FILE, b"", Some(INTENT)),
        ("af", FILE, b"a", None),
    ]);
    let index = decode4(data).unwrap();
    let disk = Rows::from([
        ("aa".to_owned(), (FILE, oid(b"x"))),
        ("ab".to_owned(), (FILE, oid(b"hidden"))),
        ("ac".to_owned(), (FILE, oid(b"z"))),
        ("ad".to_owned(), (EXEC, oid(b"new"))),
        ("001-private".to_owned(), (FILE, oid(b"disk"))),
    ]);
    assert_eq!(
        index.details(&disk).unwrap(),
        json!([
            {"position":1,"role":"ordinary","state":"unchanged"},
            {"position":2,"role":"skipped","state":"contentOnly"},
            {"position":3,"role":"skipped","state":"modeOnly"},
            {"position":4,"role":"intent","state":"present"},
            {"position":5,"role":"intent","state":"missing"},
            {"position":6,"role":"ordinary","state":"indexOnly"},
            {"position":7,"role":"disk","state":"diskOnly"},
        ])
    );
    let totals = index.coverage(&disk).unwrap();
    assert_eq!(totals["ordinary"]["unchanged"], 1);
    assert_eq!(totals["ordinary"]["indexOnly"], 1);
    assert_eq!(totals["skipped"]["modeOnly"], 1);
    assert_eq!(totals["skipped"]["contentOnly"], 1);
    assert_eq!(totals["intentPresent"], 1);
    assert_eq!(totals["intentMissing"], 1);
    assert_eq!(totals["diskOnly"], 1);
    let mut alias = disk;
    alias.insert("AE".to_owned(), (FILE, oid(b"other")));
    assert!(index.details(&alias).is_err() && index.coverage(&alias).is_err());
}

#[test]
fn r826_v4_refuses_strip_overflow_missing_or_embedded_terminators_and_ambiguous_lengths() {
    for bad in [
        vec![],
        vec![0x80],
        vec![0x80, 0x80, 0, b'z', 0],
        vec![0xff, 0xff, 0xff],
        vec![0x80, 1, b'z', 0],
        vec![0x81, 0, b'z', 0],
        vec![0x80, 0, b'z'],
        vec![0x80, 0, 0],
        vec![0x80, 0, 0xff, 0],
        vec![0x80, 0, b'x', b'z'],
        vec![0, 0],
    ] {
        assert!(
            path(&"x".repeat(128), 1, &mut bad.as_slice()).is_err(),
            "{bad:?}"
        );
    }
    let mut malformed = body(&[
        ("src/guide", FILE, b"x", None),
        ("src/other", FILE, b"y", None),
    ]);
    let plain = malformed.clone();
    let second = 12 + 62 + 1 + 9 + 1;
    malformed[74] = 1;
    assert!(decode4(malformed).is_err());
    for n in [0u16, 4, 5, 8, 10, 4095] {
        let mut changed = plain.clone();
        changed[second + 60..second + 62].copy_from_slice(&n.to_be_bytes());
        assert!(decode4(changed).is_err(), "{n}");
    }
    for i in 0..plain.len() {
        assert!(decode4(plain[..i].to_vec()).is_err(), "{i}");
    }
    let mut changed = plain.clone();
    changed[second + 63] = 0;
    assert!(decode4(changed).is_err());
    let mut padded = plain.clone();
    padded.push(0);
    assert!(decode4(padded).is_err());
    let mut between = plain;
    between.insert(second, 0);
    assert!(decode4(between).is_err());
}

#[test]
fn r826_v4_rejects_unordered_aliased_unsafe_and_unsupported_records_after_expansion() {
    for (a, b) in [
        ("same", "same"),
        ("z", "a"),
        ("a", "a/b"),
        ("A", "a"),
        ("A/c", "a/d"),
        ("a/b", "a/../z"),
        ("a/b", "a/c/"),
        ("a/b", "a/c//d"),
        ("a/b", "a/c/.Git/index"),
        ("a/b", "a/c\\d"),
        ("a/b", "a/c."),
        ("a/b", "a/c "),
        ("a/b", "a/d\n"),
    ] {
        assert!(
            decode4(body(&[
                (a, FILE, b"", Some(INTENT)),
                (b, FILE, b"y", Some(SKIP))
            ]))
            .is_err()
        );
    }
    let limit = "a/".repeat(12) + "x";
    assert!(decode4(body(&[(&limit, FILE, b"x", None)])).is_ok());
    for name in [
        "abc/".repeat(13) + "x",
        "a".repeat(256),
        "/guide".to_owned(),
    ] {
        assert!(decode4(body(&[(&name, FILE, b"x", None)])).is_err());
    }
    for flags in [0, 1, 2, 0x1fff, 0x2001, 0x4001, 0x6000, 0x8000, 0xffff] {
        assert!(decode4(body(&[("a", FILE, b"", Some(flags))])).is_err());
    }
    for raw in [0x1001u16, 0x2001, 0x3001, 0x8001, 0xc001, 0xffff] {
        let mut data = body(&[("a", FILE, b"x", Some(SKIP))]);
        data[72..74].copy_from_slice(&raw.to_be_bytes());
        assert!(decode4(data).is_err());
    }
    for mode in [0, 0o040000, 0o100664, 0o120000, 0o160000] {
        assert!(decode4(body(&[("a", mode, b"x", None)])).is_err());
    }
    let mut zero = body(&[("a", FILE, b"", None)]);
    zero[52..72].fill(0);
    assert!(decode4(zero).is_err());
    assert!(decode4(body(&[("a", FILE, b"not empty", Some(INTENT))])).is_err());
}

#[test]
fn r826_v4_tree_cache_and_hash_are_checked_independently_and_old_readers_stay_closed() {
    let raw = body(&[("guide.txt", FILE, b"original", Some(SKIP))]);
    let tree = "6252e4923f0e750bbcea93ead2d5b5115adade99";
    let v4 = decode4(raw.clone()).unwrap();
    assert_eq!(v4.tree, tree);
    assert!(parse(&finish(raw.clone()), &mut || true).is_err());
    assert!(parse_v3(&finish(raw.clone()), &mut || true).is_err());
    let mut legacy = raw.clone();
    legacy[7] = 3;
    legacy.remove(76);
    while !(legacy.len() - 12).is_multiple_of(8) {
        legacy.push(0);
    }
    let v3 = parse_v3(&finish(legacy.clone()), &mut || true).unwrap();
    assert!(decode4(legacy).is_err());
    assert_eq!(v3.tree, v4.tree);
    assert_ne!(v3.semantic().unwrap(), v4.semantic().unwrap());
    assert!(v3.details(&Rows::new()).is_err());
    let mut cache = b"\0".to_vec();
    cache.extend_from_slice(b"1 0\n");
    cache.extend_from_slice(&hex::decode(tree).unwrap());
    let attach = |mut data: Vec<u8>, name: &[u8], body: &[u8]| {
        data.extend_from_slice(name);
        data.extend_from_slice(&(body.len() as u32).to_be_bytes());
        data.extend_from_slice(body);
        data
    };
    assert!(decode4(attach(raw.clone(), b"TREE", &cache)).is_ok());
    cache[6] ^= 1;
    assert!(decode4(attach(raw.clone(), b"TREE", &cache)).is_err());
    let placeholder = body(&[("candidate", FILE, b"", Some(INTENT))]);
    let real = decode4(body(&[("candidate", FILE, b"", None)])).unwrap();
    cache[5..].copy_from_slice(&hex::decode(real.tree).unwrap());
    assert!(decode4(attach(placeholder.clone(), b"TREE", &cache)).is_err());
    assert!(decode4(attach(placeholder, b"TREE", b"\0-1 0\n")).is_ok());
    for section in [
        b"link", b"sdir", b"REUC", b"FSMN", b"UNTR", b"IEOT", b"EOIE", b"TEST",
    ] {
        assert!(decode4(attach(raw.clone(), section, b"")).is_err());
    }
    let mut damaged = finish(raw);
    damaged[34] ^= 1;
    assert_eq!(
        parse_v4(&damaged, &mut || true).err(),
        Some(Issue::Identity)
    );
}

#[test]
fn r826_v4_checks_the_original_limits_after_expansion_and_stops_at_each_cancellation_boundary() {
    let names = (0..=MAX_ENTRIES)
        .map(|i| format!("file-{i:04}"))
        .collect::<Vec<_>>();
    let rows = names
        .iter()
        .map(|s| (s.as_str(), FILE, b"".as_slice(), None))
        .collect::<Vec<_>>();
    let exact = finish(body(&rows[..MAX_ENTRIES]));
    assert_eq!(
        parse_v4(&exact, &mut || true).unwrap().entries.len(),
        MAX_ENTRIES
    );
    assert_eq!(decode4(body(&rows)).err(), Some(Issue::Limit));
    assert_eq!(
        parse_v4(&vec![0; MAX_INDEX_BYTES + 1], &mut || true).err(),
        Some(Issue::Limit)
    );
    for n in [0, 1, 64, MAX_ENTRIES - 1, MAX_ENTRIES] {
        let mut count = 0;
        assert_eq!(
            parse_v4(&exact, &mut || {
                count += 1;
                count <= n
            })
            .err(),
            Some(Issue::Interrupted)
        );
    }
}
