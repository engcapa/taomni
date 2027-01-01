//! Explicit parent markers are physical records, never selectable files.
use super::inventory::checked_inventory;
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn package(names: &[&str]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for name in names {
        if name.ends_with('/') {
            writer
                .add_directory(*name, SimpleFileOptions::default())
                .unwrap();
        } else {
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            writer.start_file(*name, options).unwrap();
            writer.write_all(b"abc").unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

fn inventory(bytes: &[u8]) -> super::Result<Vec<(String, usize)>> {
    checked_inventory(bytes, |path| path.ends_with(".md"), &|| true)
}

fn directory(bytes: &[u8]) -> usize {
    super::long(bytes, bytes.len() - 6).unwrap()
}

#[test]
fn r2441_explicit_parents_have_no_selection_numbers_and_may_follow_files() {
    let listed = package(&["docs/", "docs/a/b.md", "entry.md", "docs/a/"]);
    let implicit = package(&["docs/a/b.md", "entry.md"]);
    let expected = vec![("docs/a/b.md".to_owned(), 3), ("entry.md".to_owned(), 3)];
    assert_eq!(inventory(&listed).unwrap(), expected);
    assert_eq!(inventory(&implicit).unwrap(), expected);
}

#[test]
fn r2442_only_ordinary_zero_length_markers_for_actual_parents_are_allowed() {
    for names in [
        &["empty/"][..],
        &["a/", "ab/b.md"],
        &["Docs/", "docs/b.md"],
        &["notes/", "notes/b.cmd"],
        &["notes/", "notes/a.md", "notes/b/"],
    ] {
        assert!(inventory(&package(names)).is_err(), "{names:?}");
    }
    let unix = package(&["a/", "a/report.md"]);
    let at = directory(&unix);
    assert!(inventory(&unix).is_ok());
    let mut dos = unix.clone();
    dos[at + 5] = 0;
    dos[at + 38..at + 42].copy_from_slice(&0x10u32.to_le_bytes());
    assert!(inventory(&dos).is_ok());
    for attr in [0, 0x20, 0x12, 0x14, 0x18, 0x410, 0x4000_0010] {
        let mut invalid = dos.clone();
        invalid[at + 38..at + 42].copy_from_slice(&u32::to_le_bytes(attr));
        assert!(inventory(&invalid).is_err(), "DOS {attr:x}");
    }
    for mode in [0o100644, 0o120777, 0o060777, 0o044755, 0o010755] {
        let mut invalid = unix.clone();
        invalid[at + 40..at + 42].copy_from_slice(&u16::to_le_bytes(mode));
        assert!(inventory(&invalid).is_err(), "Unix {mode:o}");
    }
    // Keep both headers in agreement. Neither a fake CRC, a nonzero
    // length, a data descriptor nor a second compression method is legal.
    for (offset, mask) in [(6, 8), (8, 8), (14, 1), (18, 1), (22, 1)] {
        let mut invalid = unix.clone();
        invalid[offset] ^= mask;
        invalid[at + offset + 2] ^= mask;
        assert!(inventory(&invalid).is_err(), "header {offset}");
    }
    let mut mismatched = unix;
    mismatched[30] = b'b';
    assert!(inventory(&mismatched).is_err());
}

#[test]
fn r2443_directory_markers_consume_the_same_physical_budget_and_respect_cancellation() {
    let names = (0..64).map(|n| format!("a/{n:02}.md")).collect::<Vec<_>>();
    let mut all = vec!["a/"];
    all.extend(names.iter().map(String::as_str));
    let max = package(&all[..64]);
    assert_eq!(inventory(&max).unwrap().len(), 63);
    assert!(inventory(&package(&all)).is_err());
    let calls = std::cell::Cell::new(0);
    assert!(
        checked_inventory(&max, |_| true, &|| {
            calls.set(calls.get() + 1);
            calls.get() < 3
        })
        .is_err()
    );
    assert_eq!(calls.get(), 3);
}

#[test]
fn r2444_office_container_path_stays_strict_even_with_a_permissive_part_filter() {
    let archive = package(&["a/", "a/b.md", "c.md", "d.md", "e.md", "f.md"]);
    assert_eq!(inventory(&archive).unwrap().len(), 5);
    assert!(super::open_for(&archive, &|| true, |_| true).is_err());
}
