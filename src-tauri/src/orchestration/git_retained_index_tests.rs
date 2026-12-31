//! Local format vectors use literal bytes. A separate ignored hosted test
//! checks the same boundaries against Git in a disposable repository.
use super::*;

const V1: &str = "94f3610c08588440112ed977376f26a8fba169b0";
const A: &str = "8c7e5a667f1b771847fe88c01c3de34413a1b220";
const CHILD: &str = "f9ebc839be3e88e3e50163151a6cefbec898c533";
const PARENT: &str = "7321c386d6d505f184986b7ad2ec38fc65bd61ea";

fn records(rows: &[(&str, u32, &str)]) -> Vec<u8> {
    let mut raw = b"DIRC\0\0\0\x02".to_vec();
    raw.extend_from_slice(&(rows.len() as u32).to_be_bytes());
    for (name, mode, hash) in rows {
        let start = raw.len();
        raw.resize(start + 62, 0);
        raw[start + 24..start + 28].copy_from_slice(&mode.to_be_bytes());
        raw[start + 40..start + 60].copy_from_slice(&hex::decode(hash).unwrap());
        raw[start + 60..start + 62].copy_from_slice(&(name.len() as u16).to_be_bytes());
        raw.extend_from_slice(name.as_bytes());
        raw.push(0);
        while (raw.len() - start) % 8 != 0 {
            raw.push(0);
        }
    }
    raw
}

fn finish(mut data: Vec<u8>) -> Vec<u8> {
    let trailer = Sha1::digest(&data);
    data.extend_from_slice(&trailer);
    data
}

fn add(mut data: Vec<u8>, tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    data.extend_from_slice(tag);
    data.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    data.extend_from_slice(payload);
    data
}

fn nested() -> Vec<u8> {
    records(&[
        ("a.c", 0o100644, V1),
        ("a/x", 0o100755, A),
        ("a0", 0o100644, A),
    ])
}
fn cache() -> Vec<u8> {
    let mut t = b"\x003 1\n".to_vec();
    t.extend_from_slice(&hex::decode(PARENT).unwrap());
    t.extend_from_slice(b"a\x001 0\n");
    t.extend_from_slice(&hex::decode(CHILD).unwrap());
    t
}

fn get(data: Vec<u8>) -> Result<Parsed> {
    parse(&finish(data), &mut || true)
}

#[test]
fn r741_rebuilds_the_index_from_records_including_directory_order_and_executable_mode() {
    let empty = get(records(&[])).unwrap();
    assert_eq!(empty.tree, "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
    let guide = get(records(&[("guide.txt", 0o100644, V1)])).unwrap();
    assert_eq!(guide.tree, "6252e4923f0e750bbcea93ead2d5b5115adade99");
    for data in [
        nested(),
        add(nested(), b"TREE", &cache()),
        add(nested(), b"TREE", b"\0-1 0\n"),
    ] {
        let stage = get(data).unwrap();
        assert_eq!(stage.tree, PARENT);
        assert_eq!(stage.entries.len(), 3);
    }
    let other = get(records(&[
        ("a.c", 0o100644, V1),
        ("a/x", 0o100644, A),
        ("a0", 0o100644, A),
    ]))
    .unwrap();
    assert_ne!(other.tree, PARENT);
}

#[test]
fn r741_rejects_unmerged_extended_sparse_aliased_and_unsupported_index_entries() {
    for flag in [0u16, 0x1001, 0x2001, 0x3001, 0x4001, 0x8001, 0xfff] {
        let mut data = records(&[("x", 0o100644, V1)]);
        data[72..74].copy_from_slice(&flag.to_be_bytes());
        assert!(get(data).is_err());
    }
    for mode in [0, 0o100664, 0o120000, 0o160000, 0o40000] {
        assert!(get(records(&[("f", mode, A)])).is_err());
    }
    for bad in [
        "../f",
        "x/../a",
        "x/.git",
        "/abs",
        "a/.GiT/x",
        "x\\a",
        "d//z",
        "x\0y",
        "x\nx",
        "x.",
        "a/b/",
        "a\u{202e}",
    ] {
        assert!(get(records(&[(bad, 0o100644, V1)])).is_err(), "{bad}");
    }
    for (a, b) in [
        ("x", "x"),
        ("x", "a"),
        ("A/b", "a/c"),
        ("x", "x/d"),
        ("A", "a"),
    ] {
        assert!(get(records(&[(a, 0o100644, V1), (b, 0o100644, A)])).is_err());
    }
    assert!(get(records(&[("guide.txt", 0o100644, &"0".repeat(40))])).is_err());
    let valid = get(records(&[("A", 0o100644, V1)])).unwrap();
    let conflict = get(records(&[("a", 0o100644, V1)])).unwrap();
    assert!(valid.compare(&conflict.entries).is_err());
}

#[test]
fn r741_verifies_format_trailer_entry_padding_lengths_and_only_supported_tree_cache() {
    let valid = finish(nested());
    for length in 0..valid.len() {
        assert!(parse(&valid[..length], &mut || true).is_err());
    }
    for offset in [0, 7, 11, 12 + 62, 12 + 62 + 3, valid.len() - 1] {
        let mut data = valid.clone();
        data[offset] ^= 1;
        assert!(parse(&data, &mut || true).is_err());
    }
    for (offset, value) in [
        (0, 1),
        (7, 3),
        (7, 4),
        (11, 2),
        (11, 4),
        (74, 0xff),
        (77, 0x01),
    ] {
        let mut bad = nested();
        bad[offset] = value;
        assert!(get(bad).is_err());
    }
    for ext in [
        b"link", b"sdir", b"REUC", b"FSMN", b"UNTR", b"EOIE", b"TEST",
    ] {
        assert!(get(add(nested(), ext, &cache())).is_err());
    }
    for pos in [0, 1, 3, 7, 25, 27, 30, cache().len() - 1] {
        let mut data = cache();
        data[pos] ^= 1;
        assert!(get(add(nested(), b"TREE", &data)).is_err());
    }
    assert!(get(add(add(nested(), b"TREE", &cache()), b"TREE", &cache())).is_err());
    for data in [
        &b""[..],
        b"\0-2 0\n",
        b"\0-1 2\n",
        b"bad\0-1 0\n",
        b"\0-1 0\nraw",
        b"\0-1 01\n",
    ] {
        assert!(get(add(nested(), b"TREE", data)).is_err());
    }
}

#[test]
fn r741_limits_index_bytes_files_directory_depth_and_interrupts_during_decode() {
    let deep = "d/".repeat(13) + "file";
    assert!(get(records(&[(&deep, 0o100644, V1)])).is_err());
    let names: Vec<_> = (0..129).map(|i| format!("{i:03}.txt")).collect();
    let rows: Vec<_> = names.iter().map(|s| (s.as_str(), 0o100644, V1)).collect();
    assert!(get(records(&rows[..128])).is_ok());
    assert!(matches!(get(records(&rows)), Err(Issue::Limit)));
    assert!(matches!(
        parse(&vec![0; MAX_INDEX_BYTES + 1], &mut || true),
        Err(Issue::Limit)
    ));
    let mut steps = 0;
    assert!(matches!(
        parse(&finish(nested()), &mut || {
            steps += 1;
            steps < 2
        }),
        Err(Issue::Interrupted)
    ));
    assert_eq!(steps, 2);
}

#[test]
fn r741_directional_changes_are_counted_once_even_when_both_mode_and_content_changed() {
    let stage = get(records(&[
        ("a", 0o100644, V1),
        ("b", 0o100644, V1),
        ("c", 0o100644, V1),
        ("d", 0o100644, V1),
        ("e", 0o100755, V1),
    ]))
    .unwrap();
    let files = get(records(&[
        ("a", 0o100644, V1),
        ("b", 0o100644, A),
        ("c", 0o100755, V1),
        ("d", 0o100755, A),
        ("f", 0o100644, A),
        ("g", 0o100644, A),
    ]))
    .unwrap();
    let change = stage.compare(&files.entries).unwrap();
    assert_eq!(
        change,
        Difference {
            unchanged: 1,
            content_only: 1,
            mode_only: 1,
            content_and_mode: 1,
            index_only: 1,
            disk_only: 2
        }
    );
}

// Use literal offsets measured from the start of DIRC. Recompute the
// outer trailer even for negative vectors to exercise the inner checks.
pub(super) fn indexed(mut raw: Vec<u8>, extensions: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut meta = (raw.len() as u32).to_be_bytes().to_vec();
    let mut headers = Vec::new();
    for (tag, payload) in extensions {
        headers.extend_from_slice(&tag[..]);
        headers.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        raw = add(raw, tag, payload);
    }
    meta.extend_from_slice(&Sha1::digest(headers));
    add(raw, b"EOIE", &meta)
}

pub(super) fn blocks(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|v| v.to_be_bytes()).collect()
}

#[test]
fn r1571_parallel_tables_do_not_change_the_reconstructed_stage_or_original_version() {
    assert_eq!(nested().len(), 228);
    let offsets = blocks(&[1, 12, 2, 156, 1]);
    let tree = cache();
    for sections in [
        vec![],
        vec![(b"TREE", tree.as_slice())],
        vec![(b"IEOT", offsets.as_slice())],
        vec![(b"IEOT", offsets.as_slice()), (b"TREE", tree.as_slice())],
    ] {
        let bytes = indexed(nested(), &sections);
        assert_eq!(get(bytes.clone()).unwrap().tree, PARENT);
        let mut extended = bytes;
        extended[7] = 3;
        assert!(get(extended.clone()).is_err());
        assert_eq!(
            parse_v3(&finish(extended), &mut || true).unwrap().tree,
            PARENT
        );
    }
    let empty = get(indexed(records(&[]), &[])).unwrap();
    assert_eq!(empty.tree, "4b825dc642cb6eb9a060e54bf8d69288fbee4904");
}

#[test]
fn r1572_rejects_untrusted_boundaries_gaps_partial_totals_and_nonterminal_markers() {
    for values in [
        &[0, 12, 3][..],
        &[2, 12, 3],
        &[1],
        &[1, 12],
        &[1, 13, 3],
        &[1, 12, 0],
        &[1, 12, 2],
        &[1, 12, 4],
        &[1, 12, u32::MAX],
        &[1, 12, 1, 156, 2],
        &[1, 12, 2, 84, 1],
        &[1, 12, 1, 12, 2],
        &[1, 12, 2, 157, 1],
        &[1, 12, 2, 156, u32::MAX],
        &[1, 12, 3, 228, 1],
    ] {
        assert!(
            get(indexed(nested(), &[(b"IEOT", &blocks(values))])).is_err(),
            "{values:?}"
        );
    }
    let offsets = blocks(&[1, 12, 1, 84, 2]);
    assert!(get(add(nested(), b"IEOT", &offsets)).is_err());
    for tag in [b"IEOT", b"TREE", b"EOIE", b"link", b"REUC", b"UNTR"] {
        assert!(get(indexed(nested(), &[(b"IEOT", &offsets), (tag, &offsets)])).is_err());
    }
    let valid = indexed(nested(), &[(b"IEOT", &offsets), (b"TREE", &cache())]);
    for offset in [
        valid.len() - 24,
        valid.len() - 20,
        valid.len() - 1,
        228 + 8 + offsets.len() + 13,
    ] {
        let mut wrong = valid.clone();
        wrong[offset] ^= 1;
        assert!(get(wrong).is_err());
    }
    assert!(get(add(valid.clone(), b"TREE", &cache())).is_err());
    assert!(get(add(valid.clone(), b"EOIE", &valid[valid.len() - 24..])).is_err());
    for remove in 1..=31 {
        assert!(get(valid[..valid.len() - remove].to_vec()).is_err());
    }
}

fn compressed_pair(reset: bool) -> Vec<u8> {
    let source = nested();
    let mut raw = b"DIRC\0\0\0\x04\0\0\0\x02".to_vec();
    raw.extend_from_slice(&source[12..74]);
    raw.extend_from_slice(b"\0a.c\0");
    assert_eq!(raw.len(), 79);
    raw.extend_from_slice(&source[84..146]);
    if reset {
        raw.extend_from_slice(b"\x03a/x\0");
    } else {
        raw.extend_from_slice(b"\x02/x\0");
    }
    raw
}

#[test]
fn r1573_v4_each_block_must_start_with_a_complete_independent_name() {
    let single = blocks(&[1, 12, 2]);
    let split = blocks(&[1, 12, 1, 79, 1]);
    let expected = parse_v4(&finish(compressed_pair(false)), &mut || true).unwrap();
    for reset in [false, true] {
        for table in [&single, &split] {
            let data = finish(indexed(compressed_pair(reset), &[(b"IEOT", table)]));
            let result = parse_v4(&data, &mut || true);
            if !reset && table == &split {
                assert!(result.is_err());
            } else {
                let parsed = result.unwrap();
                assert_eq!(parsed.entries, expected.entries);
                assert_eq!(parsed.tree, expected.tree);
            }
        }
    }
}

#[test]
fn r1574_interrupting_the_offset_walk_never_yields_a_partial_index() {
    let sections = blocks(&[1, 12, 1, 84, 1, 156, 1]);
    let raw = finish(indexed(
        nested(),
        &[(b"IEOT", &sections), (b"TREE", &cache())],
    ));
    let mut visits = 0;
    parse(&raw, &mut || {
        visits += 1;
        true
    })
    .unwrap();
    assert!(visits >= 9);
    for interrupt in 1..=visits {
        let mut step = 0;
        assert!(matches!(
            parse(&raw, &mut || {
                step += 1;
                step != interrupt
            }),
            Err(Issue::Interrupted)
        ));
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "Hosted Linux only. Require real Git-generated IEOT and EOIE extensions"]
fn orchestration_native_git_parallel_index_preserves_offsets_and_tree_identity() {
    use crate::orchestration::worktree_mgr::WorktreeManager;
    use std::fs;

    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    for version in [2, 3, 4] {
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
        for n in 0..16 {
            fs::write(
                root.join(format!("chapter-{n:02}.txt")),
                format!("public {n}"),
            )
            .unwrap();
        }
        git(&["add", "--", "."]);
        if version == 3 {
            git(&["update-index", "--skip-worktree", "--", "chapter-00.txt"]);
        }
        let expected = git(&["write-tree"]);
        git(&["update-index", "--force-write-index"]);
        let index = root.join(".git/index");
        let image = fs::read(&index).unwrap();
        assert_eq!(number(&image[4..8]).unwrap(), version);
        let end = image.len() - 52;
        assert_eq!(&image[end..end + 4], b"EOIE");
        let offset = number(&image[end + 8..end + 12]).unwrap();
        assert_eq!(&image[offset..offset + 4], b"IEOT");
        assert!(number(&image[offset + 4..offset + 8]).unwrap() >= 20);
        let stage = decode(&image, version, &mut || true).unwrap();
        assert_eq!(stage.entries.len(), 16);
        assert_eq!(stage.tree, expected);
        assert!(matches!(
            decode(&image, version, &mut || false),
            Err(Issue::Interrupted)
        ));
        assert_eq!(fs::read(&index).unwrap(), image);
        assert!(!index.with_extension("lock").exists());
        println!("Verified original parallel Git v{version} offsets and tree");
    }
}
