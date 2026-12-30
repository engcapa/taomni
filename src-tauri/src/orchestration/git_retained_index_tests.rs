//! Format vectors constructed from literal bytes. No Git, user profile
//! or system services are involved.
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
