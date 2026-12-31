//! Synthetic byte vectors. No process, repository or privileged setup.
use super::super::tests::{blocks, indexed};
use super::*;

const PLAIN: u32 = 0o100644;
const EXEC: u32 = 0o100755;
type Row<'a> = (&'a str, u16, u32, u8, u16);

fn packed(version: u8, items: &[Row<'_>]) -> Vec<u8> {
    let mut out = b"DIRC\0\0\0\0".to_vec();
    out[7] = version;
    out.extend_from_slice(&(items.len() as u32).to_be_bytes());
    let mut previous = "";
    for &(key, stage, mode, kind, flag) in items {
        out.extend_from_slice(&[0; 24]);
        out.extend_from_slice(&mode.to_be_bytes());
        out.extend_from_slice(&[0; 12]);
        if kind == 255 {
            out.extend_from_slice(&tree::blob(0).finalize());
        } else {
            out.extend_from_slice(&[kind; 20]);
        }
        let word = (key.len() as u16) | (stage << 12) | if flag == 0 { 0 } else { 0x4000 };
        out.extend_from_slice(&word.to_be_bytes());
        if flag != 0 {
            out.extend_from_slice(&flag.to_be_bytes())
        }
        if version == 4 {
            let shared = previous
                .as_bytes()
                .iter()
                .zip(key.as_bytes())
                .take_while(|(a, b)| **a == **b)
                .count();
            let strip = previous.len() - shared;
            if strip > 127 {
                out.push((((strip >> 7) - 1) as u8) | 0x80);
            }
            out.push((strip & 127) as u8);
            out.extend_from_slice(&key.as_bytes()[shared..]);
            previous = key;
        } else {
            out.extend_from_slice(key.as_bytes());
        }
        out.push(0);
        if version != 4 {
            while !(out.len() - 12).is_multiple_of(8) {
                out.push(0);
            }
        }
    }
    out
}

fn sealed(mut bytes: Vec<u8>) -> Vec<u8> {
    let sum = Sha1::digest(&bytes);
    bytes.extend_from_slice(&sum);
    bytes
}
fn get(bytes: Vec<u8>) -> Result<Unmerged> {
    Unmerged::parse(&sealed(bytes), &mut || true)
}
fn stage(side: u16) -> Row<'static> {
    ("test", side, PLAIN, 1 + side as u8, 0)
}
fn attach(mut before: Vec<u8>, name: &[u8], data: &[u8]) -> Vec<u8> {
    before.extend_from_slice(name);
    before.extend_from_slice(&(data.len() as u32).to_be_bytes());
    before.extend_from_slice(data);
    before
}
#[test]
fn r866_all_three_index_versions_keep_stage_roles_missing_sides_and_disk_absence_separate() {
    let slots = [
        ("add", 2, PLAIN, 1, 0),
        ("add", 3, EXEC, 2, 0),
        ("alpha", 1, PLAIN, 1, 0),
        ("alpha", 2, EXEC, 1, 0),
        ("alpha", 3, EXEC, 2, 0),
        ("deleted", 1, PLAIN, 1, 0),
        ("deleted", 3, PLAIN, 3, 0),
        ("missing", 1, PLAIN, 1, 0),
        ("missing", 2, PLAIN, 2, 0),
        ("normal", 0, PLAIN, 4, 0),
    ];
    let disk = Rows::from([
        ("add".into(), (EXEC, [2; 20])),
        ("alpha".into(), (PLAIN, [1; 20])),
        ("deleted".into(), (PLAIN, [7; 20])),
        ("other".into(), (PLAIN, [8; 20])),
    ]);
    for format in [2, 3, 4] {
        let image = packed(format, &slots);
        let value = get(image.clone()).unwrap();
        assert_eq!((value.records, value.groups), (10, 4));
        assert_eq!(value.objects().len(), 3);
        let details = value.details(&disk).unwrap();
        assert_eq!(
            details,
            json!([
                {"position":1,"role":"unmerged","base":"absent","ours":"contentAndMode","theirs":"unchanged"},
                {"position":2,"role":"unmerged","base":"unchanged","ours":"modeOnly","theirs":"contentAndMode"},
                {"position":3,"role":"unmerged","base":"contentOnly","ours":"absent","theirs":"contentOnly"},
                {"position":4,"role":"unmerged","base":"indexOnly","ours":"indexOnly","theirs":"absent"},
                {"position":5,"role":"ordinary","state":"indexOnly"},
                {"position":6,"role":"disk","state":"diskOnly"},
            ])
        );
        for bad in ["ADD", "normal/child", "other/.git", "dir///entry"] {
            assert!(
                value
                    .details(&Rows::from([(bad.into(), (PLAIN, [8; 20]))]))
                    .is_err()
            );
        }
        let bytes = sealed(image);
        assert!(parse(&bytes, &mut || true).is_err());
        assert!(parse_v3(&bytes, &mut || true).is_err());
        assert!(parse_v4(&bytes, &mut || true).is_err());
    }
}

#[test]
fn r866_conflict_reader_rejects_partial_duplicate_unordered_and_non_regular_stages() {
    for format in [2, 3, 4] {
        for sides in [
            vec![0],
            vec![1],
            vec![2],
            vec![3],
            vec![0, 2, 3],
            vec![2, 1],
            vec![1, 1],
            vec![2, 3, 3],
            vec![1, 0, 2],
            vec![3, 1, 2],
        ] {
            let mut rows = vec![("a", 0, PLAIN, 6, 0)];
            rows.extend(sides.into_iter().map(stage));
            assert!(get(packed(format, &rows)).is_err());
        }
        for name in ["test/sub", "TEST", "test/", ".git", "a", "test\\x", "test."] {
            assert!(
                get(packed(
                    format,
                    &[stage(2), stage(3), (name, 0, PLAIN, 4, 0)]
                ))
                .is_err()
            );
        }
        for mode in [0, 0o100600, 0o120000, 0o040000, 0o160000] {
            assert!(get(packed(format, &[("test", 1, mode, 1, 0), stage(2)])).is_err());
        }
        for flags in [1, 0x2000, 0x4000, 0x6000, 0x8000] {
            assert!(get(packed(format, &[("test", 1, PLAIN, 1, flags), stage(2)])).is_err());
        }
        let mut bytes = packed(format, &[stage(1), stage(2)]);
        bytes[72] |= 0x80;
        assert!(get(bytes).is_err());
        assert!(get(packed(format, &[("test", 1, PLAIN, 0, 0), stage(2)])).is_err());
    }
}

#[test]
fn r866_only_stage_zero_can_use_supported_extended_words_with_an_unmerged_sibling() {
    let mut rows = [
        ("new", 0, PLAIN, 255, 0x2000),
        ("skip", 0, PLAIN, 6, 0x4000),
        stage(1),
        stage(3),
    ];
    assert!(get(packed(2, &rows)).is_err());
    for v in [3, 4] {
        let value = get(packed(v, &rows)).unwrap();
        let disk = Rows::from([
            ("new".into(), (EXEC, [3; 20])),
            ("skip".into(), (PLAIN, [6; 20])),
        ]);
        assert_eq!(
            value.details(&disk).unwrap(),
            json!([
                {"position":1,"role":"intent","state":"present"},
                {"position":2,"role":"skipped","state":"unchanged"},
                {"position":3,"role":"unmerged","base":"indexOnly","ours":"absent","theirs":"indexOnly"},
            ])
        );
        rows[0].3 = 6;
        assert!(get(packed(v, &rows)).is_err());
        rows[0].3 = 255;
    }
}

#[test]
fn r866_compressed_duplicate_paths_require_the_exact_zero_strip_and_empty_suffix() {
    let text = "a".repeat(130);
    let rows = [
        (text.as_str(), 1, PLAIN, 1, 0),
        (text.as_str(), 2, PLAIN, 2, 0),
        ("一", 1, PLAIN, 3, 0),
        ("丁", 0, PLAIN, 4, 0),
    ];
    // A singleton is unsupported even when the next path shares a partial code point.
    assert!(get(packed(4, &rows)).is_err());
    let valid = [rows[0], rows[1], rows[2], ("一", 3, PLAIN, 4, 0), rows[3]];
    let value = get(packed(4, &valid)).unwrap();
    assert_eq!(value.groups, 2);
    let mut raw = packed(4, &[stage(1), stage(2)]);
    assert_eq!(&raw[raw.len() - 2..], b"\0\0");
    raw.truncate(raw.len() - 2);
    for suffix in [
        &b"\x04test\0"[..],
        b"\x05\0",
        b"\0",
        b"\x80\x80\0",
        b"\0x\0",
    ] {
        let mut changed = raw.clone();
        changed.extend_from_slice(suffix);
        assert!(get(changed).is_err());
    }
}

#[test]
fn r866_rejects_unproven_tree_caches_unsupported_extensions_and_trailing_payloads() {
    let items = [
        ("a/file", 1, PLAIN, 1, 0),
        ("a/file", 2, PLAIN, 2, 0),
        ("b", 0, PLAIN, 4, 0),
    ];
    for format in [2, 3, 4] {
        let bytes = packed(format, &items);
        for valid in [&b"\0-1 0\n"[..], b"\0-1 1\na\0-1 0\n"] {
            assert!(get(attach(bytes.clone(), b"TREE", valid)).is_ok());
        }
        let roots = Rows::from([
            ("a/file".into(), (PLAIN, [1; 20])),
            ("b".into(), (PLAIN, [4; 20])),
        ]);
        let cache = build(&roots).unwrap();
        let mut forged = b"\0-1 1\na\x001 0\n".to_vec();
        forged.extend_from_slice(&cache.children["a"].oid);
        assert!(get(attach(bytes.clone(), b"TREE", &forged)).is_err());
        for key in [b"REUC", b"link", b"sdir", b"UNTR", b"EOIE", b"IEOT"] {
            assert!(get(attach(bytes.clone(), key, b"\0-1 0\n")).is_err());
        }
        let with = attach(bytes, b"TREE", b"\0-1 0\n");
        assert!(get(attach(with, b"TREE", b"\0-1 0\n")).is_err());
    }
}

#[test]
fn r866_bounds_every_index_and_cancels_before_returning_any_partial_groups() {
    let keys = (0..65).map(|i| format!("f{i:03}")).collect::<Vec<_>>();
    let mut rows = Vec::new();
    for name in &keys {
        rows.push((name.as_str(), 1, PLAIN, 1, 0));
        rows.push((name.as_str(), 2, PLAIN, 2, 0));
    }
    assert!(get(packed(2, &rows)).is_err());
    let raw = sealed(packed(2, &rows[..128]));
    let mut n = 0;
    assert!(matches!(
        Unmerged::parse(&raw, &mut || {
            n += 1;
            n < 125
        }),
        Err(Issue::Interrupted)
    ));
    assert_eq!(Unmerged::parse(&raw, &mut || true).unwrap().groups, 64);
    let mut bad = raw;
    bad[24] ^= 1;
    assert!(matches!(
        Unmerged::parse(&bad, &mut || true),
        Err(Issue::Identity)
    ));
    assert!(get(vec![0; MAX_INDEX_BYTES]).is_err());
}

#[test]
fn r1626_offsets_count_stage_records_without_changing_group_identity() {
    let rows = [stage(1), stage(2), ("z", 0, EXEC, 5, 0)];
    for version in [2, 3, 4] {
        let raw = packed(version, &rows);
        let end = if version == 4 { 144 } else { 156 };
        let entries = blocks(&[1, 12, 2, end, 1]);
        let original = get(raw.clone()).unwrap();
        let tree = b"\0-1 0\n";
        for extended in [
            indexed(raw.clone(), &[]),
            indexed(raw.clone(), &[(b"TREE", tree)]),
            indexed(raw.clone(), &[(b"IEOT", &entries)]),
            indexed(raw.clone(), &[(b"IEOT", &entries), (b"TREE", tree)]),
        ] {
            let parsed = get(extended.clone()).unwrap();
            assert_eq!(
                (parsed.format, parsed.records, parsed.groups),
                (version, 3, 1)
            );
            assert_eq!(parsed.files, original.files);
            assert_eq!(parsed.semantic().unwrap(), original.semantic().unwrap());
            assert!(decode(&sealed(extended), version as usize, &mut || true).is_err());
        }
        for bad in [
            [1, 12, 1, end, 1],
            [1, 12, 2, end + 1, 1],
            [1, 12, 2, end, 2],
        ] {
            assert!(get(indexed(raw.clone(), &[(b"IEOT", &blocks(&bad))])).is_err());
        }
    }
}

#[test]
fn r1627_repeated_v4_stages_can_restart_only_at_a_complete_block_boundary() {
    let raw = packed(4, &[stage(2), stage(3)]);
    let split = blocks(&[1, 12, 1, 80, 1]);
    assert_eq!(raw.len(), 144);
    assert!(get(indexed(raw.clone(), &[(b"IEOT", &split)])).is_err());
    let mut reset = raw[..142].to_vec();
    reset.extend_from_slice(b"\x04test\0");
    assert!(get(reset.clone()).is_err());
    assert!(get(indexed(reset.clone(), &[])).is_err());
    assert!(get(indexed(reset.clone(), &[(b"IEOT", &blocks(&[1, 12, 2]))])).is_err());
    assert!(get(attach(reset.clone(), b"IEOT", &split)).is_err());
    let value = get(indexed(reset.clone(), &[(b"IEOT", &split)])).unwrap();
    assert_eq!(value.files, get(raw.clone()).unwrap().files);
    let mut partial = raw[..142].to_vec();
    partial.extend_from_slice(b"\x02st\0");
    assert!(get(indexed(partial, &[(b"IEOT", &split)])).is_err());
    // Same name does not excuse duplicate or unordered stage numbers.
    for word in [0x0004_u16, 0x1004, 0x2004] {
        reset[140..142].copy_from_slice(&word.to_be_bytes());
        assert!(get(indexed(reset.clone(), &[(b"IEOT", &split)])).is_err());
    }
}

#[test]
fn r1628_unmerged_cache_and_extension_trailers_remain_independently_checked() {
    let raw = packed(2, &[stage(1), stage(3)]);
    let split = blocks(&[1, 12, 1, 84, 1]);
    let tree = b"\0-1 0\n";
    let valid = indexed(raw.clone(), &[(b"IEOT", &split), (b"TREE", tree)]);
    assert_eq!(get(valid.clone()).unwrap().groups, 1);
    let mut forged = b"\x001 0\n".to_vec();
    forged.extend_from_slice(&[1; 20]);
    assert!(
        get(indexed(
            raw.clone(),
            &[(b"IEOT", &split), (b"TREE", &forged)]
        ))
        .is_err()
    );
    assert!(get(indexed(raw.clone(), &[(b"TREE", tree), (b"IEOT", &split)])).is_err());
    assert!(get(indexed(raw, &[(b"IEOT", &split), (b"REUC", b"")])).is_err());
    for pos in [valid.len() - 24, valid.len() - 1] {
        let mut copy = valid.clone();
        copy[pos] ^= 1;
        assert!(matches!(get(copy), Err(Issue::Identity)));
    }
    assert!(get(attach(valid, b"TREE", tree)).is_err());
}

#[test]
fn r1629_cancelling_each_extension_or_block_discards_all_conflict_stages() {
    let raw = packed(3, &[stage(1), stage(2), stage(3)]);
    let offsets = blocks(&[1, 12, 2, 156, 1]);
    let data = sealed(indexed(raw, &[(b"IEOT", &offsets), (b"TREE", b"\0-1 0\n")]));
    let mut checks = 0;
    Unmerged::parse(&data, &mut || {
        checks += 1;
        true
    })
    .unwrap();
    assert!(checks >= 9);
    for n in 1..=checks {
        let mut pos = 0;
        assert!(matches!(
            Unmerged::parse(&data, &mut || {
                pos += 1;
                pos != n
            }),
            Err(Issue::Interrupted)
        ));
    }
}

#[test]
#[ignore = "Hosted Linux only. Require real Git conflict stages with IEOT and EOIE"]
fn orchestration_native_git_parallel_conflicts_match_all_issued_stages() {
    use crate::orchestration::worktree_mgr::WorktreeManager;
    use std::fs;
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    for version in [2_u8, 3, 4] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
        git(&["init", "-q", "-b", "main", "--object-format=sha1"]);
        git(&[
            "config",
            "index.version",
            if version == 4 { "4" } else { "2" },
        ]);
        git(&["config", "index.threads", "2"]);
        git(&["config", "index.recordOffsetTable", "true"]);
        git(&["config", "index.recordEndOfIndexEntries", "true"]);
        fs::write(root.join("ordinary.txt"), b"unchanged\n").unwrap();
        let tree = |side: &str| {
            for n in 0..16 {
                fs::write(
                    root.join(format!("entry-{n:02}.txt")),
                    format!("{side} {n}\n"),
                )
                .unwrap();
            }
            git(&["add", "--", "."]);
            git(&["write-tree"])
        };
        let base = tree("base");
        let incoming = tree("incoming");
        let current = tree("current");
        git(&["read-tree", "-i", "-m", &base, &current, &incoming]);
        if version == 3 {
            git(&["update-index", "--skip-worktree", "--", "ordinary.txt"]);
        }
        git(&["update-index", "--force-write-index"]);
        let path = root.join(".git/index");
        let original = fs::read(&path).unwrap();
        let marker = original.len() - 52;
        assert_eq!(&original[marker..marker + 4], b"EOIE");
        let offset = number(&original[marker + 8..marker + 12]).unwrap();
        assert_eq!(&original[offset..offset + 4], b"IEOT");
        assert!(number(&original[offset + 4..offset + 8]).unwrap() >= 20);
        let value = Unmerged::parse(&original, &mut || true).unwrap();
        assert_eq!(
            (value.format, value.groups, value.records),
            (version, 16, 49)
        );
        let mut actual = Vec::new();
        for (name, slots) in &value.files {
            for (stage, item) in slots.iter().enumerate() {
                if let Some((mode, oid)) = item {
                    actual.push(format!("{mode:06o} {} {stage}\t{name}", hex::encode(oid)));
                }
            }
        }
        assert_eq!(actual.join("\n"), git(&["ls-files", "--stage"]));
        assert!(matches!(
            Unmerged::parse(&original, &mut || false),
            Err(Issue::Interrupted)
        ));
        assert_eq!(original, fs::read(&path).unwrap());
        println!(
            "Verified parallel conflict v{version} with all 49 stage records and original bytes"
        );
    }
}
